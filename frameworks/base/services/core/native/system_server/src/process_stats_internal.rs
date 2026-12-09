// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ProcessStatsService owner and its original persistent running statistics.
#[cfg(native_services_image)]
use native_framework::native_system;
#[cfg(not(native_services_image))]
use native_system_sdk as native_system;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[path = "process_stats_persistence.rs"]
mod persistence;
use native_framework::native_local_services::{self, DuplicateService};
use native_framework::native_system_properties::get;
use native_framework::native_handler_runtime::{CallbackFailure, elapsed_realtime_millis, uptime_millis};
use native_file_path_client::{FilePath, OperationError};
use crate::native_activity_manager_runtime::app_profiler::{ProcessStatsDirectLease,
    ProcessStatsProcess, ProcessStatsPssSample, ProcessStatsServiceKey,
    ProcessStatsServiceTransition, ProcessStatsServiceLifecycle, PROCESS_STATS_ACTIVE, PROCESS_STATS_INACTIVE,
    PROCESS_STATS_RESET_PACKAGES, PROCESS_STATS_STATE,
    ProcessStatsAssociation, ProcessStatsAssociationRequest};
use native_monitor_client::Monitor;
use std::{collections::BTreeMap, fs, sync::{Arc, Mutex, Weak}};
#[cfg(not(native_services_image))]
use std::ffi::c_void;
pub struct ProcessStatsInternalOwner {
    monitor: Monitor,
    state: Mutex<State>,
    persistence: persistence::Persistence,
}
const STATE_NOTHING: i32 = -1;
const FLAG_SHUTDOWN: u32 = 1 << 1;
const FLAG_SYSPROPS: u32 = 1 << 2;
const SYS_MEM_USAGE_COUNT: usize = 16;
const PROCESS_STATE_TO_STATE: [i32; 20] = [
    0, 0, 1, 2, 3, 4, 5, 6, 6, 7, 8, 10, 1, 11, 12, 13, 14, 14, 14, 14,
];
const STATE_HOME: i32 = 12;
struct State {
    start_clock: i64,
    start_clock_string: Vec<u16>,
    base_dir: FilePath,
    current_file: FilePath,
    page_types: Vec<PageType>,
    sysprops_changed: bool,
    runtime: String,
    mem_factor: i32,
    last_mem_only_state: i32,
    mem_factor_lowered: bool,
    num_aggregated: i32,
    end_realtime: u64,
    end_uptime: u64,
    table_sequence: i32,
    has_swapped_out_pss: bool,
    start_realtime: u64,
    start_uptime: u64,
    start_time: u64,
    flags: u32,
    commit_pending: bool,
    shutting_down: bool,
    last_write: u64,
    mem_factor_durations: [u64; 8],
    sys_mem_usage: [[i64; SYS_MEM_USAGE_COUNT]; 8],
    // ProcessStats.mPackages contains one ServiceState per package/UID/version/class. The
    // ServiceRecord producer below is the only writer; setMemFactorLocked walks this same map.
    services: BTreeMap<ServiceKey, ServiceStats>,
    processes: BTreeMap<ProcessKey, ProcessServiceCounts>,
    // ProcessStats.mProcesses is keyed by (processName, uid) and is the common ProcessState.
    // mPackages' ProcessStateHolder rows remain keyed separately by package/version below.
    common_processes: BTreeMap<(String, u32), CommonProcess>,
    uid_states: BTreeMap<u32, UidProcessStats>,
    // Original PackageState.mAssociations and ProcessStats.mTrackingAssociations.
    associations: BTreeMap<AssociationKey, Arc<Mutex<AssociationStats>>>,
    tracking_associations: Vec<Arc<Mutex<AssociationSource>>>,
    next_inverse_proc_state_warning_uptime: i64,
    skipped_inverse_proc_state_warning_count: i32,
    // Persisted with ProcessStats once its original binary writer is reached; full boot poll
    // already updates these counters under mLock.
    pss_type_counts: [(i64, i64); 5],
}
struct PageType { node: i32, zone: String, label: String, sizes: Vec<i32> }

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
struct ServiceKey { package: String, uid: u32, version: i64, class_name: String }
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
struct ProcessKey { package: String, uid: u32, version: i64, name: String }
#[derive(Default)]
struct ProcessServiceCounts { active: i32, started: i32, pss: Option<Arc<Mutex<ProcessPssState>>> }

struct CommonProcess { package: ProcessKey, tracker: Arc<Mutex<ProcessPssState>> }

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
struct AssociationKey { process: ProcessKey, component_class: String }

#[derive(Clone, Eq, PartialEq)]
struct AssociationSourceKey { uid: u32, process: String, package: String }
impl AssociationSourceKey {
    fn hash(&self) -> i32 {
        fn string_hash(text: &str) -> i32 {
            text.encode_utf16().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(unit as i32))
        }
        self.uid as i32 ^ string_hash(&self.process) ^ string_hash(&self.package).wrapping_mul(33)
    }
}

struct AssociationStats {
    key: AssociationKey,
    target: Arc<Mutex<ProcessPssState>>,
    sources: Vec<(AssociationSourceKey, Arc<Mutex<AssociationSource>>)>,
    total_nesting: i32,
    total_start_uptime: i64,
    total_count: i32,
    total_duration: i64,
    total_active_nesting: i32,
    total_active_start_uptime: i64,
    total_active_count: i32,
    total_active_duration: i64,
}

struct AssociationSource {
    key: AssociationSourceKey,
    // Inward links avoid the original Java member cycles. AssociationStats and
    // the escaped SourceState lease retain both original target allocations.
    association: Option<Weak<Mutex<AssociationStats>>>,
    // Original final SourceState.mTargetProcess, captured when this source was
    // constructed. AssociationState.setProcess does not retarget old sources.
    target_process: Weak<Mutex<ProcessPssState>>,
    common_source: Option<Arc<Mutex<AssociationSource>>>,
    proc_state_sequence: i32,
    proc_state: i32,
    in_tracking_list: bool,
    nesting: i32,
    count: i32,
    start_uptime: i64,
    duration: i64,
    tracking_uptime: i64,
    active_nesting: i32,
    active_count: i32,
    active_proc_state: i32,
    active_start_uptime: i64,
    active_duration: i64,
    active_durations: Option<BTreeMap<i32, i64>>,
}

impl AssociationSource {
    fn new(key: AssociationSourceKey, association: Option<Weak<Mutex<AssociationStats>>>,
        target_process: Weak<Mutex<ProcessPssState>>) -> Self {
        Self { key, association, target_process, common_source: None,
            proc_state_sequence: -1, proc_state: STATE_NOTHING, in_tracking_list: false,
            nesting: 0, count: 0, start_uptime: 0, duration: 0, tracking_uptime: 0,
            active_nesting: 0, active_count: 0, active_proc_state: STATE_NOTHING,
            active_start_uptime: 0, active_duration: 0, active_durations: None }
    }
    fn diagnostic(&self, allocation: *const Mutex<AssociationSource>) -> String {
        if self.proc_state == STATE_NOTHING {
            format!("SourceState{{{:p} {}/{}}}", allocation, self.key.process, self.key.uid)
        } else {
            const NAMES: [&str; 16] = ["Persist", "Top", "BTop", "Fgs", "BFgs", "ImpFg",
                "ImpBg", "Backup", "Service", "ServRst", "Receivr", "HeavyWt", "Home",
                "LastAct", "Cached", "Frozen"];
            format!("SourceState{{{:p} {}/{} {} #{}}}", allocation, self.key.process,
                self.key.uid, NAMES[self.proc_state as usize], self.proc_state_sequence)
        }
    }
    fn association(&self) -> Option<Arc<Mutex<AssociationStats>>> {
        // A package SourceState is owned by its original AssociationState and
        // escaped leases retain that same state. Only common sources have null
        // mAssociation; losing an inward binding is not the original null case.
        self.association.as_ref().map(|association| association.upgrade()
            .expect("SourceState lost its rooted AssociationState"))
    }
    fn add_active_duration(&mut self, duration: i64) {
        if let Some(durations) = &mut self.active_durations {
            let entry = durations.entry(self.active_proc_state).or_default();
            *entry = entry.wrapping_add(duration);
        } else { self.active_duration = self.active_duration.wrapping_add(duration); }
    }
    fn commit_state_time(&mut self, now: i64) {
        if self.nesting > 0 {
            self.duration = self.duration.wrapping_add(now.wrapping_sub(self.start_uptime));
            self.start_uptime = now;
        }
        if self.active_start_uptime > 0 {
            let duration = now.wrapping_sub(self.active_start_uptime);
            self.active_start_uptime = now;
            self.add_active_duration(duration);
        }
    }
}

fn source_insert(sources: &mut Vec<(AssociationSourceKey, Arc<Mutex<AssociationSource>>)>,
    key: AssociationSourceKey, source: Arc<Mutex<AssociationSource>>) {
    let hash = key.hash();
    let index = sources.iter().position(|(existing, _)| existing.hash() > hash).unwrap_or(sources.len());
    sources.insert(index, (key, source));
}

struct ProcessStatsAssociationLease {
    owner: Arc<ProcessStatsInternalOwner>,
    source: Arc<Mutex<AssociationSource>>,
    _association: Arc<Mutex<AssociationStats>>,
    // Pair the inward binding with the same original final target throughout
    // an escaped connection lease, even after AssociationState.setProcess.
    _target_process: Arc<Mutex<ProcessPssState>>,
}
impl ProcessStatsAssociation for ProcessStatsAssociationLease {
    fn track_proc_state(&self, state: i32, sequence: i64) -> Result<(), CallbackFailure> {
        let _monitor = self.owner.monitor.enter();
        self.owner.track_association_source(&self.source, state, sequence as i32, uptime_millis() as i64)
    }
    fn stop(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.owner.monitor.enter();
        self.owner.stop_association_source(&self.source, -1).map(|_| ())
    }
}

struct UidProcessStats {
    processes: Vec<Arc<Mutex<ProcessPssState>>>,
    current_combined_state: i32,
    start_time: i64,
    total_running_start_time: i64,
    total_running_duration: i64,
    durations: BTreeMap<i32, i64>,
}

impl Default for UidProcessStats {
    fn default() -> Self {
        Self { processes: Vec::new(), current_combined_state: STATE_NOTHING,
            start_time: 0, total_running_start_time: 0, total_running_duration: 0,
            durations: BTreeMap::new() }
    }
}

impl UidProcessStats {
    fn update_combined_state(&mut self, changed_state: i32, now: i64) {
        if self.current_combined_state == changed_state { return; }
        let mut combined = STATE_NOTHING;
        let mut minimum = STATE_NOTHING;
        for process in &self.processes {
            let current = process.lock().unwrap_or_else(|error| error.into_inner())
                .current_combined_state;
            if current != STATE_NOTHING && (minimum == STATE_NOTHING || current % 16 < minimum) {
                combined = current;
                minimum = current % 16;
            }
        }
        if self.current_combined_state == combined { return; }
        if now >= 0 {
            if self.current_combined_state != STATE_NOTHING {
                let duration = now.wrapping_sub(self.start_time);
                if duration > 0 {
                    let entry = self.durations.entry(self.current_combined_state).or_default();
                    *entry = entry.wrapping_add(duration);
                }
                self.total_running_duration = self.total_running_duration.wrapping_add(
                    now.wrapping_sub(self.total_running_start_time));
                self.total_running_start_time = now;
            }
            self.start_time = now;
            if combined == STATE_NOTHING {
                self.total_running_duration = self.total_running_duration.wrapping_add(
                    now.wrapping_sub(self.total_running_start_time));
            } else if self.current_combined_state == STATE_NOTHING {
                self.total_running_duration = 0;
            }
        }
        self.current_combined_state = combined;
    }
}

struct ProcessPssState {
    by_combined_state: BTreeMap<i32, [i64; 10]>,
    total_running: [i64; 10],
    // Read by the non-forced ProcessState.addPss dedup branch, not by full boot polling.
    #[allow(dead_code)]
    last_pss_state: i32,
    #[allow(dead_code)]
    last_pss_time: u64,
    current_combined_state: i32,
    start_time: i64,
    total_running_start_time: i64,
    total_running_duration: i64,
    durations: BTreeMap<i32, i64>,
    active: bool,
    multi_package: bool,
    // Original common ProcessState.mCommonSources. Sources bind inward weakly;
    // the package AssociationState and escaped connection lease retain their target.
    common_sources: Vec<(AssociationSourceKey, Arc<Mutex<AssociationSource>>)>,
    excessive_cpu: i32,
    cached_kill_count: i32,
    cached_kill_pss: [i64; 3],
    dead: bool,
}

impl Default for ProcessPssState {
    fn default() -> Self {
        Self { by_combined_state: BTreeMap::new(), total_running: [0; 10],
            last_pss_state: STATE_NOTHING, last_pss_time: 0,
            current_combined_state: STATE_NOTHING, start_time: 0,
            total_running_start_time: 0, total_running_duration: 0,
            durations: BTreeMap::new(), active: false, multi_package: false,
            common_sources: Vec::new(), excessive_cpu: 0, cached_kill_count: 0,
            cached_kill_pss: [0; 3], dead: false }
    }
}

fn merge_pss(bucket: &mut [i64; 10], pss: i64, uss: i64, rss: i64) {
    let old_count = bucket[0];
    if old_count == 0 {
        *bucket = [1, pss, pss, pss, uss, uss, uss, rss, rss, rss];
        return;
    }
    let new_count = old_count.wrapping_add(1);
    bucket[0] = new_count;
    for (base, value) in [(1, pss), (4, uss), (7, rss)] {
        bucket[base] = bucket[base].min(value);
        bucket[base + 1] = ((bucket[base + 1] as f64 * old_count as f64
            + value as f64) / new_count as f64) as i64;
        bucket[base + 2] = bucket[base + 2].max(value);
    }
}

impl ProcessPssState {
    fn set_combined_state(&mut self, state: i32, now: i64) -> bool {
        if self.current_combined_state == state { return false; }
        if self.current_combined_state != STATE_NOTHING {
            let duration = now.wrapping_sub(self.start_time);
            if duration > 0 {
                let entry = self.durations.entry(self.current_combined_state).or_default();
                *entry = entry.wrapping_add(duration);
            }
            self.total_running_duration = self.total_running_duration.wrapping_add(
                now.wrapping_sub(self.total_running_start_time));
            self.total_running_start_time = now;
        }
        self.start_time = now;
        for (_, source) in self.common_sources.iter().rev() {
            source.lock().unwrap_or_else(|error| error.into_inner()).commit_state_time(now);
        }
        if state == STATE_NOTHING {
            self.total_running_duration = self.total_running_duration.wrapping_add(
                now.wrapping_sub(self.total_running_start_time));
            self.total_running_start_time = 0;
        } else if self.current_combined_state == STATE_NOTHING {
            self.total_running_duration = 0;
            self.total_running_start_time = now;
            self.total_running = [0; 10];
        }
        self.current_combined_state = state;
        true
    }

    fn fixed_from(common: &Self, now: i64) -> Self {
        Self { current_combined_state: common.current_combined_state,
            start_time: now,
            total_running_start_time: if common.current_combined_state == STATE_NOTHING { 0 } else { now },
            ..Self::default() }
    }

    fn clone_fixed(&self, now: i64) -> Self {
        let mut fixed = Self::fixed_from(self, now);
        fixed.durations = self.durations.clone();
        fixed.by_combined_state = self.by_combined_state.clone();
        fixed.total_running = self.total_running;
        fixed.total_running_duration = self.total_running_duration.wrapping_add(
            if self.total_running_start_time != 0 {
                now.wrapping_sub(self.total_running_start_time)
            } else { 0 });
        fixed.active = self.active;
        fixed.excessive_cpu = self.excessive_cpu;
        fixed.cached_kill_count = self.cached_kill_count;
        fixed.cached_kill_pss = self.cached_kill_pss;
        fixed
    }

    fn add_sample(&mut self, combined_state: i32, now: u64,
        pss: i64, uss: i64, rss: i64) {
        self.last_pss_state = combined_state;
        self.last_pss_time = now;
        self.merge_sample(combined_state, pss, uss, rss);
    }

    fn merge_sample(&mut self, combined_state: i32, pss: i64, uss: i64, rss: i64) {
        if combined_state != STATE_NOTHING {
            merge_pss(self.by_combined_state.entry(combined_state).or_insert([0; 10]),
                pss, uss, rss);
            merge_pss(&mut self.total_running, pss, uss, rss);
        }
    }
}

impl State {
    /// ProcessStats.getProcessStateLocked: the sole common object is also the
    /// package tracker until the original multi-package split replaces that alias.
    fn get_process_tracker(&mut self, key: &ProcessKey, now: i64) -> Arc<Mutex<ProcessPssState>> {
        if let Some(tracker) = self.processes.get(key).and_then(|process| process.pss.as_ref()) {
            return Arc::clone(tracker);
        }
        let common_key = (key.name.clone(), key.uid);
        if !self.common_processes.contains_key(&common_key) {
            let tracker = Arc::new(Mutex::new(ProcessPssState::default()));
            self.uid_states.entry(key.uid).or_default().processes.push(Arc::clone(&tracker));
            self.common_processes.insert(common_key.clone(),
                CommonProcess { package: key.clone(), tracker });
        }
        let common = &self.common_processes[&common_key];
        let base_key = common.package.clone();
        let root = Arc::clone(&common.tracker);
        let mut common = root.lock().unwrap_or_else(|error| error.into_inner());
        let tracker = if !common.multi_package && *key == base_key {
            Arc::clone(&root)
        } else {
            if !common.multi_package {
                common.multi_package = true;
                let fixed = Arc::new(Mutex::new(common.clone_fixed(now)));
                self.processes.entry(base_key.clone()).or_default().pss = Some(Arc::clone(&fixed));
                // ProcessStats.java1448: the existing base-package AssociationState now
                // points at the fixed package tracker, not the common aggregate. Existing
                // SourceState.mTargetProcess roots remain the original common object.
                for (association_key, association) in &self.associations {
                    if association_key.process == base_key {
                        let mut fields = association.lock().unwrap_or_else(|error| error.into_inner());
                        if Arc::ptr_eq(&fields.target, &root) { fields.target = Arc::clone(&fixed); }
                    }
                }
            }
            Arc::new(Mutex::new(ProcessPssState::fixed_from(&common, now)))
        };
        self.processes.entry(key.clone()).or_default().pss = Some(Arc::clone(&tracker));
        tracker
    }

    fn set_process_combined_state(&mut self, tracker: &Arc<Mutex<ProcessPssState>>,
        uid: u32, combined: i32, now: i64) {
        let changed = tracker.lock().unwrap_or_else(|error| error.into_inner())
            .set_combined_state(combined, now);
        if changed {
            if let Some(uid_state) = self.uid_states.get_mut(&uid) {
                uid_state.update_combined_state(combined, now);
            }
        }
    }
}

const SERVICE_RUN: usize = 0;
const SERVICE_STARTED: usize = 1;
const SERVICE_BOUND: usize = 2;
const SERVICE_EXEC: usize = 3;
const SERVICE_FOREGROUND: usize = 4;
const SERVICE_OPS: usize = 5;

struct ServiceStats {
    process: ProcessKey,
    owner: Option<u64>,
    started: bool,
    restarting: bool,
    state: [i32; SERVICE_OPS],
    start: [u64; SERVICE_OPS],
    count: [u32; SERVICE_OPS],
    durations: [[u64; 8]; SERVICE_OPS],
    duration_present: [[bool; 8]; SERVICE_OPS],
}

impl ServiceStats {
    fn new(process: ProcessKey) -> Self {
        Self { process, owner: None, started: false, restarting: false,
            state: [STATE_NOTHING; SERVICE_OPS], start: [0; SERVICE_OPS],
            count: [0; SERVICE_OPS], durations: [[0; 8]; SERVICE_OPS],
            duration_present: [[false; 8]; SERVICE_OPS] }
    }

    fn set_operation(&mut self, operation: usize, enabled: bool, factor: i32, now: u64) -> i32 {
        let next = if enabled { factor } else { STATE_NOTHING };
        let previous = self.state[operation];
        if previous == next { return 0; }
        if previous != STATE_NOTHING {
            let slot = &mut self.durations[operation][previous as usize];
            *slot = slot.wrapping_add(now.wrapping_sub(self.start[operation]));
            self.duration_present[operation][previous as usize] = true;
        } else if enabled {
            self.count[operation] = self.count[operation].wrapping_add(1);
        }
        self.state[operation] = next;
        self.start[operation] = now;
        if operation != SERVICE_RUN { self.update_running(factor, now); }
        if operation == SERVICE_STARTED {
            i32::from(previous == STATE_NOTHING && enabled)
                - i32::from(previous != STATE_NOTHING && !enabled)
        } else { 0 }
    }

    fn update_running(&mut self, factor: i32, now: u64) {
        let running = self.state[SERVICE_STARTED..].iter().any(|state| *state != STATE_NOTHING);
        let _ = self.set_operation(SERVICE_RUN, running, factor, now);
    }

    fn set_started(&mut self, enabled: bool, factor: i32, now: u64) -> i32 {
        self.started = enabled;
        self.set_operation(SERVICE_STARTED, self.started || self.restarting, factor, now)
    }

    fn set_restarting(&mut self, enabled: bool, factor: i32, now: u64) -> i32 {
        self.restarting = enabled;
        self.set_operation(SERVICE_STARTED, self.started || self.restarting, factor, now)
    }

    fn set_mem_factor(&mut self, factor: i32, now: u64) {
        if self.restarting {
            let _ = self.set_restarting(true, factor, now);
        } else if self.owner.is_some() {
            for operation in SERVICE_STARTED..SERVICE_OPS {
                if self.state[operation] != STATE_NOTHING {
                    let _ = self.set_operation(operation, true, factor, now);
                }
            }
        }
    }

    fn apply_owner(&mut self, owner: u64, now: u64) -> (i32, i32) {
        if self.owner == Some(owner) { return (0, 0); }
        if self.owner.replace(owner).is_none() { return (1, 0); }
        (0, self.clear_operations(0, now))
    }

    fn clear_operations(&mut self, factor: i32, now: u64) -> i32 {
        let started_delta = self.set_started(false, factor, now);
        for operation in SERVICE_BOUND..SERVICE_OPS {
            let _ = self.set_operation(operation, false, factor, now);
        }
        started_delta
    }

    fn clear_owner(&mut self, owner: u64, now: u64) -> (i32, i32) {
        if self.owner != Some(owner) { return (0, 0); }
        let started_delta = self.clear_operations(0, now);
        self.owner = None;
        (-1, started_delta)
    }
}
impl ProcessStatsInternalOwner {
    pub(crate) fn start_association(self: &Arc<Self>, request: &ProcessStatsAssociationRequest)
        -> Result<Option<Arc<dyn ProcessStatsAssociation>>, CallbackFailure> {
        let _monitor = self.monitor.enter();
        let key = AssociationKey { process: ProcessKey { package: request.package.clone(),
            uid: request.uid, version: request.version, name: request.process_name.clone() },
            component_class: request.component_class.clone() };
        let association = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let target = state.processes.get(&key.process).and_then(|process| process.pss.clone());
            match target {
                Some(target) => {
                    let association = Arc::clone(state.associations.entry(key.clone())
                        .or_insert_with(|| Arc::new(Mutex::new(AssociationStats {
                            key: key.clone(), target: Arc::clone(&target), sources: Vec::new(),
                            total_nesting: 0, total_start_uptime: 0, total_count: 0,
                            total_duration: 0, total_active_nesting: 0,
                            total_active_start_uptime: 0, total_active_count: 0,
                            total_active_duration: 0 }))));
                    // PackageState.getAssociationStateLocked calls setProcess on
                    // an existing hit too; only future newly constructed sources
                    // capture this replacement target.
                    association.lock().unwrap_or_else(|error| error.into_inner()).target = target;
                    Some(association)
                }
                None => None,
            }
        };
        let Some(association) = association else {
            native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                "ActivityManager", &format!("Inactive holder in referenced {} {}/{}: proc={}",
                    request.kind, request.package, request.component_class, request.process.diagnostic()))
                .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            return Ok(None);
        };
        let source_key = AssociationSourceKey { uid: request.source_uid,
            process: request.source_process_name.clone(), package: request.source_package.clone() };
        let source = {
            let mut fields = association.lock().unwrap_or_else(|error| error.into_inner());
            match fields.sources.iter().find(|(key, _)| key == &source_key) {
                Some((_, source)) => Arc::clone(source),
                None => {
                    let source = Arc::new(Mutex::new(AssociationSource::new(source_key.clone(),
                        Some(Arc::downgrade(&association)), Arc::downgrade(&fields.target))));
                    source_insert(&mut fields.sources, source_key, Arc::clone(&source));
                    source
                }
            }
        };
        let now = self.start_association_source(&source, -1);
        if now > 0 {
            let mut fields = association.lock().unwrap_or_else(|error| error.into_inner());
            fields.total_nesting = fields.total_nesting.wrapping_add(1);
            if fields.total_nesting == 1 {
                fields.total_count = fields.total_count.wrapping_add(1);
                fields.total_start_uptime = now;
            }
        }
        let target_process = source.lock().unwrap_or_else(|error| error.into_inner())
            .target_process.upgrade().expect("SourceState lost its original target process");
        Ok(Some(Arc::new(ProcessStatsAssociationLease { owner: Arc::clone(self), source,
            _association: association, _target_process: target_process })))
    }

    fn common_association_source(&self, source: &Arc<Mutex<AssociationSource>>, create: bool)
        -> Option<Arc<Mutex<AssociationSource>>> {
        let (existing, has_association, target_process, key) = {
            let fields = source.lock().unwrap_or_else(|error| error.into_inner());
            (fields.common_source.clone(), fields.association.is_some(),
                fields.target_process.clone(), fields.key.clone())
        };
        if existing.is_some() || !create || !has_association { return existing; }
        let common = target_process.upgrade().expect("association lost its rooted target ProcessState");
        let common_source = {
            let mut target = common.lock().unwrap_or_else(|error| error.into_inner());
            match target.common_sources.iter().find(|(candidate, _)| candidate == &key) {
                Some((_, source)) => Arc::clone(source),
                None => {
                    let source = Arc::new(Mutex::new(AssociationSource::new(key.clone(), None,
                        Arc::downgrade(&common))));
                    source_insert(&mut target.common_sources, key, Arc::clone(&source));
                    source
                }
            }
        };
        source.lock().unwrap_or_else(|error| error.into_inner()).common_source = Some(Arc::clone(&common_source));
        Some(common_source)
    }

    fn start_association_source(&self, source: &Arc<Mutex<AssociationSource>>, mut now: i64) -> i64 {
        {
            let mut fields = source.lock().unwrap_or_else(|error| error.into_inner());
            fields.nesting = fields.nesting.wrapping_add(1);
            if fields.nesting == 1 {
                if now < 0 { now = uptime_millis() as i64; }
                fields.count = fields.count.wrapping_add(1);
                fields.start_uptime = now;
            }
        }
        if let Some(common) = self.common_association_source(source, true) {
            self.start_association_source(&common, now);
        }
        now
    }

    fn track_association_source(&self, source: &Arc<Mutex<AssociationSource>>,
        process_state: i32, sequence: i32, now: i64) -> Result<(), CallbackFailure> {
        let state = PROCESS_STATE_TO_STATE[process_state as usize];
        let add_tracking = {
            let mut fields = source.lock().unwrap_or_else(|error| error.into_inner());
            if sequence != fields.proc_state_sequence {
                fields.proc_state_sequence = sequence;
                fields.proc_state = state;
            } else if state < fields.proc_state { fields.proc_state = state; }
            if state < STATE_HOME && !fields.in_tracking_list {
                fields.in_tracking_list = true;
                fields.tracking_uptime = now;
                fields.association.is_some()
            } else { false }
        };
        if add_tracking {
            self.state.lock().unwrap_or_else(|error| error.into_inner()).tracking_associations.push(Arc::clone(source));
        }
        if let Some(common) = self.common_association_source(source, true) {
            self.track_association_source(&common, process_state, sequence, now)?;
        }
        Ok(())
    }

    fn start_active_association(&self, source: &Arc<Mutex<AssociationSource>>, now: i64)
        -> Result<(), CallbackFailure> {
        let (association, tracking, diagnostic) = {
            let fields = source.lock().unwrap_or_else(|error| error.into_inner());
            (fields.association(), fields.in_tracking_list,
                fields.diagnostic(Arc::as_ptr(source)))
        };
        let mut start_common = false;
        if tracking {
            let mut fields = source.lock().unwrap_or_else(|error| error.into_inner());
            if fields.active_start_uptime == 0 {
                fields.active_start_uptime = now;
                fields.active_nesting = fields.active_nesting.wrapping_add(1);
                fields.active_count = fields.active_count.wrapping_add(1);
                start_common = true;
                if let Some(association) = &association {
                    let mut fields = association.lock().unwrap_or_else(|error| error.into_inner());
                    fields.total_active_nesting = fields.total_active_nesting.wrapping_add(1);
                    if fields.total_active_nesting == 1 {
                        fields.total_active_count = fields.total_active_count.wrapping_add(1);
                        fields.total_active_start_uptime = now;
                    }
                }
            } else if association.is_none() {
                fields.active_nesting = fields.active_nesting.wrapping_add(1);
            }
            if fields.active_proc_state != fields.proc_state {
                if fields.active_proc_state != STATE_NOTHING {
                    let duration = fields.active_duration.wrapping_add(now.wrapping_sub(fields.active_start_uptime));
                    fields.active_start_uptime = now;
                    if association.is_some() { start_common = true; }
                    if duration != 0 {
                        let state = fields.active_proc_state;
                        let entry = fields.active_durations.get_or_insert_with(BTreeMap::new).entry(state).or_default();
                        *entry = entry.wrapping_add(duration);
                        fields.active_duration = 0;
                    }
                }
                fields.active_proc_state = fields.proc_state;
            }
        } else if association.is_some() { stats_wtf(&format!("startActive while not tracking: {diagnostic}"))?; }
        if start_common {
            if let Some(common) = self.common_association_source(source, true) {
                self.start_active_association(&common, now)?;
            }
        }
        Ok(())
    }

    fn stop_active_association(&self, source: &Arc<Mutex<AssociationSource>>, now: i64)
        -> Result<(), CallbackFailure> {
        let (association, active, tracking, diagnostic) = {
            let fields = source.lock().unwrap_or_else(|error| error.into_inner());
            (fields.association(), fields.active_start_uptime != 0,
                fields.in_tracking_list, fields.diagnostic(Arc::as_ptr(source)))
        };
        if active && !tracking && association.is_some() {
            stats_wtf(&format!("stopActive while not tracking: {diagnostic}"))?;
        }
        let stop_common = if active {
            let mut fields = source.lock().unwrap_or_else(|error| error.into_inner());
            fields.active_nesting = fields.active_nesting.wrapping_sub(1);
            let duration = now.wrapping_sub(fields.active_start_uptime);
            fields.active_start_uptime = if association.is_some() || fields.active_nesting == 0 { 0 } else { now };
            let stop_common = fields.active_start_uptime == 0;
            fields.add_active_duration(duration);
            if let Some(association) = &association {
                let mut fields = association.lock().unwrap_or_else(|error| error.into_inner());
                fields.total_active_nesting = fields.total_active_nesting.wrapping_sub(1);
                if fields.total_active_nesting == 0 {
                    fields.total_active_duration = fields.total_active_duration.wrapping_add(
                        now.wrapping_sub(fields.total_active_start_uptime));
                    fields.total_active_start_uptime = 0;
                }
            }
            stop_common
        } else { false };
        if stop_common {
            if let Some(common) = self.common_association_source(source, false) {
                self.stop_active_association(&common, now)?;
            }
        }
        Ok(())
    }

    fn stop_tracking_association_proc_state(&self, source: &Arc<Mutex<AssociationSource>>) {
        {
            let mut fields = source.lock().unwrap_or_else(|error| error.into_inner());
            fields.in_tracking_list = false;
            fields.proc_state = STATE_NOTHING;
        }
        if let Some(common) = self.common_association_source(source, false) {
            self.stop_tracking_association_proc_state(&common);
        }
    }

    fn stop_association_source(&self, source: &Arc<Mutex<AssociationSource>>, mut now: i64)
        -> Result<i64, CallbackFailure> {
        let (stopped, association) = {
            let mut fields = source.lock().unwrap_or_else(|error| error.into_inner());
            fields.nesting = fields.nesting.wrapping_sub(1);
            if fields.nesting == 0 {
                if now < 0 { now = uptime_millis() as i64; }
                fields.duration = fields.duration.wrapping_add(now.wrapping_sub(fields.start_uptime));
            }
            (fields.nesting == 0, fields.association())
        };
        if stopped {
            if let Some(association) = &association {
                let mut fields = association.lock().unwrap_or_else(|error| error.into_inner());
                fields.total_nesting = fields.total_nesting.wrapping_sub(1);
                if fields.total_nesting == 0 {
                    fields.total_duration = fields.total_duration.wrapping_add(now.wrapping_sub(fields.total_start_uptime));
                }
            }
            self.stop_active_association(source, now)?;
            let (tracking, diagnostic) = {
                let mut fields = source.lock().unwrap_or_else(|error| error.into_inner());
                let tracking = fields.in_tracking_list;
                if tracking { fields.in_tracking_list = false; fields.proc_state = STATE_NOTHING; }
                (tracking, fields.diagnostic(Arc::as_ptr(source)))
            };
            if tracking && association.is_some() {
                let found = {
                    let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                    match state.tracking_associations.iter().rposition(|candidate| Arc::ptr_eq(candidate, source)) {
                        Some(index) => { state.tracking_associations.remove(index); true },
                        None => false,
                    }
                };
                if !found { stats_wtf(&format!("Stop tracking didn't find in tracking list: {diagnostic}"))?; }
            }
        }
        if let Some(common) = self.common_association_source(source, false) {
            self.stop_association_source(&common, now)?;
        }
        Ok(now)
    }

    pub(crate) fn update_tracking_associations(&self, sequence: i64, now: u64) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let count = self.state.lock().unwrap_or_else(|error| error.into_inner()).tracking_associations.len();
        for index in (0..count).rev() {
            let source = Arc::clone(&self.state.lock().unwrap_or_else(|error| error.into_inner()).tracking_associations[index]);
            let (stale, association, source_state, diagnostic) = {
                let fields = source.lock().unwrap_or_else(|error| error.into_inner());
                (fields.proc_state_sequence != sequence as i32 || fields.proc_state >= STATE_HOME,
                    fields.association(), fields.proc_state,
                    fields.diagnostic(Arc::as_ptr(&source)))
            };
            if stale {
                self.stop_active_association(&source, now as i64)?;
                self.stop_tracking_association_proc_state(&source);
                self.state.lock().unwrap_or_else(|error| error.into_inner()).tracking_associations.remove(index);
                continue;
            }
            let Some(association) = association else {
                stats_wtf(&format!("{diagnostic} shouldn't be in the tracking list."))?;
                continue;
            };
            let (target, key) = {
                let fields = association.lock().unwrap_or_else(|error| error.into_inner());
                (Arc::clone(&fields.target), fields.key.clone())
            };
            let target_state = target.lock().unwrap_or_else(|error| error.into_inner()).current_combined_state % 16;
            if source_state == target_state { self.start_active_association(&source, now as i64)?; }
            else {
                self.stop_active_association(&source, now as i64)?;
                if source_state < target_state {
                    let now_uptime = uptime_millis() as i64;
                    let skipped = {
                        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                        if state.next_inverse_proc_state_warning_uptime > now_uptime {
                            state.skipped_inverse_proc_state_warning_count = state.skipped_inverse_proc_state_warning_count.wrapping_add(1);
                            None
                        } else { Some(state.skipped_inverse_proc_state_warning_count) }
                    };
                    if let Some(skipped) = skipped {
                        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                            "ProcessStats", &format!("Tracking association {diagnostic} whose proc state {source_state} is better than process ProcessState{{{:p} {}/{} pkg={}}} proc state {target_state} ({skipped} skipped)",
                                Arc::as_ptr(&target), key.process.name, key.process.uid, key.process.package));
                        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                        state.skipped_inverse_proc_state_warning_count = 0;
                        state.next_inverse_proc_state_warning_uptime = now_uptime.wrapping_add(10_000);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn new(pss_requester: Arc<dyn Fn(bool, bool) -> Result<(), CallbackFailure> + Send + Sync>)
        -> Result<Arc<Self>, CallbackFailure> {
        let monitor = Monitor::new();
        let base_dir_units: Vec<u16> = "/data/system/procstats".to_utf16_vec();
        let base_dir = FilePath::new(Some(&base_dir_units))
            .map_err(|error| file_failure(error.into()))?;
        // ProcessStatsService ignores the original mkdirs boolean, not a thrown failure.
        let _ = base_dir.mkdirs().map_err(file_failure)?;
        let (state, file) = {
            let _monitor = monitor.enter();
            let clock = native_system::current_time_millis();
            let start_clock_string = native_framework::native_date_format_process_stats_bridge::format_start_clock(clock)?;
            let start_realtime = elapsed_realtime_millis();
            let now = uptime_millis();
            let runtime = get("persist.sys.dalvik.vm.lib.2").unwrap_or_default();
            let page_types = parse_page_types(fs::read_to_string("/proc/pagetypeinfo").unwrap_or_default());
            // ProcessStats(true) observes the actual Debug collector after reset's
            // fragmentation read and before the service constructs its current AtomicFile.
            let mut memory = native_framework::native_debug_memory_client::MemoryInfo::default();
            native_framework::native_debug_memory_client::get_memory_info(
                std::process::id() as i32, &mut memory);
            // updateFileLocked builds the original File from the exact String16 timestamp.
            let mut file_name: Vec<u16> = "state-v2-".to_utf16_vec();
            file_name.extend_from_slice(&start_clock_string);
            file_name.extend(".bin".encode_utf16());
            let current_file = base_dir.child(Some(&file_name))
                .map_err(|error| file_failure(error.into()))?;
            let mut state = State {
                start_clock: clock, start_clock_string, base_dir, current_file, page_types,
                sysprops_changed: false, runtime,
                mem_factor: STATE_NOTHING, last_mem_only_state: -1,
                mem_factor_lowered: false,
                num_aggregated: 1,
                end_realtime: start_realtime, end_uptime: now, table_sequence: 1,
                has_swapped_out_pss: memory.has_swapped_out_pss,
                start_realtime, start_uptime: now, start_time: now,
                flags: 0, commit_pending: false, shutting_down: false, last_write: 0,
                mem_factor_durations: [0; 8],
                sys_mem_usage: [[0; SYS_MEM_USAGE_COUNT]; 8],
                services: BTreeMap::new(), processes: BTreeMap::new(),
                common_processes: BTreeMap::new(), uid_states: BTreeMap::new(),
                associations: BTreeMap::new(), tracking_associations: Vec::new(),
                next_inverse_proc_state_warning_uptime: 0,
                skipped_inverse_proc_state_warning_count: 0,
                pss_type_counts: [(0, 0); 5],
            };
            let file = native_framework::native_atomic_file::AtomicFile::new(state.current_file.clone())
                .map_err(native_framework::native_atomic_file::into_callback_failure)?;
            state.last_write = uptime_millis();
            (state, file)
        };
        let owner = Arc::new(Self { monitor, state: Mutex::new(state),
            persistence: persistence::Persistence::new(file, pss_requester) });
        native_framework::native_system_properties_callbacks::add_change_runnable(
            Arc::new(ProcessStatsPropertyCallback(Arc::clone(&owner))))?;
        Ok(owner)
    }
    pub(crate) fn publish(self: &Arc<Self>) -> Result<(), DuplicateService> {
        let key = "com.android.internal.app.procstats.ProcessStatsInternal";
        if native_local_services::add_typed_service(key, self.clone()) != 0 {
            return Err(DuplicateService);
        }
        Ok(())
    }
    /// SystemServer attaches the original service to AMS before any tracker is acquired.
    pub fn direct_lease(self: &Arc<Self>) -> ProcessStatsDirectLease {
        #[cfg(native_services_image)]
        { ProcessStatsDirectLease::from_owner(self.clone()) }
        #[cfg(not(native_services_image))]
        {
            let context = Box::into_raw(Box::new(Arc::clone(self))).cast();
            unsafe { ProcessStatsDirectLease::from_raw_parts(context, release,
                direct_set_mem_factor_and_get, direct_service_transition, direct_add_sys_mem_usage,
                direct_record_process_pss, direct_process_transition, direct_with_process_stats_lock,
                direct_start_association, direct_update_tracking_associations,
                direct_is_mem_factor_lowered, direct_should_write_now, direct_activate_package,
                direct_service_execution_finished, direct_write_state_async) }
        }
    }

    /// Keeps the original ProcessStats monitor held across the synchronous caller.
    pub(crate) fn with_lock<T>(&self, operation: impl FnOnce() -> T) -> T {
        let _monitor = self.monitor.enter();
        operation()
    }

    pub(crate) fn activate_package(&self, package: &str, uid: u32, version: i64, process: &str)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let target = state.get_process_tracker(&ProcessKey { package: package.to_owned(), uid, version,
            name: process.to_owned() }, uptime_millis() as i64);
        target.lock().unwrap_or_else(|error| error.into_inner()).active = true;
        Ok(())
    }

    /// Original ProcessStatsService.setMemFactorLocked/getMemFactorLocked in one mLock interval.
    pub(crate) fn set_mem_factor_and_get(&self, mut mem_factor: i32, screen_on: &dyn Fn() -> bool)
        -> (bool, i32) {
        let _monitor = self.monitor.enter();
        // AppProfiler's original ATM.isSleeping expression belongs to this same mLock
        // interval, before setMemFactorLocked reacquires uptime. No field borrow spans ATM.
        let screen_on = screen_on();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // AppProfiler passes its OOM time only to watermark/trim accounting. Original
        // ProcessStatsService reacquires uptime while holding this independent mLock.
        let now = uptime_millis();
        state.mem_factor_lowered = mem_factor < state.last_mem_only_state;
        state.last_mem_only_state = mem_factor;
        if screen_on { mem_factor += 4; }
        let changed = state.mem_factor != mem_factor;
        if changed {
            if state.mem_factor != STATE_NOTHING {
                let index = state.mem_factor as usize;
                let elapsed = now.wrapping_sub(state.start_time);
                state.mem_factor_durations[index] = state.mem_factor_durations[index]
                    .wrapping_add(elapsed);
            }
            state.mem_factor = mem_factor;
            state.start_time = now;
            // ProcessStats.mPackages is populated by the real ServiceRecord/getTracker path;
            // reverse ArrayMap order has no callbacks and all rows receive the same factor/time.
            for service in state.services.values_mut().rev() {
                service.set_mem_factor(mem_factor, now);
            }
        }
        (changed, if state.mem_factor != STATE_NOTHING { state.mem_factor } else { 0 })
    }
    pub fn mem_factor_lowered(&self) -> bool {
        let _monitor = self.monitor.enter();
        self.state.lock().unwrap_or_else(|e| e.into_inner()).mem_factor_lowered
    }

    pub(crate) fn service_transition(&self, raw: &ProcessStatsServiceKey<'_>,
        transition: ProcessStatsServiceTransition, enabled: bool) {
        if raw.persistent { return; }
        // AMS passes borrowed valid UTF-8 from the exact Package ServiceInfo projection.
        let package = raw.package.to_owned();
        let key = ServiceKey { package: package.clone(), uid: raw.uid,
            version: raw.version, class_name: raw.class_name.to_owned() };
        let process = ProcessKey { package, uid: raw.uid, version: raw.version,
            name: raw.process.to_owned() };
        let _monitor = self.monitor.enter();
        if transition == ProcessStatsServiceTransition::ClearOwner && !enabled {
            let diagnostic = {
                let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                state.services.get(&key).filter(|service|
                    service.owner == Some(raw.service_id)).map(|service| [
                    service.started,
                    service.state[SERVICE_BOUND] != STATE_NOTHING,
                    service.state[SERVICE_EXEC] != STATE_NOTHING,
                    service.state[SERVICE_FOREGROUND] != STATE_NOTHING,
                ])
            };
            if let Some(active) = diagnostic {
                for (active, label) in active.into_iter().zip([
                    "started", "bound", "exec", "foreground",
                ]) {
                    if active {
                        let message = format!("Service owner {} cleared while {label}: pkg={} service={} proc={}",
                            raw.service_id, key.package, key.class_name, process.name);
                        native_framework::native_log_wtf::wtf_stack(native_framework::native_log_wtf::SYSTEM, "ProcessStats", &message);
                    }
                }
            }
        }
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let now = uptime_millis();
        let factor = if state.mem_factor != STATE_NOTHING { state.mem_factor } else { 0 };
        let service = state.services.entry(key).or_insert_with(|| ServiceStats::new(process));
        let (active_delta, started_delta) = match transition {
            ProcessStatsServiceTransition::Started => {
                let (active, old_started) = service.apply_owner(raw.service_id, now);
                (active, old_started + service.set_started(enabled, factor, now))
            }
            ProcessStatsServiceTransition::Bound => {
                let (active, started) = service.apply_owner(raw.service_id, now);
                let _ = service.set_operation(SERVICE_BOUND, enabled, factor, now);
                (active, started)
            }
            ProcessStatsServiceTransition::Executing => {
                let (active, started) = service.apply_owner(raw.service_id, now);
                let _ = service.set_operation(SERVICE_EXEC, enabled, factor, now);
                (active, started)
            }
            ProcessStatsServiceTransition::Foreground => {
                let (active, started) = service.apply_owner(raw.service_id, now);
                let _ = service.set_operation(SERVICE_FOREGROUND, enabled, factor, now);
                (active, started)
            }
            ProcessStatsServiceTransition::Restarting =>
                (0, service.set_restarting(enabled, factor, now)),
            ProcessStatsServiceTransition::ClearOwner =>
                service.clear_owner(raw.service_id, now),
        };
        let process = service.process.clone();
        let _tracker = state.get_process_tracker(&process, now as i64);
        let counters = state.processes.entry(process).or_default();
        counters.active = counters.active.wrapping_add(active_delta);
        counters.started = counters.started.wrapping_add(started_delta);
    }
    pub(crate) fn service_execution_finished(&self, raw: &ProcessStatsServiceKey<'_>,
        lifecycle: ProcessStatsServiceLifecycle, finishing: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if raw.persistent { return Ok(()); }
        let key = ServiceKey { package: raw.package.to_owned(), uid: raw.uid,
            version: raw.version, class_name: raw.class_name.to_owned() };
        let _monitor = self.monitor.enter();
        if matches!(lifecycle, ProcessStatsServiceLifecycle::RestartingStarted) {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let factor = if state.mem_factor != STATE_NOTHING { state.mem_factor } else { 0 };
            let now = uptime_millis();
            let process = ProcessKey { package: key.package.clone(), uid: raw.uid,
                version: raw.version, name: raw.process.to_owned() };
            let service = state.services.entry(key).or_insert_with(|| ServiceStats::new(process));
            let process = service.process.clone();
            let delta = service.set_restarting(true, factor, now);
            let counters = state.processes.entry(process.clone()).or_default();
            counters.started = counters.started.wrapping_add(delta);
            let _tracker = state.get_process_tracker(&process, now as i64);
            return Ok(());
        }
        if matches!(lifecycle, ProcessStatsServiceLifecycle::ForceClearTracker) {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let service = state.services.get_mut(&key)
                .expect("forceClearTracker lost its original ServiceState root");
            if service.owner != Some(raw.service_id) { return Ok(()); }
            let process = service.process.clone();
            let counters = state.processes.entry(process.clone()).or_default();
            counters.active = counters.active.wrapping_sub(1);
            let service = state.services.get_mut(&key).expect("same ServiceState root");
            if service.started || service.state[SERVICE_BOUND..]
                .iter().any(|operation| *operation != STATE_NOTHING) {
                let now = uptime_millis();
                let mut started_delta = 0;
                if service.started { started_delta = service.set_started(false, 0, now); }
                for operation in SERVICE_BOUND..SERVICE_OPS {
                    if service.state[operation] != STATE_NOTHING {
                        service.set_operation(operation, false, 0, now);
                    }
                }
                let counters = state.processes.entry(process).or_default();
                counters.started = counters.started.wrapping_add(started_delta);
            }
            state.services.get_mut(&key).expect("same ServiceState root").owner = None;
            return Ok(());
        }
        if matches!(lifecycle, ProcessStatsServiceLifecycle::ExecutionStarted) {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let process = ProcessKey { package: key.package.clone(), uid: raw.uid,
                version: raw.version, name: raw.process.to_owned() };
            let service = state.services.entry(key.clone()).or_insert_with(|| ServiceStats::new(process));
            let (active, started) = service.apply_owner(raw.service_id, uptime_millis());
            let process = service.process.clone();
            let counters = state.processes.entry(process.clone()).or_default();
            counters.active = counters.active.wrapping_add(active);
            counters.started = counters.started.wrapping_add(started);
            let factor = if state.mem_factor != STATE_NOTHING { state.mem_factor } else { 0 };
            let now = uptime_millis();
            state.services.get_mut(&key).expect("same ServiceState")
                .set_operation(SERVICE_EXEC, true, factor, now);
            let _tracker = state.get_process_tracker(&process, now as i64);
            return Ok(());
        }
        let (process, clear_now) = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            // Match getMemFactorLocked then the one uptime read in the caller's
            // original synchronized block. Every operation uses this same time.
            let factor = if state.mem_factor != STATE_NOTHING { state.mem_factor } else { 0 };
            let now = uptime_millis();
            let service = state.services.get_mut(&key)
                .expect("ServiceRecord tracker lost its original ProcessStatsService root");
            if matches!(lifecycle, ProcessStatsServiceLifecycle::StartedStopped) {
                let process = service.process.clone();
                let delta = service.set_started(false, factor, now);
                let counters = state.processes.entry(process).or_default();
                counters.started = counters.started.wrapping_add(delta);
                return Ok(());
            }
            if matches!(lifecycle, ProcessStatsServiceLifecycle::BindingStopped) {
                service.set_operation(SERVICE_BOUND, false, factor, now);
                return Ok(());
            }
            if matches!(lifecycle, ProcessStatsServiceLifecycle::BringDown) {
                let started_delta = service.set_started(false, factor, now);
                service.set_operation(SERVICE_BOUND, false, factor, now);
                let process = service.process.clone();
                let counters = state.processes.entry(process).or_default();
                counters.started = counters.started.wrapping_add(started_delta);
            } else {
                service.set_operation(SERVICE_EXEC, false, factor, now);
                service.set_operation(SERVICE_FOREGROUND, false, factor, now);
            }
            let service = state.services.get_mut(&key).expect("same ServiceState root");
            if matches!(lifecycle, ProcessStatsServiceLifecycle::ProcessGone) {
                service.set_operation(SERVICE_BOUND, false, factor, now);
                let process = service.process.clone();
                let started_delta = service.set_started(false, factor, now);
                let counters = state.processes.entry(process).or_default();
                counters.started = counters.started.wrapping_add(started_delta);
                return Ok(());
            }
            if !finishing || service.owner != Some(raw.service_id) { return Ok(()); }
            let process = service.process.clone();
            let has_active = service.started || service.state[SERVICE_BOUND..]
                .iter().any(|operation| *operation != STATE_NOTHING);
            let clear_now = has_active.then(uptime_millis);
            // clearCurrentOwner decrements its same process before diagnostics,
            // and obtains a second time only if it has operations to clear.
            let counters = state.processes.entry(process.clone()).or_default();
            counters.active = counters.active.wrapping_sub(1);
            (process, clear_now)
        };
        if let Some(now) = clear_now {
            for (operation, label) in [(SERVICE_STARTED, "started"), (SERVICE_BOUND, "bound"),
                (SERVICE_EXEC, "exec"), (SERVICE_FOREGROUND, "foreground")] {
                let active = {
                    let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                    let service = state.services.get(&key).expect("same ServiceState root");
                    if operation == SERVICE_STARTED { service.started }
                    else { service.state[operation] != STATE_NOTHING }
                };
                if active {
                    native_framework::native_log_wtf::wtf_stack(
                        native_framework::native_log_wtf::SYSTEM, "ProcessStats",
                        &format!("Service owner {} cleared while {label}: pkg={} service={} proc={}",
                            raw.service_id, key.package, key.class_name, process.name));
                    let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                    let service = state.services.get_mut(&key).expect("same ServiceState root");
                    let started_delta = if operation == SERVICE_STARTED {
                        service.set_started(false, 0, now)
                    } else { service.set_operation(operation, false, 0, now) };
                    let counters = state.processes.entry(process.clone()).or_default();
                    counters.started = counters.started.wrapping_add(started_delta);
                }
            }
        }
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.services.get_mut(&key).expect("same ServiceState root").owner = None;
        Ok(())
    }

    /// Original ProcessStats.addSysMemUsage() min/average/max aggregation.
    #[allow(dead_code)]
    pub fn add_sys_mem_usage(&self, cached: i64, free: i64, zram: i64,
            kernel: i64, native: i64) {
        let _monitor = self.monitor.enter();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let factor = state.mem_factor;
        if factor < 0 || factor as usize >= state.sys_mem_usage.len() { return; }
        let values = [cached, free, zram, kernel, native];
        let row = &mut state.sys_mem_usage[factor as usize];
        let old_count = row[0];
        if old_count == 0 {
            row[0] = 1;
            for (category, value) in values.into_iter().enumerate() {
                let offset = 1 + category * 3;
                row[offset] = value;
                row[offset + 1] = value;
                row[offset + 2] = value;
            }
            return;
        }
        let new_count = old_count + 1;
        row[0] = new_count;
        for (category, value) in values.into_iter().enumerate() {
            let offset = 1 + category * 3;
            row[offset] = row[offset].min(value);
            row[offset + 1] = ((row[offset + 1] as f64 * old_count as f64
                + value as f64) / new_count as f64) as i64;
            row[offset + 2] = row[offset + 2].max(value);
        }
    }

    /// ProcessProfileRecord.addPss: common ProcessState first, then each fixed package holder
    /// in original reverse ArrayMap order when the common process is multi-package. The caller
    /// has already logged am_pss and retains the same ProcessRecord generation during this call.
    pub(crate) fn record_process_pss(&self, raw: &ProcessStatsPssSample<'_>) {
        let process_name = raw.process_name.to_owned();
        let packages = raw.packages;
        let _monitor = self.monitor.enter();
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let now = uptime_millis();
        if let Some((count, duration)) = state.pss_type_counts.get_mut(raw.stat_type as usize) {
            *count = count.wrapping_add(1);
            *duration = duration.wrapping_add(raw.duration);
        }
        let common_key = (process_name.clone(), raw.uid);
        let Some(common) = state.common_processes.get(&common_key) else { return; };
        let root = Arc::clone(&common.tracker);
        let (combined_state, multi_package) = {
            let mut common = root.lock().unwrap_or_else(|error| error.into_inner());
            let combined_state = common.current_combined_state;
            common.add_sample(combined_state, now, raw.pss, raw.uss, raw.rss);
            (combined_state, common.multi_package)
        };
        // A single package's holder aliases this same common tracker. Only a
        // multi-package process has fixed holders to receive the additional merge.
        if multi_package {
            for holder in packages.iter().rev() {
                let key = ProcessKey { package: holder.package.to_owned(), uid: raw.uid,
                    version: holder.version, name: process_name.clone() };
                let fixed = state.get_process_tracker(&key, now as i64);
                fixed.lock().unwrap_or_else(|error| error.into_inner())
                    .merge_sample(combined_state, raw.pss, raw.uss, raw.rss);
            }
        }
    }

    /// ProcessProfileRecord tracker transitions under the original ProcessStats
    /// monitor. STATE is ProcessState.setState: common first, then reverse fixed
    /// package holders only when the common object has been split.
    pub(crate) fn process_transition(&self, raw: &ProcessStatsProcess<'_>, transition: i32) {
        const STATE_COUNT: i32 = 16;
        let process_name = raw.process_name.to_owned();
        let base_key = ProcessKey { package: raw.base_package.to_owned(), uid: raw.uid,
            version: raw.base_version, name: process_name.clone() };
        let packages = raw.packages;
        let common_key = (process_name.clone(), raw.uid);
        let _monitor = self.monitor.enter();
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let now = raw.now as i64;
        let base = state.get_process_tracker(&base_key, now);
        // onProcessActive resolves each actual PackageStateHolder before subsequent
        // state transitions. This also performs the original shared->fixed split.
        if transition == PROCESS_STATS_ACTIVE {
            for holder in packages {
                let key = ProcessKey { package: holder.package.to_owned(), uid: raw.uid,
                    version: holder.version, name: process_name.clone() };
                let fixed = state.get_process_tracker(&key, now);
                fixed.lock().unwrap_or_else(|error| error.into_inner()).active = true;
            }
            base.lock().unwrap_or_else(|error| error.into_inner()).active = true;
            return;
        }
        let common = Arc::clone(&state.common_processes[&common_key].tracker);
        let factor = state.mem_factor.max(0);
        let started = if Arc::ptr_eq(&base, &common) {
            state.processes.iter().filter(|(key, _)| key.name == process_name && key.uid == raw.uid)
                .fold(0_i32, |total, (_, process)| total.wrapping_add(process.started))
        } else { state.processes[&base_key].started };
        // setState maps STATE_NOTHING to SERVICE_RESTARTING while this base
        // tracker has started services; inactive/reset use that same setState body.
        let proc_state = if transition == PROCESS_STATS_STATE { raw.proc_state } else { -1 };
        let combined = if proc_state < 0 {
            if started > 0 { 9 + factor * STATE_COUNT } else { STATE_NOTHING }
        } else {
            PROCESS_STATE_TO_STATE[proc_state as usize] + factor * STATE_COUNT
        };
        state.set_process_combined_state(&common, raw.uid, combined, now);
        let multi_package = common.lock().unwrap_or_else(|error| error.into_inner()).multi_package;
        if multi_package {
            for holder in packages.iter().rev() {
                let key = ProcessKey { package: holder.package.to_owned(), uid: raw.uid,
                    version: holder.version, name: process_name.clone() };
                let fixed = state.get_process_tracker(&key, now);
                state.set_process_combined_state(&fixed, raw.uid, combined, now);
            }
        }
        if transition == PROCESS_STATS_INACTIVE {
            base.lock().unwrap_or_else(|error| error.into_inner()).active = false;
            for holder in packages {
                let key = ProcessKey { package: holder.package.to_owned(), uid: raw.uid,
                    version: holder.version, name: process_name.clone() };
                let fixed = state.get_process_tracker(&key, now);
                if !Arc::ptr_eq(&fixed, &base) {
                    fixed.lock().unwrap_or_else(|error| error.into_inner()).active = false;
                }
            }
        } else if transition == PROCESS_STATS_RESET_PACKAGES && packages.len() != 1 {
            for holder in packages {
                let key = ProcessKey { package: holder.package.to_owned(), uid: raw.uid,
                    version: holder.version, name: process_name.clone() };
                let fixed = state.get_process_tracker(&key, now);
                if !Arc::ptr_eq(&fixed, &base) {
                    fixed.lock().unwrap_or_else(|error| error.into_inner()).active = false;
                }
            }
        }
    }
    pub fn should_write_now(&self, now: u64) -> bool {
        let _monitor = self.monitor.enter();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if now <= state.last_write + 30 * 60 * 1000 { return false; }
        if elapsed_realtime_millis() > state.start_realtime + 3 * 60 * 60 * 1000
            && uptime_millis() > state.start_uptime + 60 * 60 * 1000 {
            state.commit_pending = true;
        }
        true
    }
    #[allow(dead_code)]
    pub fn mark_shutdown(&self) {
        let _monitor = self.monitor.enter();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.shutting_down = true;
        state.flags |= FLAG_SHUTDOWN;
    }

}

fn file_failure(error: OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}

fn stats_wtf(message: &str) -> Result<(), CallbackFailure> {
    native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
        "ProcessStats", message)
        .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
    Ok(())
}

#[cfg(not(native_services_image))]
unsafe fn direct_start_association(context: *mut c_void, request: &ProcessStatsAssociationRequest)
    -> Result<Option<Arc<dyn ProcessStatsAssociation>>, CallbackFailure> {
    (*context.cast::<Arc<ProcessStatsInternalOwner>>()).start_association(request)
}
#[cfg(not(native_services_image))]
unsafe fn direct_activate_package(context: *mut c_void, package: &str, uid: u32, version: i64, process: &str)
    -> Result<(), CallbackFailure> {
    (*context.cast::<Arc<ProcessStatsInternalOwner>>()).activate_package(package, uid, version, process)
}
#[cfg(not(native_services_image))]
unsafe fn direct_update_tracking_associations(context: *mut c_void, sequence: i64, now: u64)
    -> Result<(), CallbackFailure> {
    (*context.cast::<Arc<ProcessStatsInternalOwner>>()).update_tracking_associations(sequence, now)
}
#[cfg(not(native_services_image))]
unsafe fn direct_is_mem_factor_lowered(context: *mut c_void) -> bool {
    (*context.cast::<Arc<ProcessStatsInternalOwner>>()).mem_factor_lowered()
}
#[cfg(not(native_services_image))]
unsafe fn direct_should_write_now(context: *mut c_void, now: u64) -> bool {
    (*context.cast::<Arc<ProcessStatsInternalOwner>>()).should_write_now(now)
}

#[cfg(not(native_services_image))]
unsafe fn direct_write_state_async(context: *mut c_void) -> Result<(), CallbackFailure> {
    (*context.cast::<Arc<ProcessStatsInternalOwner>>()).write_state_async()
}

// The process-lifetime SystemProperties list retains this same original service. All
// mutable stats/pending/file state is under the original monitors plus short storage locks;
// its failure/source remains in the same CF through the shared catch and log RETURN.
struct ProcessStatsPropertyCallback(Arc<ProcessStatsInternalOwner>);
// SAFETY: this resident system_server callback may run concurrently/reentrantly on the
// reporting thread. on_property_changed serializes its same owner monitor, holds no storage
// borrow across shared calls, and returns the original CF without unwinding or type guessing.
// Both platform images remain resident through the original callback-list final release.
unsafe impl native_framework::native_system_properties_callbacks::ChangeRunnable
    for ProcessStatsPropertyCallback {
    fn run(&self) -> Result<(), CallbackFailure> { self.0.on_property_changed() }
}
fn parse_page_types(text: String) -> Vec<PageType> {
    text.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        if words.next()? != "Node" { return None; }
        let node = words.next()?.trim_end_matches(',').parse().ok()?;
        if words.next()? != "zone" { return None; }
        let zone = words.next()?.trim_end_matches(',').to_owned();
        if words.next()? != "type" { return None; }
        let label = words.next()?.to_owned();
        let sizes = words.filter_map(|v| v.parse().ok()).collect();
        Some(PageType { node, zone, label, sizes })
    }).collect()
}
#[cfg(not(native_services_image))]
unsafe fn release(c: *mut c_void) {
    drop(Box::from_raw(c.cast::<Arc<ProcessStatsInternalOwner>>()));
}
#[cfg(not(native_services_image))]
unsafe fn direct_set_mem_factor_and_get(c: *mut c_void, factor: i32,
    screen_on: &dyn Fn() -> bool, current: *mut i32) -> bool {
    let owner = &*c.cast::<Arc<ProcessStatsInternalOwner>>();
    let (changed, value) = owner.set_mem_factor_and_get(factor, screen_on);
    *current = value;
    changed
}
#[cfg(not(native_services_image))]
unsafe fn direct_service_transition(c: *mut c_void,
    key: &ProcessStatsServiceKey<'_>, transition: ProcessStatsServiceTransition, enabled: bool) {
    (*c.cast::<Arc<ProcessStatsInternalOwner>>())
        .service_transition(key, transition, enabled);
}
#[cfg(not(native_services_image))]
unsafe fn direct_service_execution_finished(c: *mut c_void,
    key: &ProcessStatsServiceKey<'_>, lifecycle: ProcessStatsServiceLifecycle, finishing: bool)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    (*c.cast::<Arc<ProcessStatsInternalOwner>>()).service_execution_finished(key, lifecycle, finishing)
}
#[cfg(not(native_services_image))]
unsafe fn direct_add_sys_mem_usage(c: *mut c_void,
    cached: i64, free: i64, zram: i64, kernel: i64, native: i64,
    caller_log: fn(i64, i64, i64, i64, i64)) {
    let owner = &*c.cast::<Arc<ProcessStatsInternalOwner>>();
    // AppProfiler's original EventLog and ProcessStats update share this same mLock
    // interval. The caller retains the logging operation and unit conversion.
    owner.with_lock(|| {
        caller_log(cached, free, zram, kernel, native);
        owner.add_sys_mem_usage(cached, free, zram, kernel, native);
    });
}
#[cfg(not(native_services_image))]
unsafe fn direct_record_process_pss(c: *mut c_void,
    sample: &ProcessStatsPssSample<'_>) {
    (*c.cast::<Arc<ProcessStatsInternalOwner>>()).record_process_pss(sample);
}
#[cfg(not(native_services_image))]
unsafe fn direct_process_transition(c: *mut c_void,
    process: &ProcessStatsProcess<'_>, transition: i32) {
    (*c.cast::<Arc<ProcessStatsInternalOwner>>()).process_transition(process, transition);
}
#[cfg(not(native_services_image))]
unsafe fn direct_with_process_stats_lock(c: *mut c_void,
    consumer: &dyn Fn() -> Result<(), native_framework::native_handler_runtime::CallbackFailure>)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    let owner = &*c.cast::<Arc<ProcessStatsInternalOwner>>();
    owner.with_lock(consumer)
}
