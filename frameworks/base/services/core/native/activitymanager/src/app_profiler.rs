// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/AppProfiler.java
// Copyright (C) 2020 The Android Open Source Project

//! AppProfiler state reached by the original AMS launch observer.
//! PSS collection follows its original ProcessStats/Debug owners and BackgroundHandler.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler};
use native_monitor_client::Monitor;
#[cfg(native_services_image)]
use crate::process_stats_internal::ProcessStatsInternalOwner;
#[cfg(native_services_image)]
use crate::native_activity_task_manager::ActivityTaskManagerLocalServiceLease as ActivityTaskManagerInternal;
#[cfg(not(native_services_image))]
use crate::native_activity_task_manager_internal_client::ActivityTaskManagerInternal;
use native_framework::native_process_cpu_tracker_client::{CpuSnapshot, ProcessCpuTracker as SharedProcessCpuTracker};
#[cfg(native_services_image)]
use native_framework::native_count_down_latch::CountDownLatch;
#[cfg(not(native_services_image))]
use native_count_down_latch_client::CountDownLatch;
use native_thread_client::{Run, Thread, UncaughtFailure};
use super::process::{ProcessListAuthority, ProcessPssProfile, ProcessPssSnapshot};
use super::oom_adjuster::{OomAdjusterApplicationThreadSource,
    OomAdjusterContentProviderPolicySource};
use super::process::{PROCESS_STATE_CACHED_ACTIVITY, PROCESS_STATE_IMPORTANT_BACKGROUND};
use std::ffi::c_void;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering}};

extern "C" {
    fn native_activity_manager_log_meminfo(cached_bytes: i64, free_bytes: i64,
        zram_bytes: i64, kernel_bytes: i64, native_bytes: i64);
}

fn log_meminfo_from_kib(cached: i64, free: i64, zram: i64,
    kernel: i64, native: i64) {
    unsafe {
        native_activity_manager_log_meminfo(cached.wrapping_mul(1024),
            free.wrapping_mul(1024), zram.wrapping_mul(1024),
            kernel.wrapping_mul(1024), native.wrapping_mul(1024));
    }
}

/// ServiceRecord's original ProcessStats key. The owner copies the text before returning.
pub struct ProcessStatsServiceKey<'a> {
    /// Identity of the original ServiceRecord owner.
    pub service_id: u64,
    /// `ServiceInfo.packageName`.
    pub package: &'a str,
    /// `ServiceInfo.applicationInfo.uid`.
    pub uid: u32,
    /// `ServiceInfo.applicationInfo.longVersionCode`.
    pub version: i64,
    /// `ServiceInfo.processName`.
    pub process: &'a str,
    /// Declared service class name.
    pub class_name: &'a str,
    /// Persistent application services have no ServiceState tracker.
    pub persistent: bool,
}

/// One ProcessRecord.mPkgList holder, borrowed only through a synchronous ProcessStats call.
pub struct ProcessStatsPssPackage<'a> {
    /// Package name from the original ProcessStateHolder.
    pub package: &'a str,
    /// That holder's actual longVersionCode, not the base package version.
    pub version: i64,
}

/// The exact ProcessProfileRecord sample sent to the one ProcessStatsService under mLock.
pub struct ProcessStatsPssSample<'a> {
    /// ProcessRecord.processName.
    pub process_name: &'a str,
    /// ProcessRecord.info.uid.
    pub uid: u32,
    /// Borrowed mPkgList ArrayMap-order holders.
    pub packages: &'a [ProcessStatsPssPackage<'a>],
    /// PSS in KiB.
    pub pss: i64,
    /// USS in KiB.
    pub uss: i64,
    /// RSS in KiB.
    pub rss: i64,
    /// ProcessStats.ADD_PSS_* type.
    pub stat_type: i32,
    /// Current thread CPU time spent collecting the sample, ms.
    pub duration: i64,
}

/// One ProcessProfileRecord tracker transition at makeActive, OOM state change or makeInactive.
pub struct ProcessStatsProcess<'a> {
    /// ProcessRecord.info.packageName.
    pub base_package: &'a str,
    /// ProcessRecord.processName.
    pub process_name: &'a str,
    /// ProcessRecord.info.uid.
    pub uid: u32,
    /// ProcessRecord.info.longVersionCode.
    pub base_version: i64,
    /// Current ProcessRecord.mPkgList holders, borrowed only during the direct call.
    pub packages: &'a [ProcessStatsPssPackage<'a>],
    /// Original ActivityManager process state for a state transition.
    pub proc_state: i32,
    /// One original uptime read before taking PackageList's monitor.
    pub now: u64,
}

/// Original ProcessProfileRecord.onProcessActive.
pub const PROCESS_STATS_ACTIVE: i32 = 1;
/// Original ProcessProfileRecord.setProcessTrackerState.
pub const PROCESS_STATS_STATE: i32 = 2;
/// Original ProcessProfileRecord.onProcessInactive.
pub const PROCESS_STATS_INACTIVE: i32 = 3;
/// Original ProcessRecord.resetPackageList(mProcessStats) after a caught bind failure.
pub const PROCESS_STATS_RESET_PACKAGES: i32 = 4;

/// Original AssociationState.SourceState rooted by a service/provider connection.
/// The implementation retains its exact ProcessStats target and original monitor.
pub trait ProcessStatsAssociation: Send + Sync + 'static {
    /// ContentProviderConnection/ConnectionRecord.trackProcState.
    fn track_proc_state(&self, proc_state: i32, sequence: i64) -> Result<(), CallbackFailure>;
    /// Original SourceState.stop, not a last-Rust-reference approximation.
    fn stop(&self) -> Result<(), CallbackFailure>;
}

/// The package holder selected from the original target ProcessRecord.mPkgList,
/// plus the immutable source identity of this connection. No process map is copied.
pub struct ProcessStatsAssociationRequest {
    /// Original connection kind used in the inactive/missing-holder diagnostic.
    pub kind: &'static str,
    /// Target package and version of its exact ProcessStateHolder.
    pub package: String,
    /// Target ProcessStateHolder UID.
    pub uid: u32,
    /// Target package version recorded by the same holder.
    pub version: i64,
    /// Target process name recorded by the same holder.
    pub process_name: String,
    /// Original target ProcessRecord retained for its failure diagnostic.
    pub process: super::process::ProcessRecordReportReference,
    /// Original ComponentName class, not a key shared by all providers in a process.
    pub component_class: String,
    /// Original source ProcessRecord UID.
    pub source_uid: u32,
    /// Original source ProcessRecord process name.
    pub source_process_name: String,
    /// Original connection's source package name.
    pub source_package: String,
}

/// Original ServiceState mutators reached by ActiveServices, not a second statistics owner.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ProcessStatsServiceTransition {
    /// ServiceState.setStarted.
    Started = 1,
    /// ServiceState.setBound.
    Bound = 2,
    /// ServiceState.setExecuting.
    Executing = 3,
    /// ServiceState.setForeground.
    Foreground = 4,
    /// ServiceState.setRestarting.
    Restarting = 5,
    /// ServiceState.clearCurrentOwner; `enabled` carries its `silently` argument.
    ClearOwner = 6,
}

/// The actual ActiveServices monitor blocks, invoked directly in the same platform build.
#[derive(Clone, Copy)]
pub enum ProcessStatsServiceLifecycle {
    /// Original executing transition under the ProcessStats monitor.
    ExecutionStarted,
    /// Original execution-completion transition under the same monitor.
    ExecutionFinished,
    /// Original ServiceRecord process-gone tracker cleanup.
    ProcessGone,
    /// Original bring-down tracker cleanup.
    BringDown,
    /// Original last-auto-create-binding stopped transition.
    BindingStopped,
    /// Original service-started stopped transition.
    StartedStopped,
    /// Original forced ServiceState owner clear.
    ForceClearTracker,
    /// Original crashed service entering the restarting state.
    RestartingStarted,
}

#[cfg(not(native_services_image))]
struct ProcessStatsDirectLeaseInner {
    context: *mut c_void,
    release: unsafe fn(*mut c_void),
    set_mem_factor_and_get: unsafe fn(*mut c_void, i32, &dyn Fn() -> bool, *mut i32) -> bool,
    service_transition: unsafe fn(*mut c_void, &ProcessStatsServiceKey<'_>,
        ProcessStatsServiceTransition, bool),
    add_sys_mem_usage: unsafe fn(*mut c_void, i64, i64, i64, i64, i64,
        fn(i64, i64, i64, i64, i64)),
    record_process_pss: unsafe fn(*mut c_void, &ProcessStatsPssSample<'_>),
    process_transition: unsafe fn(*mut c_void, &ProcessStatsProcess<'_>, i32),
    with_process_stats_lock: unsafe fn(*mut c_void,
        &dyn Fn() -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure>,
    start_association: unsafe fn(*mut c_void, &ProcessStatsAssociationRequest)
        -> Result<Option<Arc<dyn ProcessStatsAssociation>>, CallbackFailure>,
    update_tracking_associations: unsafe fn(*mut c_void, i64, u64) -> Result<(), CallbackFailure>,
    is_mem_factor_lowered: unsafe fn(*mut c_void) -> bool,
    should_write_now: unsafe fn(*mut c_void, u64) -> bool,
    write_state_async: unsafe fn(*mut c_void) -> Result<(), CallbackFailure>,
    activate_package: unsafe fn(*mut c_void, &str, u32, i64, &str) -> Result<(), CallbackFailure>,
    service_execution_finished: unsafe fn(*mut c_void, &ProcessStatsServiceKey<'_>, ProcessStatsServiceLifecycle, bool)
        -> Result<(), CallbackFailure>,
}

#[cfg(not(native_services_image))]
unsafe impl Send for ProcessStatsDirectLeaseInner {}
#[cfg(not(native_services_image))]
unsafe impl Sync for ProcessStatsDirectLeaseInner {}
#[cfg(not(native_services_image))]
impl Drop for ProcessStatsDirectLeaseInner {
    fn drop(&mut self) { unsafe { (self.release)(self.context) }; }
}

/// The original ProcessStatsService shared with AMS before any tracker acquisition.
#[cfg(native_services_image)]
#[derive(Clone)]
pub struct ProcessStatsDirectLease(Arc<ProcessStatsInternalOwner>);

/// Reference build lease on the original ProcessStatsService.
#[cfg(not(native_services_image))]
#[derive(Clone)]
pub struct ProcessStatsDirectLease(Arc<ProcessStatsDirectLeaseInner>);

impl ProcessStatsDirectLease {
    #[cfg(native_services_image)]
    pub(crate) fn from_owner(owner: Arc<ProcessStatsInternalOwner>) -> Self {
        Self(owner)
    }

    /// # Safety
    /// `context` must own one strong ProcessStatsService reference until `release` runs. All
    /// callbacks must use that same instance, be thread-safe, and never retain borrowed key text.
    #[allow(clippy::too_many_arguments)] // The original same-owner lease lists its concrete operations.
    #[cfg(not(native_services_image))]
    pub unsafe fn from_raw_parts(context: *mut c_void,
        release: unsafe fn(*mut c_void),
        set_mem_factor_and_get: unsafe fn(*mut c_void, i32, &dyn Fn() -> bool, *mut i32) -> bool,
        service_transition: unsafe fn(*mut c_void, &ProcessStatsServiceKey<'_>,
            ProcessStatsServiceTransition, bool),
        add_sys_mem_usage: unsafe fn(*mut c_void, i64, i64, i64, i64, i64,
            fn(i64, i64, i64, i64, i64)),
        record_process_pss: unsafe fn(*mut c_void, &ProcessStatsPssSample<'_>),
        process_transition: unsafe fn(*mut c_void, &ProcessStatsProcess<'_>, i32),
        with_process_stats_lock: unsafe fn(*mut c_void,
            &dyn Fn() -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure>,
        start_association: unsafe fn(*mut c_void, &ProcessStatsAssociationRequest)
            -> Result<Option<Arc<dyn ProcessStatsAssociation>>, CallbackFailure>,
        update_tracking_associations: unsafe fn(*mut c_void, i64, u64) -> Result<(), CallbackFailure>,
        is_mem_factor_lowered: unsafe fn(*mut c_void) -> bool,
        should_write_now: unsafe fn(*mut c_void, u64) -> bool,
        activate_package: unsafe fn(*mut c_void, &str, u32, i64, &str) -> Result<(), CallbackFailure>,
        service_execution_finished: unsafe fn(*mut c_void, &ProcessStatsServiceKey<'_>, ProcessStatsServiceLifecycle, bool)
            -> Result<(), CallbackFailure>,
        write_state_async: unsafe fn(*mut c_void) -> Result<(), CallbackFailure>)
        -> Self {
        Self(Arc::new(ProcessStatsDirectLeaseInner {
            context, release, set_mem_factor_and_get, service_transition, add_sys_mem_usage,
            record_process_pss, process_transition, with_process_stats_lock,
            start_association, update_tracking_associations,
            is_mem_factor_lowered, should_write_now,
            activate_package,
            service_execution_finished, write_state_async,
        }))
    }

    pub(crate) fn start_association(&self, request: &ProcessStatsAssociationRequest)
        -> Result<Option<Arc<dyn ProcessStatsAssociation>>, CallbackFailure> {
        #[cfg(native_services_image)]
        { self.0.start_association(request) }
        #[cfg(not(native_services_image))]
        unsafe { (self.0.start_association)(self.0.context, request) }
    }
    pub(crate) fn update_tracking_associations(&self, sequence: i64, now: u64)
        -> Result<(), CallbackFailure> {
        #[cfg(native_services_image)]
        { self.0.update_tracking_associations(sequence, now) }
        #[cfg(not(native_services_image))]
        unsafe { (self.0.update_tracking_associations)(self.0.context, sequence, now) }
    }
    pub(crate) fn is_mem_factor_lowered(&self) -> bool {
        #[cfg(native_services_image)]
        { self.0.mem_factor_lowered() }
        #[cfg(not(native_services_image))]
        unsafe { (self.0.is_mem_factor_lowered)(self.0.context) }
    }
    pub(crate) fn should_write_now(&self, now: u64) -> bool {
        #[cfg(native_services_image)]
        { self.0.should_write_now(now) }
        #[cfg(not(native_services_image))]
        unsafe { (self.0.should_write_now)(self.0.context, now) }
    }
    /// Original ProcStatsRunnable dispatch; snapshot and background write stay with the same
    /// ProcessStatsService. The caller posts this operation on the original AMS Handler.
    pub(crate) fn write_state_async(&self) -> Result<(), CallbackFailure> {
        #[cfg(native_services_image)]
        { self.0.write_state_async() }
        #[cfg(not(native_services_image))]
        unsafe { (self.0.write_state_async)(self.0.context) }
    }

    pub(crate) fn activate_package(&self, package: &str, uid: u32, version: i64, process: &str)
        -> Result<(), CallbackFailure> {
        #[cfg(native_services_image)]
        { self.0.activate_package(package, uid, version, process) }
        #[cfg(not(native_services_image))]
        unsafe { (self.0.activate_package)(self.0.context, package, uid, version, process) }
    }

    fn service_lifecycle(&self, key: &ProcessStatsServiceKey<'_>,
        lifecycle: ProcessStatsServiceLifecycle, finishing: bool) -> Result<(), CallbackFailure> {
        #[cfg(native_services_image)]
        { self.0.service_execution_finished(key, lifecycle, finishing) }
        #[cfg(not(native_services_image))]
        unsafe { (self.0.service_execution_finished)(self.0.context, key, lifecycle, finishing) }
    }

    /// One original serviceDoneExecuting ProcessStats monitor interval and time.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn service_execution_finished(&self, service_id: u64, package: &str, uid: u32,
        version: i64, process: &str, class_name: &str, persistent: bool, finishing: bool)
        -> Result<(), CallbackFailure> {
        let key = ProcessStatsServiceKey { service_id, package, uid, version,
            process, class_name, persistent };
        self.service_lifecycle(&key, ProcessStatsServiceLifecycle::ExecutionFinished, finishing)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn service_execution_started(&self, service_id: u64, package: &str, uid: u32,
        version: i64, process: &str, class_name: &str, persistent: bool)
        -> Result<(), CallbackFailure> {
        let key = ProcessStatsServiceKey { service_id, package, uid, version,
            process, class_name, persistent };
        self.service_lifecycle(&key, ProcessStatsServiceLifecycle::ExecutionStarted, false)
    }

    /// serviceProcessGone's four setters share the original mLock, factor and time;
    /// clearing the owner remains in the subsequent serviceDoneExecuting block.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn service_process_gone(&self, service_id: u64, package: &str, uid: u32,
        version: i64, process: &str, class_name: &str, persistent: bool)
        -> Result<(), CallbackFailure> {
        let key = ProcessStatsServiceKey { service_id, package, uid, version,
            process, class_name, persistent };
        self.service_lifecycle(&key, ProcessStatsServiceLifecycle::ProcessGone, false)
    }

    /// Original bringDown's setStarted/setBound and conditional owner clear
    /// share its one ProcessStats monitor, memory factor and time.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn service_brought_down(&self, service_id: u64, package: &str, uid: u32,
        version: i64, process: &str, class_name: &str, persistent: bool, clear_owner: bool)
        -> Result<(), CallbackFailure> {
        let key = ProcessStatsServiceKey { service_id, package, uid, version,
            process, class_name, persistent };
        self.service_lifecycle(&key, ProcessStatsServiceLifecycle::BringDown, clear_owner)
    }

    /// Original last-auto-create removal only changes the existing bound tracker.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn service_binding_stopped(&self, service_id: u64, package: &str, uid: u32,
        version: i64, process: &str, class_name: &str, persistent: bool)
        -> Result<(), CallbackFailure> {
        let key = ProcessStatsServiceKey { service_id, package, uid, version,
            process, class_name, persistent };
        self.service_lifecycle(&key, ProcessStatsServiceLifecycle::BindingStopped, false)
    }

    /// killServices retains the existing tracker and changes only its started state.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn service_started_stopped(&self, service_id: u64, package: &str, uid: u32,
        version: i64, process: &str, class_name: &str, persistent: bool)
        -> Result<(), CallbackFailure> {
        let key = ProcessStatsServiceKey { service_id, package, uid, version,
            process, class_name, persistent };
        self.service_lifecycle(&key, ProcessStatsServiceLifecycle::StartedStopped, false)
    }

    /// Original forceClearTracker clears this same owner silently under ProcessStats.mLock.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn service_force_clear_tracker(&self, service_id: u64, package: &str, uid: u32,
        version: i64, process: &str, class_name: &str, persistent: bool)
        -> Result<(), CallbackFailure> {
        let key = ProcessStatsServiceKey { service_id, package, uid, version,
            process, class_name, persistent };
        self.service_lifecycle(&key, ProcessStatsServiceLifecycle::ForceClearTracker, false)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn service_restarting_started(&self, service_id: u64, package: &str, uid: u32,
        version: i64, process: &str, class_name: &str, persistent: bool)
        -> Result<(), CallbackFailure> {
        let key = ProcessStatsServiceKey { service_id, package, uid, version,
            process, class_name, persistent };
        self.service_lifecycle(&key, ProcessStatsServiceLifecycle::RestartingStarted, false)
    }

    /// Calls setMemFactorLocked then getMemFactorLocked under one ProcessStats mLock interval.
    pub fn set_mem_factor_and_get(&self, factor: i32, screen_on: &dyn Fn() -> bool) -> (bool, i32) {
        #[cfg(native_services_image)]
        { self.0.set_mem_factor_and_get(factor, screen_on) }
        #[cfg(not(native_services_image))]
        {
            let mut current = 0;
            let changed = unsafe { (self.0.set_mem_factor_and_get)(self.0.context, factor, screen_on,
                &mut current) };
            (changed, current)
        }
    }

    /// Original OOM synchronized(ProcessStats.mLock) interval, with no storage
    /// borrow across the same-platform Rust consumer's actual field reads.
    pub(crate) fn with_lock(&self, consumer: &dyn Fn() -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        #[cfg(native_services_image)]
        { self.0.with_lock(consumer) }
        #[cfg(not(native_services_image))]
        unsafe { (self.0.with_process_stats_lock)(self.0.context, consumer) }
    }

    /// Updates the original package/UID/version ServiceState selected by this ServiceRecord.
    #[allow(clippy::too_many_arguments)]
    pub fn service_transition(&self, service_id: u64, package: &str, uid: u32,
        version: i64, process: &str, class_name: &str,
        persistent: bool, transition: ProcessStatsServiceTransition, enabled: bool) {
        let key = ProcessStatsServiceKey {
            service_id, package, uid, version,
            process, class_name, persistent,
        };
        #[cfg(native_services_image)]
        self.0.service_transition(&key, transition, enabled);
        #[cfg(not(native_services_image))]
        unsafe { (self.0.service_transition)(self.0.context, &key, transition, enabled) };
    }

    /// `ProcessStatsService.addSysMemUsageLocked` on the same retained mLock/state owner.
    pub fn add_sys_mem_usage(&self, cached: i64, free: i64, zram: i64,
        kernel: i64, native: i64) {
        #[cfg(native_services_image)]
        self.0.with_lock(|| {
            log_meminfo_from_kib(cached, free, zram, kernel, native);
            self.0.add_sys_mem_usage(cached, free, zram, kernel, native);
        });
        #[cfg(not(native_services_image))]
        unsafe { (self.0.add_sys_mem_usage)(self.0.context,
            cached, free, zram, kernel, native, log_meminfo_from_kib) };
    }

    /// Synchronous ProcessStatsService/ProcessState.addPss under the original monitor.
    fn record_process_pss(&self, sample: &ProcessStatsPssSample<'_>) {
        #[cfg(native_services_image)]
        self.0.record_process_pss(sample);
        #[cfg(not(native_services_image))]
        unsafe { (self.0.record_process_pss)(self.0.context, sample) };
    }

    /// Updates the original ProcessState tracker on the one ProcessStatsService instance.
    pub(crate) fn process_transition(&self, snapshot: &ProcessPssSnapshot,
        transition: i32, proc_state: i32) -> Result<(), CallbackFailure> {
        self.process_transition_at(snapshot, transition, proc_state,
            native_framework::native_handler_runtime::uptime_millis())
    }

    fn process_transition_at(&self, snapshot: &ProcessPssSnapshot,
        transition: i32, proc_state: i32, now: u64) -> Result<(), CallbackFailure> {
        let missing_version = |package: &str| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            format!("ProcessStateHolder version missing for package {package}")));
        let base_version = snapshot.long_version_code.ok_or_else(||
            missing_version(&snapshot.base_package_name))?;
        let packages = snapshot.package_names.iter().map(|package| {
            snapshot.package_versions.get(package).and_then(|version| *version)
                .map(|version| ProcessStatsPssPackage {
                    package, version,
                }).ok_or_else(|| missing_version(package))
        }).collect::<Result<Vec<_>, _>>()?;
        let raw = ProcessStatsProcess {
            base_package: &snapshot.base_package_name,
            process_name: &snapshot.key.process_name, uid: snapshot.application_uid,
            base_version, packages: &packages,
            proc_state, now,
        };
        #[cfg(native_services_image)]
        self.0.process_transition(&raw, transition);
        #[cfg(not(native_services_image))]
        unsafe { (self.0.process_transition)(self.0.context, &raw, transition) };
        Ok(())
    }
}

const MONITOR_CPU_MIN_TIME_MILLIS: u64 = 5_000;
const MONITOR_CPU_MAX_TIME_MILLIS: u64 = 0x0fff_ffff;
const BATTERY_STATS_TIME_MILLIS: u64 = 30 * 60 * 1_000;

#[allow(clippy::unnecessary_cast)] // libc timespec fields differ on 32-bit Android.
fn current_thread_time_millis() -> i64 {
    let mut value = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut value) } != 0 {
        return 0;
    }
    (value.tv_sec as i64).wrapping_mul(1_000)
        .wrapping_add((value.tv_nsec as i64) / 1_000_000)
}

type CpuStatsSink = dyn Fn(Option<&CpuSnapshot>,
    &dyn Fn(i32, i32, i32) -> Option<(u32, String)>, &mut dyn FnMut() -> bool)
    -> Result<(), CallbackFailure> + Send + Sync + 'static;

struct MemoryLevelState {
    // Guarded by the original AMS owner monitor; the Rust mutex only protects the data borrow.
    allow_lower_mem_level: bool,
    last_memory_level: i32,
    mem_factor_override: i32,
    last_num_processes: i32,
}

// Written by the real MainHandler message 79; FrameworkStatsLog's pulled atom reader is a
// separate later consumer, so do not add a synthetic read merely to satisfy dead-code lint.
#[allow(dead_code)]
#[derive(Default)]
struct CachedAppsWatermarkData {
    high_watermark: i32,
    uptime_seconds: i32,
    binder_proxy_snapshot: i32,
    free_kb: i32,
    cached_kb: i32,
    zram_kb: i32,
    kernel_kb: i32,
    num_frozen: i32,
    longest_frozen_seconds: i32,
    shortest_frozen_seconds: i32,
    mean_frozen_seconds: i32,
    average_frozen_seconds: i32,
}

struct CachedAppsWatermarkEvent { owner: Arc<AppProfiler>, now: u64 }
struct CachedAppsWatermarkDispatcher;
impl TypedEventDispatcher<CachedAppsWatermarkEvent> for CachedAppsWatermarkDispatcher {
    fn dispatch(&self, event: CachedAppsWatermarkEvent) {
        if let Err(error) = self.try_dispatch(event) { panic!("{error}"); }
    }
    fn try_dispatch(&self, event: CachedAppsWatermarkEvent)
        -> Result<(), CallbackFailure> {
        event.owner.update_cached_apps_snapshot(event.now)
    }
}

impl Default for MemoryLevelState {
    fn default() -> Self {
        Self { allow_lower_mem_level: false, last_memory_level: 0,
            mem_factor_override: -1, last_num_processes: 0 }
    }
}

struct ProcessCpuTracker {
    monitor: Monitor,
    shared: SharedProcessCpuTracker,
    last_cpu_time: AtomicI64,
    last_write_time: AtomicI64,
    mutex_free: AtomicBool,
    stopped: AtomicBool,
    sleep: Mutex<()>,
    wake: std::sync::Condvar,
}

impl ProcessCpuTracker {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            monitor: Monitor::new(),
            shared: SharedProcessCpuTracker::new(false),
            // AOSP starts both AppProfiler gates at zero. The initial tracker.init() does not
            // consume mLastCpuTime, so the first worker wake is bounded by the write interval.
            last_cpu_time: AtomicI64::new(0),
            last_write_time: AtomicI64::new(0),
            mutex_free: AtomicBool::new(true),
            stopped: AtomicBool::new(false),
            sleep: Mutex::new(()),
            wake: std::sync::Condvar::new(),
        })
    }
}

struct CpuThreadContext {
    owner: std::sync::Weak<AppProfiler>,
    tracker: Arc<ProcessCpuTracker>,
    ready: Arc<CountDownLatch>,
}

unsafe extern "C" fn release_cpu_thread(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<CpuThreadContext>()));
}

unsafe extern "C" fn run_cpu_thread(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
    let context = &*context.cast::<CpuThreadContext>();
    {
        let guard = context.tracker.monitor.enter();
        context.ready.count_down();
        // ProcessCpuTracker.init() is a baseline sample and does not advance AppProfiler's
        // mLastCpuTime gate.
        if let Err(error) = context.tracker.shared.init() { return error.into_uncaught(); }
        drop(guard);
    }
    loop {
        if context.tracker.stopped.load(Ordering::Acquire) {
            break;
        }
        let now = native_framework::native_handler_runtime::uptime_millis();
        let cpu_deadline = (context.tracker.last_cpu_time.load(Ordering::Acquire).max(0) as u64)
            .saturating_add(MONITOR_CPU_MAX_TIME_MILLIS);
        let write_deadline = (context.tracker.last_write_time.load(Ordering::Acquire).max(0) as u64)
            .saturating_add(BATTERY_STATS_TIME_MILLIS);
        let delay = cpu_deadline.min(write_deadline).saturating_sub(now);
        let guard = context.tracker.sleep.lock().unwrap_or_else(|error| error.into_inner());
        if delay > 0 {
            context.tracker.mutex_free.store(true, Ordering::Release);
            if !context.tracker.stopped.load(Ordering::Acquire) {
                let (guard, _) = context.tracker.wake.wait_timeout(guard,
                    std::time::Duration::from_millis(delay))
                    .unwrap_or_else(|error| error.into_inner());
                drop(guard);
            } else {
                drop(guard);
            }
        } else {
            drop(guard);
        }
        if context.tracker.stopped.load(Ordering::Acquire) { break; }
        // Upgrade only for this sample. Keeping a strong owner across the timed wait would
        // make AppProfiler's Drop unreachable through its own CpuThread allocation.
        let Some(owner) = context.owner.upgrade() else { break; };
        let result = (|| -> Result<(), CallbackFailure> {
            let _tracker_guard = context.tracker.monitor.enter();
            context.tracker.mutex_free.store(false, Ordering::Release);
            let now = native_framework::native_handler_runtime::uptime_millis() as i64;
            let mut snapshot = None;
            if context.tracker.last_cpu_time.load(Ordering::SeqCst)
                < now.wrapping_sub(MONITOR_CPU_MIN_TIME_MILLIS as i64) {
                context.tracker.last_cpu_time.store(now, Ordering::SeqCst);
                context.tracker.shared.update()?;
                let sampled = context.tracker.shared.snapshot();
                if sampled.good { snapshot = Some(sampled); }
            }
            let sink = owner.cpu_stats_sink()
                .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe, "AppProfiler BatteryStats CPU owner missing")))?;
            let processes = owner.cpu_processes()
                .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe, "AppProfiler ProcessList owner missing")))?;
            let resolve = |pid, user, system| processes.account_cpu_sample(pid, user, system);
            // BatteryStats holds its one Impl monitor across the optional CPU attribution and
            // this original write gate. The timestamp remains AppProfiler's volatile field;
            // it advances before scheduleWriteToDisk, even if that call subsequently throws.
            let mut should_schedule_write = || {
                if context.tracker.last_write_time.load(Ordering::SeqCst)
                    < now.wrapping_sub(BATTERY_STATS_TIME_MILLIS as i64) {
                    context.tracker.last_write_time.store(now, Ordering::SeqCst);
                    true
                } else { false }
            };
            sink(snapshot.as_ref(), &resolve, &mut should_schedule_write)
        })();
        if let Err(error) = result {
            let caught = native_framework::native_throwable_sdk::borrowed_readout(&error)
                .map_or(false, |view| !view.context.is_null()
                    && !view.operations.java_error && !view.operations.thread_death
                    && (view.operations.runtime_exception || view.operations.unknown_host
                        || view.operations.dead_system
                        || native_framework::native_binder_death::is_remote_callback_failure(&error)));
            if !caught { return error.into_future_completion().clone_failure(); }
            let view = native_framework::native_throwable_sdk::borrowed_readout(&error)
                .expect("same original Exception lease");
            let tag: Vec<_> = "ActivityManager".to_utf16_vec();
            let text: Vec<_> = "Unexpected exception collecting process stats".to_utf16_vec();
            #[cfg(target_os = "android")]
            if let Err(failure) = native_framework::native_log_output::write_exception_utf16(
                native_framework::native_log_output::SYSTEM, 6, &tag, &text, view) {
                return native_framework::native_log_output::LogPrintFailure::into_callback_failure(
                    failure).into_future_completion().clone_failure();
            }
            #[cfg(not(target_os = "android"))]
            {
                // The real Throwable printer is device-only. Do not make host CPU
                // sampling silently succeed or reconstruct this Android exception.
                let _ = (view, tag, text);
                return error.into_future_completion().clone_failure();
            }
        }
    }
    UncaughtFailure::success()
}

enum BackgroundEvent {
    DeferPss(Arc<AppProfiler>),
    StopDeferringPss(Arc<AppProfiler>),
    CollectPss(Arc<AppProfiler>),
    MemoryPressureChanged { owner: Arc<AppProfiler>, old: i32, new: i32 },
}

struct BackgroundDispatcher;
impl TypedEventDispatcher<BackgroundEvent> for BackgroundDispatcher {
    fn dispatch(&self, event: BackgroundEvent) {
        if let Err(error) = self.try_dispatch(event) {
            // BgHandler.handleMessage does not catch this exception. Keep the actual owner
            // failure payload for the shared Looper/RuntimeInit uncaught boundary.
            std::panic::panic_any(error);
        }
    }
    fn try_dispatch(&self, event: BackgroundEvent) -> Result<(), CallbackFailure> {
        match event {
            BackgroundEvent::DeferPss(owner) => owner.defer_pss_for_activity_start(),
            BackgroundEvent::StopDeferringPss(owner) => owner.stop_deferring_pss(),
            BackgroundEvent::CollectPss(owner) => owner.collect_pss_in_background(),
            BackgroundEvent::MemoryPressureChanged { owner, old, new } => {
                let consumer = owner.memory_pressure_consumer.lock()
                    .unwrap_or_else(|error| error.into_inner()).clone()
                    .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "ActiveServices memory-pressure consumer is not attached")))?;
                consumer(old, new)
            }
        }
    }
}

/// Same-AMS ActiveServices callback invoked by AppProfiler's BackgroundThread handler.
pub type MemoryPressureConsumer = dyn Fn(i32, i32) -> Result<(), CallbackFailure>
    + Send + Sync + 'static;

/// AMS.mActiveCameraUids, updated by its one AppOps OP_CAMERA active callback. It is retained
/// by the AMS component owner and read by AppProfiler during each actual process PSS sample.
#[derive(Default)]
pub struct CameraActiveUids {
    uids: Mutex<Vec<i32>>,
    registered: AtomicBool,
}

impl CameraActiveUids {
    /// Original `cameraActiveChanged`: IntArray membership/add/remove under one monitor.
    pub fn camera_active_changed(&self, uid: i32, active: bool) {
        let mut uids = self.uids.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(index) = uids.iter().position(|candidate| *candidate == uid) {
            if !active { uids.remove(index); }
        } else if active { uids.push(uid); }
    }

    /// Called only after the original AppOps registration has returned successfully.
    pub fn mark_registered(&self) { self.registered.store(true, Ordering::Release); }

    /// The actual `isCameraActiveForUid` query, not a boot-time constant false.
    pub fn is_active_for_uid(&self, uid: i32) -> Result<bool, CallbackFailure> {
        if !self.registered.load(Ordering::Acquire) {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "AMS AppOps camera-active watcher was not registered")));
        }
        Ok(self.uids.lock().unwrap_or_else(|error| error.into_inner()).contains(&uid))
    }
}

/// AMS constructor's in-process AppOpsService.startWatchingActive(OP_CAMERA) edge.
pub trait ActivityManagerCameraAppOpsSource: Send + Sync {
    /// Retains the same callback Binder after successful registration and its original error.
    fn start_watching_camera_active(&self, state: Arc<CameraActiveUids>)
        -> Result<(), CallbackFailure>;
}

// Storage borrowed beneath the one reentrant AppProfiler.mProfilerLock. No storage
// guard is retained across ATM, ProcessStats, or queue calls.
#[derive(Default)]
struct PssState {
    // Read by the original non-forced interval path, which is still explicit P1.
    #[allow(dead_code)]
    last_full_pss_time: u64,
    full_pss_pending: bool,
    pending: Vec<ProcessPssProfile>,
}

// Original AppProfiler.ProfileData360: these are the same live nullable members,
// not a fixed absence derived from the selected Home launch or ATMS's mirror.
#[derive(Default)]
struct ProfileData {
    profile_app: Option<String>,
    profile_process: Option<super::process::ProcessRecordReportReference>,
    profiler_info: Option<Arc<native_framework::native_application_thread_client::
        launch_activity_transport::NativeProfilerInfo>>,
}

/// Original AMS-owned instance, not an ActivityMetricsLogger-local profiler or settings cache.
pub struct AppProfiler {
    // Original per-full-update observations, written by ProcessStateRecord's
    // first Home/previous predicate read. They are not WM authority fields.
    has_home_process: AtomicBool,
    has_previous_process: AtomicBool,
    low_mem_detector: Option<Arc<super::low_mem_detector::LowMemDetector>>,
    memory_level: Mutex<MemoryLevelState>,
    cached_watermark: Mutex<CachedAppsWatermarkData>,
    cached_watermark_main: Mutex<Option<TypedHandler<CachedAppsWatermarkEvent>>>,
    pss_deferral_time: AtomicI64,
    activity_starting_nesting: AtomicI32,
    test_pss_mode: AtomicBool,
    profiler_monitor: Monitor,
    profile_data: Mutex<ProfileData>,
    pss_state: Mutex<PssState>,
    camera_active_uids: Arc<CameraActiveUids>,
    background: TypedHandler<BackgroundEvent>,
    memory_pressure_consumer: Mutex<Option<Arc<MemoryPressureConsumer>>>,
    process_stats: Mutex<Option<ProcessStatsDirectLease>>,
    cpu_stats_sink: Mutex<Option<Arc<CpuStatsSink>>>,
    cpu_processes: Mutex<Option<ProcessListAuthority>>,
    cpu_tracker: Mutex<Option<Arc<ProcessCpuTracker>>>,
    cpu_thread: Mutex<Option<Thread>>,
    cpu_init_latch: Arc<CountDownLatch>,
    #[cfg(target_os = "android")]
    config_observer: std::sync::Mutex<Option<ConfigObserver>>,
}
#[cfg(target_os = "android")]
type ConfigListener = dyn Fn(native_device_config_read::NativeDeviceConfigProperties)
    -> Result<(), CallbackFailure> + Send + Sync;
#[cfg(target_os = "android")]
struct ConfigObserver {
    listener: Arc<ConfigListener>,
    registration: native_device_config_read::NativeDeviceConfigListenerRegistration,
}
impl AppProfiler {
    /// Original ProcessRecord.onStartActivity's conditional setProfileProcLPf call.
    /// Own ProfileData is written first, then AMS's cached nullable ATMS mirror is called.
    pub(crate) fn set_profile_proc_from_window(&self,
        process: &super::process::ProcessServiceReference,
        internal: Option<&ActivityTaskManagerInternal>,
    ) -> Result<(), CallbackFailure> {
        let _profiler = self.profiler_monitor.enter();
        let old = self.profile_data.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).profile_process
            .replace(process.report_reference());
        drop(old);
        if let Some(internal) = internal {
            internal.set_profile_proc(Some(&process.window_handle_for_profile()))?;
        }
        Ok(())
    }

    /// ProcessRecord1461's same-H WindowProcessListener callback. The caller supplies
    /// AMS's original cached nullable mAtmInternal; no new LocalServices lookup occurs.
    pub(crate) fn clear_profiler_from_window(&self,
        internal: Option<&ActivityTaskManagerInternal>,
    ) -> Result<(), CallbackFailure> {
        let _profiler = self.profiler_monitor.enter();
        {
            let info = self.profile_data.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).profiler_info.clone();
            if info.as_ref().map_or(false, |info| info.profileFd.is_some()) {
                // The generated wire owns an FD, not the original ProfilerInfo/PFD class's
                // close receiver. Keep that positive profiling branch unpaired rather than
                // replacing close/IOException handling by an OwnedFd drop or fake success.
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "AppProfiler active ProfilerInfo.profileFd close is not paired")));
            }
        }
        // clearProfilerLPf1879 invokes each ProfileData setter in this exact order.
        // Each own-field assignment precedes its nullable ATMS mirror; no Rust storage
        // guard spans that call, and a failure leaves the original submitted prefix.
        let old_app = self.profile_data.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).profile_app.take();
        drop(old_app);
        if let Some(internal) = internal { internal.set_profile_app(None)?; }
        let old_process = self.profile_data.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).profile_process.take();
        drop(old_process);
        if let Some(internal) = internal { internal.set_profile_proc(None)?; }
        let old_info = self.profile_data.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).profiler_info.take();
        drop(old_info);
        if let Some(internal) = internal { internal.set_profiler_info(None)?; }
        Ok(())
    }

    /// Original onAppDiedLocked is distinct from onCleanupApplicationRecord. Keep the same
    /// profiler monitor through the identity test and existing reentrant clearProfiler body.
    pub(crate) fn on_app_died_locked(&self, process: &super::process::ProcessRecordReportReference,
        internal: Option<&ActivityTaskManagerInternal>)
        -> Result<(), CallbackFailure> {
        let _profiler = self.profiler_monitor.enter();
        let matches = self.profile_data.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).profile_process.as_ref()
            .map_or(false, |profile| profile.same_record(process));
        if matches { self.clear_profiler_from_window(internal)?; }
        Ok(())
    }

    pub(crate) fn on_cleanup_application_record(&self, profile: &ProcessPssProfile) {
        let _profiler = self.profiler_monitor.enter();
        // mProcessesToGc is solely the removed VM GC mechanism. The actual PSS
        // request queue and tracker cancellation remain on this same owner.
        let removed = {
            let mut state = self.pss_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.pending.iter().position(|candidate| candidate.same_profile(profile))
                .map(|index| state.pending.remove(index))
        };
        drop(removed);
        profile.abort_next_pss_time();
    }

    pub(crate) fn with_profile_rss_lock<R>(&self, read: impl FnOnce() -> R) -> R {
        let _profiler = self.profiler_monitor.enter();
        read()
    }
    pub(crate) fn note_home_process(&self) {
        self.has_home_process.store(true, Ordering::Relaxed);
    }
    pub(crate) fn note_previous_process(&self) {
        self.has_previous_process.store(true, Ordering::Relaxed);
    }
    // Original OomAdjuster.performUpdateOomAdjLSP589 full-record prefix. The same
    // canonical ProcessStateRecord cache getters below re-establish these observations.
    #[cfg(target_os = "android")]
    pub(crate) fn reset_activity_process_observations(&self) {
        self.has_previous_process.store(false, Ordering::Relaxed);
        self.has_home_process.store(false, Ordering::Relaxed);
    }
    pub(crate) fn new(background: &Handler,
        low_mem_detector: Option<Arc<super::low_mem_detector::LowMemDetector>>,
    ) -> Result<Arc<Self>, String> {
        let owner = Arc::new(Self {
            has_home_process: AtomicBool::new(false),
            has_previous_process: AtomicBool::new(false),
            low_mem_detector,
            memory_level: Mutex::new(MemoryLevelState::default()),
            cached_watermark: Mutex::new(CachedAppsWatermarkData::default()),
            cached_watermark_main: Mutex::new(None),
            // API-34 field initializer. retrieveSettings has not run at observer registration.
            pss_deferral_time: AtomicI64::new(0),
            activity_starting_nesting: AtomicI32::new(0),
            test_pss_mode: AtomicBool::new(false),
            profiler_monitor: Monitor::new(),
            profile_data: Mutex::new(ProfileData::default()),
            pss_state: Mutex::new(PssState::default()),
            camera_active_uids: Arc::new(CameraActiveUids::default()),
            background: background.create_handler(false, false)
                .typed(Arc::new(BackgroundDispatcher)),
            memory_pressure_consumer: Mutex::new(None),
            process_stats: Mutex::new(None),
            cpu_stats_sink: Mutex::new(None),
            cpu_processes: Mutex::new(None),
            cpu_tracker: Mutex::new(None),
            cpu_thread: Mutex::new(None),
            cpu_init_latch: Arc::new(CountDownLatch::one()),
            #[cfg(target_os = "android")]
            config_observer: std::sync::Mutex::new(None),
        });
        let tracker = ProcessCpuTracker::new();
        let body = Run { context: Box::into_raw(Box::new(CpuThreadContext {
            owner: Arc::downgrade(&owner), tracker: Arc::clone(&tracker),
            ready: Arc::clone(&owner.cpu_init_latch),
        })).cast(), invoke: run_cpu_thread, release: release_cpu_thread };
        let thread = unsafe { Thread::create_named(&"CpuTracker".to_utf16_vec(),
            0, Some(body)) }
            .map_err(|error| format!("ProcessCpuThread construction failed: {error:?}"))?;
        *owner.cpu_tracker.lock().unwrap_or_else(|error| error.into_inner()) = Some(tracker);
        *owner.cpu_thread.lock().unwrap_or_else(|error| error.into_inner()) = Some(thread);
        Ok(owner)
    }
    /// Original constructor-selected pressure detector, not the exported last memory level.
    /// updateLowMemStateLSP must apply its original fallback/override/modern-trim control flow;
    /// consumers must never return this raw pressure as ActivityManager.getMemoryTrimLevel.
    pub fn low_mem_detector(&self) -> Option<&Arc<super::low_mem_detector::LowMemDetector>> {
        self.low_mem_detector.as_ref()
    }

    /// Same AMS camera-active UID list passed to its constructor's AppOps registration.
    pub fn camera_active_uids(&self) -> Arc<CameraActiveUids> {
        Arc::clone(&self.camera_active_uids)
    }

    /// API-34 getLastMemoryLevelLocked. The caller must already hold this AMS instance's
    /// synchronized(this) monitor; the override is an original -1-sentinel field, not PSI.
    pub fn get_last_memory_level_locked(&self) -> i32 {
        let state = self.memory_level.lock().unwrap_or_else(|error| error.into_inner());
        if state.mem_factor_override != -1 { state.mem_factor_override }
        else { state.last_memory_level }
    }
    /// Original service-B decision while AMS owns its monitor.
    pub(crate) fn is_last_memory_level_normal(&self) -> bool {
        let state = self.memory_level.lock().unwrap_or_else(|error| error.into_inner());
        if state.mem_factor_override != -1 { state.mem_factor_override <= 0 }
        else { state.last_memory_level <= 0 }
    }

    /// API-34 appDiedLocked/killAllBackgroundProcesses write before OOM recomputation.
    pub fn set_allow_lower_mem_level_locked(&self, allow: bool) {
        self.memory_level.lock().unwrap_or_else(|error| error.into_inner())
            .allow_lower_mem_level = allow;
    }

    /// API-34 shell override. AMS first compares getLastMemoryLevelLocked and only then writes
    /// this field and triggers a full OOM update under the same monitor.
    pub fn set_mem_factor_override_locked(&self, factor: i32) {
        self.memory_level.lock().unwrap_or_else(|error| error.into_inner())
            .mem_factor_override = factor;
    }

    /// Retains the real ActiveServices reschedule consumer. Its callback must acquire the same
    /// AMS owner monitor that the original BgHandler enters before invoking ActiveServices.
    pub fn attach_memory_pressure_consumer(&self,
        consumer: Arc<MemoryPressureConsumer>) -> Result<(), String> {
        let mut slot = self.memory_pressure_consumer.lock()
            .unwrap_or_else(|error| error.into_inner());
        if slot.is_some() { return Err("AppProfiler memory-pressure consumer already attached".into()); }
        *slot = Some(consumer);
        Ok(())
    }

    /// Attaches AMS's original ProcessStatsService before the first full OOM update.
    pub fn attach_process_stats_direct_lease(&self, lease: ProcessStatsDirectLease)
        -> Result<(), String> {
        let mut slot = self.process_stats.lock().unwrap_or_else(|error| error.into_inner());
        if slot.is_some() { return Err("AppProfiler ProcessStats already attached".into()); }
        *slot = Some(lease);
        Ok(())
    }

    pub(crate) fn process_stats_lease(&self) -> Result<ProcessStatsDirectLease, CallbackFailure> {
        self.process_stats.lock().unwrap_or_else(|error| error.into_inner())
            .clone().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "AppProfiler ProcessStatsService direct lease missing")))
    }

    /// The existing same-instance ProcessStats constructor attachment is the
    /// provider startup dependency; there is no independent D06 readiness flag.
    pub fn process_stats_ready(&self) -> Result<(), String> {
        self.process_stats.lock().unwrap_or_else(|error| error.into_inner()).as_ref()
            .map(|_| ()).ok_or_else(|| "AMS ProcessStatsService is not attached".to_owned())
    }

    /// Original ProcessRecord.addPackage at generateApplicationProviders, using its real version.
    pub fn add_provider_package(&self, process: &super::process::ProcessRecordReportReference,
        package: &str, version: i64) -> Result<(), CallbackFailure> {
        let lease = self.process_stats_lease()?;
        // ProcessRecord.addPackage takes ProcessStats.mLock before PackageList.
        lease.with_lock(&|| process.add_package_for_process_stats(package, version, &lease))
    }

    /// ContentProviderConnection.startAssociationIfNeeded using its original two ProcessRecords.
    #[cfg(target_os = "android")]
    pub fn start_provider_process_stats_association(&self,
        client: &super::process::ProcessRecordReportReference,
        provider: &super::process::ProcessRecordReportReference,
        provider_package: &str, provider_class: &str, client_package: &str)
        -> Result<Option<Arc<dyn ProcessStatsAssociation>>, CallbackFailure> {
        let snapshot = provider.pss_profile_for_association().snapshot();
        let Some(version) = snapshot.package_versions.get(provider_package) else {
            native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM, "ActivityManager",
                &format!("No package in referenced provider {}: proc={}",
                    native_framework::native_intent::ComponentName::new(provider_package, provider_class).flatten_to_short_string(),
                    provider.diagnostic()))
                .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            return Ok(None);
        };
        if !provider.pss_profile_for_association().process_stats_is_active() {
            native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                "ActivityManager", &format!("Inactive holder in referenced provider {}: proc={}",
                    native_framework::native_intent::ComponentName::new(provider_package, provider_class).flatten_to_short_string(),
                    provider.diagnostic()))
                .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            return Ok(None);
        }
        let version = version.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "selected provider ProcessStateHolder has no original versionCode")))?;
        self.process_stats_lease()?.start_association(&ProcessStatsAssociationRequest {
            kind: "provider",
            package: provider_package.to_owned(), uid: provider.application_uid(), version,
            process_name: provider.process_name().to_owned(),
            process: provider.clone(),
            component_class: provider_class.to_owned(), source_uid: client.application_uid(),
            source_process_name: client.process_name().to_owned(), source_package: client_package.to_owned(),
        })
    }

    /// Original ProcessProfileRecord.onProcessActive after bindApplication, or during
    /// Original ProcessProfileRecord.onProcessActive from setSystemProcess or app.makeActive.
    pub(crate) fn process_stats_active(&self, profile: &ProcessPssProfile,
        application_thread: &binder::SpIBinder)
        -> Result<(), CallbackFailure> {
        let _profiler = self.profiler_monitor.enter();
        if !profile.snapshot().thread_attached {
            let lease = self.process_stats_lease()?;
            lease.process_transition(&profile.snapshot(), PROCESS_STATS_ACTIVE, -1)?;
            profile.set_process_stats_active(true);
        }
        profile.set_thread(Some(application_thread.clone()));
        Ok(())
    }

    /// Original ProcessProfileRecord.onProcessInactive follows the mThread/WPC clear.
    pub(crate) fn process_stats_inactive(&self, profile: &ProcessPssProfile)
        -> Result<(), CallbackFailure> {
        let _profiler = self.profiler_monitor.enter();
        if profile.process_stats_is_active() {
            self.process_stats_lease()?.process_transition(&profile.snapshot(),
                PROCESS_STATS_INACTIVE, -1)?;
            profile.set_process_stats_active(false);
        }
        profile.set_thread(None);
        Ok(())
    }

    /// Original setProcessTrackerStateLOSP, only after a targeted OOM state transition.
    pub(crate) fn process_stats_state(&self, profile: &ProcessPssProfile,
        reported_proc_state: i32) -> Result<(), CallbackFailure> {
        let _profiler = self.profiler_monitor.enter();
        if !profile.process_stats_is_active() || !profile.snapshot().thread_attached {
            return Ok(());
        }
        self.process_stats_lease()?.process_transition(&profile.snapshot(),
            PROCESS_STATS_STATE, reported_proc_state)
    }

    /// Original targeted apply's outer ProcessStats lock and setProcessTrackerStateLOSP.
    /// ProcessProfileRecord.setProcessTrackerState takes this same lock, not mProfilerLock.
    pub(crate) fn process_stats_state_for_oom(&self, process: &super::process::ProcessServiceReference)
        -> Result<(), CallbackFailure> {
        let lease = self.process_stats_lease()?;
        lease.with_lock(&|| {
            if process.application_thread_for_oom().is_none() { return Ok(()); }
            let reported = process.oom_state().reported_proc_state;
            let profile = process.oom_pss_profile();
            if profile.process_stats_is_active() && reported != super::process::PROCESS_STATE_NONEXISTENT {
                let now = native_framework::native_handler_runtime::uptime_millis();
                profile.with_process_stats_packages(&|snapshot|
                    lease.process_transition_at(snapshot, PROCESS_STATS_STATE, reported, now))?;
            }
            Ok(())
        })
    }

    /// Sets the base tracker to STATE_NOTHING and retires old fixed holders before the
    /// ProcessRecord package list is reset to ApplicationInfo's base package/version.
    pub(crate) fn process_stats_reset_packages(&self, profile: &ProcessPssProfile)
        -> Result<(), CallbackFailure> {
        let _profiler = self.profiler_monitor.enter();
        if !profile.process_stats_is_active() { return Ok(()); }
        self.process_stats_lease()?.process_transition(&profile.snapshot(),
            PROCESS_STATS_RESET_PACKAGES, -1)
    }

    /// Retains the exact AMS MainHandler identity for message 79, before any full OOM update.
    pub fn attach_cached_watermark_main_handler(&self, main: &Handler) -> Result<(), String> {
        let mut slot = self.cached_watermark_main.lock()
            .unwrap_or_else(|error| error.into_inner());
        if slot.is_some() { return Err("AppProfiler watermark MainHandler already attached".into()); }
        *slot = Some(main.typed(Arc::new(CachedAppsWatermarkDispatcher)));
        Ok(())
    }

    fn update_cached_apps_high_watermark_if_necessary(self: &Arc<Self>,
        count: i32, now: u64) -> Result<(), String> {
        let handler = self.cached_watermark_main.lock()
            .unwrap_or_else(|error| error.into_inner()).clone()
            .ok_or_else(|| "AppProfiler watermark MainHandler not attached".to_owned())?;
        {
            let mut data = self.cached_watermark.lock()
                .unwrap_or_else(|error| error.into_inner());
            if count <= data.high_watermark { return Ok(()); }
            data.high_watermark = count;
            data.uptime_seconds = (now / 1_000) as i32;
        }
        // mService.mHandler.removeMessages(79) precedes the new message. Its payload retains
        // this AppProfiler until dispatch/release; no detached snapshot worker is introduced.
        handler.handler().remove_messages(79);
        match handler.send(CachedAppsWatermarkEvent { owner: Arc::clone(self), now },
            MessageOptions { what: 79, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn update_cached_apps_snapshot(&self, now: u64) -> Result<(), CallbackFailure> {
        let processes = self.cpu_processes()
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, "AppProfiler ProcessList owner missing")))?;
        let _process = processes.process_monitor().lock();
        let mut durations = processes.cached_watermark_frozen_durations(now).map_err(|error|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error)))?;
        {
            let mut data = self.cached_watermark.lock()
                .unwrap_or_else(|error| error.into_inner());
            data.num_frozen = durations.len() as i32;
            if !durations.is_empty() {
                let total = durations.iter().fold(0i64, |sum, value| sum.wrapping_add(*value));
                let earliest = *durations.iter().max().unwrap();
                let latest = *durations.iter().min().unwrap();
                let middle = durations.len() / 2;
                let (_, median, _) = durations.select_nth_unstable(middle);
                data.longest_frozen_seconds = (earliest / 1_000) as i32;
                data.shortest_frozen_seconds = (latest / 1_000) as i32;
                data.average_frozen_seconds = (total / data.num_frozen as i64 / 1_000) as i32;
                data.mean_frozen_seconds = (*median / 1_000) as i32;
            }
            data.binder_proxy_snapshot = 0;
        }
        let counts = native_framework::native_binder_internal::binder_proxy_per_uid_counts()
            .map_err(CallbackFailure::new)?;
        for (uid, count) in counts {
            if processes.has_active_uid_record(uid).map_err(|error|
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error)))? {
                let mut data = self.cached_watermark.lock()
                    .unwrap_or_else(|error| error.into_inner());
                data.binder_proxy_snapshot = data.binder_proxy_snapshot.wrapping_add(count);
            }
        }
        let mem = native_framework::MemInfoReader::default();
        mem.read_mem_info()?;
        let mut data = self.cached_watermark.lock()
            .unwrap_or_else(|error| error.into_inner());
        data.free_kb = mem.free_size_kb() as i32;
        data.cached_kb = mem.cached_size_kb() as i32;
        data.zram_kb = mem.zram_total_size_kb() as i32;
        data.kernel_kb = mem.kernel_used_size_kb() as i32;
        Ok(())
    }

    fn post_memory_pressure_changed(self: &Arc<Self>, old: i32, new: i32)
        -> Result<(), CallbackFailure> {
        // EventLogTags.am_mem_factor writes current then previous as two integer list items.
        let _ = native_framework::native_event_log_client::write_event_array(30_050, Some(&[
            native_framework::native_event_log_client::EventItem::Int32(new),
            native_framework::native_event_log_client::EventItem::Int32(old),
        ]));
        native_framework::native_framework_stats_log_memory_client::memory_factor_state_changed(new);
        let event = BackgroundEvent::MemoryPressureChanged {
            owner: Arc::clone(self), old, new,
        };
        match self.background.send(event,
            MessageOptions { what: 4, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// The original full-OOM writer. This currently retains an explicit missing-owner gate at
    /// the ProcessStats transaction instead of exporting a fabricated last level to Job. The
    /// caller keeps the AMS owner/process monitors across this call.
    pub(crate) fn update_low_mem_state_lsp(self: &Arc<Self>, num_cached: i32,
        num_empty: i32, _num_trimming: i32, _now: u64,
        constants: &dyn OomAdjusterContentProviderPolicySource,
        application_threads: &dyn OomAdjusterApplicationThreadSource)
        -> Result<bool, CallbackFailure> {
        let incomplete = |message: &'static str| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported, message));
        let owner_error = |message: String| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, message));
        let mut mem_factor = if let Some(detector) = self.low_mem_detector()
            .filter(|detector| detector.is_available()) {
            detector.get_mem_factor()
        } else if num_cached <= constants.cur_trim_cached_processes()
            && num_empty <= constants.cur_trim_empty_processes() {
            let total = num_cached.wrapping_add(num_empty);
            if total <= 3 { 3 } else if total <= 5 { 2 } else { 1 }
        } else {
            0
        };
        let (old, override_value, allow_lower, last_num_processes) = {
            let state = self.memory_level.lock().unwrap_or_else(|error| error.into_inner());
            (state.last_memory_level, state.mem_factor_override,
                state.allow_lower_mem_level, state.last_num_processes)
        };
        let overridden = override_value != -1;
        if overridden { mem_factor = override_value; }
        if mem_factor > old && !overridden {
            let keep_last = if !allow_lower {
                true
            } else {
                let processes = self.cpu_processes()
                    .ok_or_else(|| incomplete("AppProfiler ProcessList owner missing"))?;
                let state = processes.shared_state();
                let global = state.lock();
                (global.processes.lru_size() as i32) >= last_num_processes
            };
            if keep_last { mem_factor = old; }
        }
        if mem_factor != old {
            self.post_memory_pressure_changed(old, mem_factor)?;
        }
        self.update_cached_apps_high_watermark_if_necessary(
            num_cached.wrapping_add(num_empty), _now).map_err(owner_error)?;
        let processes = self.cpu_processes()
            .ok_or_else(|| incomplete("AppProfiler ProcessList owner missing"))?;
        let activity_task = processes.cached_activity_task_internal();
        let stats = self.process_stats.lock().unwrap_or_else(|error| error.into_inner())
            .clone().ok_or_else(|| incomplete("AppProfiler ProcessStatsService direct lease missing"))?;
        let (_all_changed, _tracker_mem_factor) = stats.set_mem_factor_and_get(mem_factor,
            &|| activity_task.as_ref().map_or(true, |internal| !internal.is_sleeping()));
        if constants.use_modern_trim() {
            // forEachLruProcessesLOSP(true) walks the original forward LRU, clearing the
            // proc-state-changed bit before testing pending UI cleanup for each live record.
            let lru_size = {
                let state = processes.shared_state();
                let global = state.lock();
                global.processes.lru_size()
            };
            for index in 0..lru_size {
                let app = processes.modern_trim_record_at(index).map_err(owner_error)?;
                let background = app.proc_state >= PROCESS_STATE_IMPORTANT_BACKGROUND
                    && app.proc_state < PROCESS_STATE_CACHED_ACTIVITY;
                let should_trim = if background { true } else {
                    app.system_no_ui().ok_or_else(||
                        incomplete("persistent process systemNoUi producer is unfinished"))?
                };
                if !should_trim || !app.pending_ui_clean() { continue; }
                if let Some(thread) = app.application_thread().as_ref() {
                    // Framework BinderProxy catches only the checked RemoteException branch;
                    // local/service exceptions retain their original Status in the failure.
                    match application_threads.schedule_trim_memory(thread, 20) {
                        Ok(()) => app.clear_pending_ui_clean()?,
                        Err(status) if status.is_remote_transport_failure() => {},
                        Err(status) => return Err(CallbackFailure::new(status)),
                    }
                }
            }
            // The original modern branch returns false, before the legacy level/count
            // writers and regardless of ProcessStats.setMemFactorLocked's changed result.
            return Ok(false);
        }
        // The configured legacy path requires its distinct LRU trim sweep and state writer.
        Err(incomplete("AppProfiler legacy low-memory trim sweep is unfinished"))
    }

    /// Attaches the existing BatteryStats CPU owner before AMS.start reaches AppProfiler.
    pub fn attach_cpu_stats_sink(&self, sink: Arc<CpuStatsSink>) -> Result<(), String> {
        let mut current = self.cpu_stats_sink.lock().unwrap_or_else(|error| error.into_inner());
        if current.is_some() { return Err("AppProfiler CPU stats sink already attached".into()); }
        *current = Some(sink);
        Ok(())
    }
    /// Retains the one AMS ProcessList for mPidsSelfLocked CPU attribution.
    pub fn attach_cpu_processes(&self, processes: ProcessListAuthority) -> Result<(), String> {
        let mut current = self.cpu_processes.lock().unwrap_or_else(|error| error.into_inner());
        if current.is_some() { return Err("AppProfiler ProcessList already attached".into()); }
        *current = Some(processes);
        Ok(())
    }
    fn cpu_processes(&self) -> Option<ProcessListAuthority> {
        self.cpu_processes.lock().unwrap_or_else(|error| error.into_inner()).clone()
    }
    fn cpu_stats_sink(&self) -> Option<Arc<CpuStatsSink>> {
        self.cpu_stats_sink.lock().unwrap_or_else(|error| error.into_inner()).clone()
    }
    /// Original getCpuTimeForPid invokes the same ProcessCpuTracker's direct per-PID
    /// reader, without acquiring its sampling monitor or constructing another tracker.
    pub fn cpu_time_for_pid(&self, pid: i32) -> Result<i64, CallbackFailure> {
        let tracker = self.cpu_tracker.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "AppProfiler ProcessCpuTracker is absent")))?;
        Ok(tracker.shared.cpu_time_for_pid(pid))
    }

    /// ProcessCpuThread startup prefix: constructed plain Thread, tracker monitor initialization, latch
    /// wait, and timed monitor wait/notify. Per-process CPU/BatteryStats and PSS are unfinished.
    pub fn on_activity_manager_internal_added(self: &Arc<Self>) -> Result<(), String> {
        if self.cpu_stats_sink().is_none() {
            return Err("AppProfiler BatteryStats CPU owner missing".into());
        }
        if self.cpu_processes().is_none() {
            return Err("AppProfiler ProcessList owner missing".into());
        }
        let thread = self.cpu_thread.lock().unwrap_or_else(|error| error.into_inner())
            .as_ref().cloned().ok_or_else(|| "ProcessCpuThread missing".to_owned())?;
        let started = unsafe { thread.start() };
        if started.code != 0 {
            return Err("ProcessCpuThread start failed".into());
        }
        self.cpu_init_latch.await_interruptibly().map_err(|error| {
            // Slog.wtf(TAG, ..., e) consumes the original AQS InterruptedException,
            // including its captured stack/readout, before restoring the interrupt bit.
            let original = error.into_uncaught();
            let cause = native_throwable_print_abi::Cause {
                context: original.error.payload,
                release: original.error.destroy,
                describe: original.error.describe,
                print_stack: original.print_stack,
                readout: original.readout,
            };
            let reported = unsafe { native_framework::native_log_wtf::wtf_exception(native_framework::native_log_wtf::SYSTEM,
                "ActivityManager", "Interrupted wait during start", cause) };
            if let Err(reporting) = reported {
                return format!("AppProfiler Slog.wtf failed: {reporting}");
            }
            let interrupted = Thread::current().interrupt();
            assert!(interrupted.payload.is_null(), "self interrupt is non-throwing");
            "Interrupted wait during start".to_owned()
        })?;
        Ok(())
    }
    /// AOSP updateCpuStats: producers notify the ProcessCpuThread object only if the previous
    /// sample is older than five seconds and the producer wins the mutex-free CAS.
    pub fn update_cpu_stats(&self) {
        let tracker = self.cpu_tracker.lock().unwrap_or_else(|error| error.into_inner()).clone();
        let Some(tracker) = tracker else { return; };
        let now = native_framework::native_handler_runtime::uptime_millis() as i64;
        if tracker.last_cpu_time.load(Ordering::Acquire) >= now - MONITOR_CPU_MIN_TIME_MILLIS as i64 {
            return;
        }
        if tracker.mutex_free.compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            let _sleep = tracker.sleep.lock().unwrap_or_else(|error| error.into_inner());
            tracker.wake.notify_one();
        }
    }


    /// Original applyOomAdjLSP profiler interval. This is the retained ProcessRecord's
    /// same profile, including when its ProcessMap or LRU membership later changes.
    pub(crate) fn apply_oom_profile_state(self: &Arc<Self>,
        process: &super::process::ProcessServiceReference, now: u64, force_update: bool)
        -> Result<(), CallbackFailure> {
        let _profiler = self.profiler_monitor.enter();
        let profile = process.oom_pss_profile();
        profile.update_from_oom_state(process);
        self.update_next_pss_time_lpf(process.oom_current_process_state(),
            &profile, now, force_update)
    }

    fn update_next_pss_time_lpf(self: &Arc<Self>, proc_state: i32,
        profile: &ProcessPssProfile, now: u64, force_update: bool)
        -> Result<(), CallbackFailure> {
        if !force_update {
            if now as i64 <= profile.next_pss_time() as i64 {
                let last_pss_limit = (profile.last_pss_time() as i64).wrapping_add(3_600_000);
                let last_state = profile.last_state_time() as i64;
                let min_from_state_change = if self.test_pss_mode.load(Ordering::SeqCst) {
                    10_000
                } else { 15_000 };
                if now as i64 <= last_pss_limit.max(last_state.wrapping_add(min_from_state_change)) {
                    return Ok(());
                }
            }
            if !self.request_pss_lpf(profile, proc_state)? { return Ok(()); }
        }
        // Original argument evaluation reads the live test flag, then ATM.isSleeping;
        // mProfilerLock remains held but neither Rust storage mutex spans the ATM call.
        let test = self.test_pss_mode.load(Ordering::SeqCst);
        let processes = self.cpu_processes().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let atm = processes.cached_activity_task_internal()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let sleeping = atm.is_sleeping();
        profile.compute_and_set_next_pss_time(proc_state, test, sleeping, now);
        Ok(())
    }

    fn request_pss_lpf(self: &Arc<Self>, profile: &ProcessPssProfile, proc_state: i32)
        -> Result<bool, CallbackFailure> {
        let (already_pending, is_first) = {
            let state = self.pss_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.pending.iter().any(|candidate| candidate.same_profile(profile)),
                state.pending.is_empty())
        };
        if already_pending { return Ok(false); }
        if is_first {
            let deferral = if self.pss_deferral_time.load(Ordering::SeqCst) > 0
                && self.activity_starting_nesting.load(Ordering::SeqCst) > 0 {
                self.pss_deferral_time.load(Ordering::SeqCst)
            } else { 0 };
            self.send_pss_collection_delayed(deferral)?;
        }
        profile.set_single_pss_request(proc_state);
        self.pss_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending.push(profile.clone());
        Ok(true)
    }

    fn send_pss_collection_delayed(self: &Arc<Self>, delay: i64)
        -> Result<(), CallbackFailure> {
        match self.background.send_delayed(BackgroundEvent::CollectPss(Arc::clone(self)),
            delay.max(0) as u64, MessageOptions { what: 1, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn defer_pss_for_activity_start(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if self.pss_deferral_time.load(Ordering::SeqCst) > 0 {
            {
                let _profiler = self.profiler_monitor.enter();
                let has_pending = !self.pss_state.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).pending.is_empty();
                if has_pending {
                    self.background.handler().remove_messages(1);
                    self.send_pss_collection_delayed(self.pss_deferral_time.load(Ordering::SeqCst))?;
                }
            }
            self.activity_starting_nesting.fetch_add(1, Ordering::SeqCst);
            let delay = self.pss_deferral_time.load(Ordering::SeqCst).max(0) as u64;
            match self.background.send_delayed(BackgroundEvent::StopDeferringPss(Arc::clone(self)),
                delay, MessageOptions { what: 3, ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => {},
                Err(HandlerError::CallbackFailed(error)) => return Err(error),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        Ok(())
    }

    fn stop_deferring_pss(&self) -> Result<(), CallbackFailure> {
        let nesting = self.activity_starting_nesting.fetch_sub(1, Ordering::SeqCst).wrapping_sub(1);
        if nesting < 0 {
            native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                "ActivityManager", "Activity start nesting undercount!")
                .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            self.activity_starting_nesting.fetch_add(1, Ordering::SeqCst);
        }
        Ok(())
    }

    /// API-34 `requestPssAllProcsLPr`, entered under AMS mProcLock after the ordered
    /// LOCKED_BOOT_COMPLETED result receiver. This retains each canonical profile in LRU order.
    pub fn request_pss_all_procs_lpr(self: &Arc<Self>, now: u64, always: bool,
        mem_lowered: bool) -> Result<(), CallbackFailure> {
        let processes = self.cpu_processes().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "AppProfiler ProcessList owner missing")))?;
        let sleeping = processes.cached_activity_task_internal()
            .as_ref().map_or(false, |internal| internal.is_sleeping());
        // Collect the canonical LRU before entering mProfilerLock: attach/death/OOM take
        // AMS/mProcLock first and then this profiler lock, never the reverse order.
        let profiles = processes.pss_profiles_in_lru_order();
        let _profiler = self.profiler_monitor.enter();
        let mut state = self.pss_state.lock().unwrap_or_else(|error| error.into_inner());
        // The non-forced OOM path supplies the live ActivityManagerConstants intervals; it
        // must not borrow the boot-time always=true result as its interval policy.
        if !always {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "AppProfiler non-forced full PSS interval policy is unfinished")));
        }
        state.last_full_pss_time = now;
        state.full_pss_pending = true;
        for profile in state.pending.iter().rev() { profile.abort_next_pss_time(); }
        state.pending.clear();
        for profile in profiles {
            let snapshot = profile.snapshot();
            if !snapshot.thread_attached
                || snapshot.set_proc_state == super::process::PROCESS_STATE_NONEXISTENT {
                continue;
            }
            if mem_lowered || (always && now > snapshot.last_state_time.saturating_add(1_000))
                || now > snapshot.last_state_time.saturating_add(1_200_000) {
                profile.request_full_pss(now, 2, sleeping); // ADD_PSS_INTERNAL_ALL_POLL
                state.pending.push(profile);
            }
        }
        if !self.background.handler().has_messages(1, None) {
            match self.background.send(BackgroundEvent::CollectPss(Arc::clone(self)),
                MessageOptions { what: 1, ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => {},
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        Ok(())
    }

    fn update_cpu_stats_now_for_full_pss(&self) -> Result<CpuSnapshot, CallbackFailure> {
        let tracker = self.cpu_tracker.lock().unwrap_or_else(|error| error.into_inner())
            .clone().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "AppProfiler ProcessCpuTracker missing")))?;
        let _monitor = tracker.monitor.enter();
        tracker.mutex_free.store(false, Ordering::Release);
        let now = native_framework::native_handler_runtime::uptime_millis() as i64;
        if tracker.last_cpu_time.load(Ordering::SeqCst)
            < now.wrapping_sub(MONITOR_CPU_MIN_TIME_MILLIS as i64) {
            tracker.last_cpu_time.store(now, Ordering::SeqCst);
            tracker.shared.update()?;
        }
        let snapshot = tracker.shared.snapshot();
        let sink = self.cpu_stats_sink().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "AppProfiler BatteryStats CPU owner missing")))?;
        let processes = self.cpu_processes().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "AppProfiler ProcessList owner missing")))?;
        let resolve = |pid, user, system| processes.account_cpu_sample(pid, user, system);
        let mut should_schedule_write = || {
            if tracker.last_write_time.load(Ordering::SeqCst)
                < now.wrapping_sub(BATTERY_STATS_TIME_MILLIS as i64) {
                tracker.last_write_time.store(now, Ordering::SeqCst);
                true
            } else { false }
        };
        sink(if snapshot.good { Some(&snapshot) } else { None },
            &resolve, &mut should_schedule_write)?;
        Ok(snapshot)
    }

    /// Original updateCpuStatsNow invoked by the ANR auxiliary Future and again after get.
    pub fn update_cpu_stats_now_for_anr(&self) -> Result<(), CallbackFailure> {
        self.update_cpu_stats_now_for_full_pss().map(|_| ())
    }
    /// Original printCurrentCpuState keeps the same global false tracker monitor and
    /// allocation through the caller's synchronous original printCurrentState(time,10).
    pub fn with_anr_cpu_tracker<R>(&self, body: impl FnOnce(&SharedProcessCpuTracker) -> R)
        -> Result<R, CallbackFailure> {
        let tracker = self.cpu_tracker.lock().unwrap_or_else(|error| error.into_inner())
            .clone().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "AppProfiler original CPU tracker missing")))?;
        let _monitor = tracker.monitor.enter();
        Ok(body(&tracker.shared))
    }

    fn collect_pss_in_background(&self) -> Result<(), CallbackFailure> {
        let full = {
            let _profiler = self.profiler_monitor.enter();
            let mut state = self.pss_state.lock().unwrap_or_else(|error| error.into_inner());
            let full = state.full_pss_pending;
            state.full_pss_pending = false;
            full
        };
        if full {
            let snapshot = self.update_cpu_stats_now_for_full_pss()?;
            let processes = self.cpu_processes().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "AppProfiler ProcessList owner missing")))?;
            let mut native_total_pss = 0i64;
            for stats in snapshot.stats.iter().filter(|stats|
                stats.vsize > 0 && stats.uid < 10_000) {
                if processes.has_managed_pid(stats.pid) { continue; }
                native_total_pss = native_total_pss.wrapping_add(
                    native_framework::native_debug_pss_client::get_pss(stats.pid).pss);
            }
            let memory = native_framework::MemInfoReader::default();
            memory.read_mem_info()?;
            let lease = self.process_stats.lock().unwrap_or_else(|error| error.into_inner())
                .clone().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "AppProfiler ProcessStatsService direct lease missing")))?;
            lease.add_sys_mem_usage(memory.cached_size_kb(), memory.free_size_kb(),
                memory.zram_total_size_kb(), memory.kernel_used_size_kb(), native_total_pss);
        }
        loop {
            let (profile, before) = {
                let _profiler = self.profiler_monitor.enter();
                let mut state = self.pss_state.lock().unwrap_or_else(|error| error.into_inner());
                if state.pending.is_empty() { return Ok(()); }
                let profile = state.pending.remove(0);
                let before = profile.snapshot();
                let now = native_framework::native_handler_runtime::uptime_millis();
                if !before.thread_attached || before.pss_proc_state != before.set_proc_state
                    || before.last_pss_time.saturating_add(1_000) >= now {
                    profile.abort_next_pss_time();
                    continue;
                }
                (profile, before)
            };
            // CachedAppOptimizer mutates this same canonical ProcessRecord; its one-frozen-
            // sample bit is advanced even if the camera branch subsequently skips this PSS.
            let skip_frozen = profile.skip_pss_due_to_frozen();
            let skip = if skip_frozen { true } else {
                self.camera_active_uids.is_active_for_uid(before.application_uid as i32)?
            };
            let start_cpu = current_thread_time_millis();
            let sample = if skip { native_framework::native_debug_pss_client::PssSample::default() }
                else { native_framework::native_debug_pss_client::get_pss(before.pid) };
            let duration = current_thread_time_millis().wrapping_sub(start_cpu);
            let _profiler = self.profiler_monitor.enter();
            let after = profile.snapshot();
            if sample.pss == 0 || !after.thread_attached
                || after.set_proc_state != before.pss_proc_state
                || after.pid != before.pid || after.last_pss_time != before.last_pss_time {
                profile.abort_next_pss_time();
                continue;
            }
            profile.commit_next_pss_time();
            self.record_pss_sample_lpf(&profile, &after, sample, duration)?;
        }
    }

    fn record_pss_sample_lpf(&self, profile: &ProcessPssProfile,
        snapshot: &super::process::ProcessPssSnapshot,
        sample: native_framework::native_debug_pss_client::PssSample, duration: i64)
        -> Result<(), CallbackFailure> {
        use native_framework::native_event_log_client::EventItem;
        let _ = native_framework::native_event_log_client::write_event_array(30_047, Some(&[
            EventItem::Int32(snapshot.pid), EventItem::Int32(snapshot.application_uid as i32),
            EventItem::String(&snapshot.key.process_name),
            EventItem::Int64(sample.pss.wrapping_mul(1_024)),
            EventItem::Int64(sample.uss.wrapping_mul(1_024)),
            EventItem::Int64(sample.swap_pss.wrapping_mul(1_024)),
            EventItem::Int64(sample.rss.wrapping_mul(1_024)),
            EventItem::Int32(snapshot.pss_stat_type),
            EventItem::Int32(snapshot.pss_proc_state), EventItem::Int64(duration),
        ]));
        let now = native_framework::native_handler_runtime::uptime_millis();
        profile.record_sample_fields(now, snapshot.pss_proc_state,
            sample.pss, sample.swap_pss, sample.rss);
        snapshot.long_version_code.ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "ProcessRecord.info.longVersionCode missing for ProcessStats PSS")))?;
        let packages = snapshot.package_names.iter().map(|package| {
            snapshot.package_versions.get(package).and_then(|version| *version)
                .map(|version| ProcessStatsPssPackage { package, version }).ok_or_else(||
                    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                        format!("ProcessStateHolder version missing for package {package}"))))
        }).collect::<Result<Vec<_>, _>>()?;
        let lease = self.process_stats.lock().unwrap_or_else(|error| error.into_inner())
            .clone().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "AppProfiler ProcessStatsService direct lease missing")))?;
        if profile.process_stats_is_active() {
            lease.record_process_pss(&ProcessStatsPssSample {
                process_name: &snapshot.key.process_name,
                uid: snapshot.application_uid,
                packages: &packages,
                pss: sample.pss,
                uss: sample.uss,
                rss: sample.rss,
                stat_type: snapshot.pss_stat_type,
                duration,
            });
        }
        for holder in &packages {
            native_framework::native_framework_stats_log_memory_client::process_memory_stat_reported(
                &native_framework::native_framework_stats_log_memory_client::ProcessMemoryStatReported {
                    uid: snapshot.application_uid as i32,
                    process_name: &snapshot.key.process_name,
                    package_name: holder.package,
                    pss_kb: sample.pss, uss_kb: sample.uss, rss_kb: sample.rss,
                    stat_type: snapshot.pss_stat_type, duration_ms: duration,
                    app_version: holder.version,
                    current_hosting_component_types: snapshot.current_hosting_component_types as i32,
                    historical_hosting_component_types: snapshot.historical_hosting_component_types as i32,
                });
        }
        Ok(())
    }
    #[cfg(target_os = "android")]
    /// Reads PSS deferral then registers the original main-executor DeviceConfig listener.
    pub fn retrieve_settings(self: &Arc<Self>, config: &native_device_config_system_server::SystemServerDeviceConfig,
        main: &Handler,
    ) -> Result<(), String> {
        use native_device_config_read::DeviceConfigInterface;
        const KEY: &str = "activity_start_pss_defer";
        // AOSP reads before registering, then assigns the read value after registration.
        let value = config.get_long("activity_manager", KEY, 0).map_err(|error| error.to_string())?;
        let listener = self.config_observer.lock().unwrap().as_ref()
            .map(|observer| observer.listener.clone()).unwrap_or_else(|| {
                let owner = Arc::downgrade(self);
                Arc::new(move |properties: native_device_config_read::NativeDeviceConfigProperties| {
                    if properties.properties.contains_key(KEY) {
                        if let Some(owner) = owner.upgrade() {
                            owner.pss_deferral_time.store(native_device_config_properties::get_long(
                                &properties.properties, KEY, 0), Ordering::SeqCst);
                        }
                    }
                    Ok(())
                })
            });
        let registration = config.register_handler_namespace_listener("activity_manager",
            native_framework::native_handler_runtime::HandlerExecutor::new(main), listener.clone())
            .map_err(|error| error.to_string())?;
        *self.config_observer.lock().unwrap() = Some(ConfigObserver { listener, registration });
        self.pss_deferral_time.store(value, Ordering::SeqCst);
        Ok(())
    }
    /// Original onActivityLaunched queues DEFER_PSS_MSG at the front only when enabled.
    pub fn on_activity_launched(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if self.pss_deferral_time.load(Ordering::SeqCst) > 0 {
            match self.background.send_at_front(BackgroundEvent::DeferPss(Arc::clone(self)),
                MessageOptions { what: 2, ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => {}, // AOSP ignores sendMessage's false.
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        Ok(())
    }
}
impl Drop for AppProfiler {
    fn drop(&mut self) {
        if let Some(tracker) = self.cpu_tracker.get_mut().unwrap_or_else(|error| error.into_inner()).take() {
            let _sleep = tracker.sleep.lock().unwrap_or_else(|error| error.into_inner());
            tracker.stopped.store(true, Ordering::Release);
            tracker.wake.notify_all();
        }
        if let Some(thread) = self.cpu_thread.get_mut().unwrap_or_else(|error| error.into_inner()).take() {
            let _ = thread.interrupt();
        }
        #[cfg(target_os = "android")]
        if let Some(observer) = self.config_observer.get_mut().unwrap().take() {
            if let Err(error) = observer.registration.unregister() {
                log::error!("AppProfiler DeviceConfig listener removal failed: {error}");
            }
        }
    }
}
