// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Framework BinderCallsStats and BinderLatencyObserver owners.
//!
//! Service authorization, Settings interpretation and LocalService publication stay in services.
//! Accounting, actual callback leases, call sessions and latency histograms stay in these classes.

#[cfg(not(native_framework_libcore))]
extern crate self as native_binder_calls_stats;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;

#[cfg(native_binder_calls_stats_standalone)]
use native_cached_device_state::{CachedDeviceStateReadonly, TimeInStateStopwatch};
#[cfg(not(native_binder_calls_stats_standalone))]
use crate::native_cached_device_state::{CachedDeviceStateReadonly, TimeInStateStopwatch};

pub mod binder_latency_buckets;
use native_handler_runtime::{CallbackToken, Handler, Looper, MessageOptions, TypedHandler};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const TAG: &str = "BinderCallsStats";
const PER_USER_RANGE: i32 = 100_000;
const FIRST_APPLICATION_UID: i32 = 10_000;
const CALL_SESSIONS_POOL_SIZE: usize = 100;
const MAX_EXCEPTION_COUNT_SIZE: usize = 50;
const CALL_STATS_OBSERVER_DEBOUNCE_MILLIS: u64 = 5_000;

/// Original Android 14 ENABLED_DEFAULT value.
pub const ENABLED_DEFAULT: bool = true;
/// Original Android 14 DETAILED_TRACKING_DEFAULT value.
pub const DETAILED_TRACKING_DEFAULT: bool = true;
/// Original Android 14 PERIODIC_SAMPLING_INTERVAL_DEFAULT value.
pub const PERIODIC_SAMPLING_INTERVAL_DEFAULT: i32 = 1_000;
/// Original Android 14 TRACK_SCREEN_INTERACTIVE_DEFAULT value.
pub const TRACK_SCREEN_INTERACTIVE_DEFAULT: bool = false;
/// Original Android 14 TRACK_DIRECT_CALLING_UID_DEFAULT value.
pub const TRACK_DIRECT_CALLING_UID_DEFAULT: bool = true;
/// Original Android 14 IGNORE_BATTERY_STATUS_DEFAULT value.
pub const IGNORE_BATTERY_STATUS_DEFAULT: bool = false;
/// Original Android 14 COLLECT_LATENCY_DATA_DEFAULT value.
pub const COLLECT_LATENCY_DATA_DEFAULT: bool = true;
/// Original Android 14 MAX_BINDER_CALL_STATS_COUNT_DEFAULT value.
pub const MAX_BINDER_CALL_STATS_COUNT_DEFAULT: i64 = 1_500;
/// Original Android 14 SHARDING_MODULO_DEFAULT value.
pub const SHARDING_MODULO_DEFAULT: i32 = 1;

/// Original Android 14 LATENCY_SAMPLING_INTERVAL_DEFAULT value.
pub const LATENCY_SAMPLING_INTERVAL_DEFAULT: i32 = 10;
/// Original Android 14 LATENCY_SHARDING_MODULO_DEFAULT value.
pub const LATENCY_SHARDING_MODULO_DEFAULT: i32 = 1;
/// Original Android 14 LATENCY_PUSH_INTERVAL_MINUTES_DEFAULT value.
pub const LATENCY_PUSH_INTERVAL_MINUTES_DEFAULT: i32 = 360;
/// Original Android 14 LATENCY_BUCKET_COUNT_DEFAULT value.
pub const LATENCY_BUCKET_COUNT_DEFAULT: i32 = 100;
/// Original Android 14 LATENCY_FIRST_BUCKET_SIZE_DEFAULT value.
pub const LATENCY_FIRST_BUCKET_SIZE_DEFAULT: i32 = 5;
/// Original Android 14 LATENCY_BUCKET_SCALE_FACTOR_DEFAULT value.
pub const LATENCY_BUCKET_SCALE_FACTOR_DEFAULT: f32 = 1.125;

const OVERFLOW_BINDER_CLASS: &str = "com.android.internal.os.BinderCallsStats$OverflowBinder";
const OVERFLOW_TRANSACTION_CODE: i32 = -1;
const OVERFLOW_CALLING_UID: i32 = -1;
const EXCEPTION_COUNT_OVERFLOW_NAME: &str = "overflow";

/// Original BinderInternal.WorkSourceProvider boundary; authorization state stays in its service.
pub trait WorkSourceProvider: Send + Sync {
    /// Resolves the real calling UID and untrusted work-source UID at the original callback point.
    fn resolve_work_source_uid(&self, calling_uid: i32, untrusted_work_source_uid: i32) -> i32;
}

static INSTALLED_OBSERVER: Mutex<Option<Arc<BinderCallsStats>>> = Mutex::new(None);

/// Original BinderInternal.CallStatsObserver implemented by the service that receives the data.
pub trait CallStatsObserver: Send + Sync {
    /// Receives the cloned CallStats batch for the UID before accounting clears increments.
    fn note_call_stats(&self, work_source_uid: i32, incremental_call_count: i64,
        stats: Vec<BinderCallStat>);
    /// Delivers the original Binder thread list synchronously.
    fn note_binder_thread_native_ids(&self, tids: &[i32])
        -> Result<(), native_handler_runtime::CallbackFailure>;
}

#[repr(C)]
struct LatencyHistogramAbi {
    binder_class: *const u8,
    binder_class_length: usize,
    method_name: *const u8,
    method_name_length: usize,
    buckets: *const i32,
    bucket_count: usize,
}

extern "C" {
    fn native_binder_calls_stats_thread_cpu_micros() -> i64;
    fn native_binder_calls_stats_elapsed_realtime_micros() -> i64;
    fn native_binder_calls_stats_current_tid() -> i32;
    fn native_binder_calls_stats_random_bounded(bound: u32) -> u32;
    fn native_binder_calls_stats_write_latency(
        histograms: *const LatencyHistogramAbi,
        histogram_count: usize,
        sampling_interval: f32,
        sharding_modulo: i32,
        bucket_count: i32,
        first_bucket_size: i32,
        bucket_scale_factor: f32,
    );
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn log_warning(message: impl AsRef<str>) {
    crate::native_log_output::warning(crate::native_log_output::SYSTEM, TAG, message.as_ref());
}

fn log_error(message: impl AsRef<str>) {
    crate::native_log_output::error(crate::native_log_output::SYSTEM, TAG, message.as_ref());
}

fn elapsed_realtime_micros() -> i64 {
    unsafe { native_binder_calls_stats_elapsed_realtime_micros() }
}

fn thread_cpu_micros() -> i64 {
    unsafe { native_binder_calls_stats_thread_cpu_micros() }
}

fn random_bounded(bound: i32) -> u32 {
    debug_assert!(bound > 0);
    unsafe { native_binder_calls_stats_random_bounded(bound as u32) }
}

fn app_id(uid: i32) -> i32 {
    uid.rem_euclid(PER_USER_RANGE)
}

fn is_core_uid(uid: i32) -> bool {
    uid >= 0 && app_id(uid) < FIRST_APPLICATION_UID
}

fn java_string_hash(value: &str) -> i32 {
    value
        .encode_utf16()
        .fold(0_i32, |hash, code_unit| hash.wrapping_mul(31).wrapping_add(code_unit as i32))
}

struct Dependencies {
    battery_stopwatch: TimeInStateStopwatch,
    observer: Arc<dyn CallStatsObserver>,
    device: CachedDeviceStateReadonly,
}

impl Drop for Dependencies {
    fn drop(&mut self) {
        self.battery_stopwatch.close();
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct CallStatKey {
    calling_uid: i32,
    binder_class: String,
    transaction_code: i32,
    screen_interactive: bool,
}

/// Complete `BinderCallsStats.CallStat` data at the BatteryStats hand-off.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BinderCallStat {
    /// Direct Binder caller UID.
    pub calling_uid: i32,
    /// Service endpoint class name.
    pub binder_class: String,
    method_name: String,
    /// Binder transaction code.
    pub transaction_code: i32,
    /// Whether the screen was interactive for the sample.
    pub screen_interactive: bool,
    /// Number of calls selected for detailed recording.
    pub recorded_call_count: i64,
    /// Total calls represented by this record.
    pub call_count: i64,
    /// Recorded CPU duration in microseconds.
    pub cpu_time_micros: i64,
    /// Maximum CPU duration in microseconds.
    pub max_cpu_time_micros: i64,
    /// Recorded latency in microseconds.
    pub latency_micros: i64,
    /// Maximum latency in microseconds.
    pub max_latency_micros: i64,
    /// Maximum request size in bytes.
    pub max_request_size_bytes: i64,
    /// Maximum reply size in bytes.
    pub max_reply_size_bytes: i64,
    /// Number of calls that threw.
    pub exception_count: i64,
    /// Incremental call count carried by the observer record.
    pub incremental_call_count: i64,
}

impl BinderCallStat {
    fn new(key: &CallStatKey, method_name: &str) -> Self {
        Self {
            calling_uid: key.calling_uid,
            binder_class: key.binder_class.clone(),
            method_name: method_name.to_owned(),
            transaction_code: key.transaction_code,
            screen_interactive: key.screen_interactive,
            ..Self::default()
        }
    }
}

#[derive(Clone)]
/// Original public exported accounting snapshot.
pub struct ExportedCallStat {
    /// Original work source uid field.
    pub work_source_uid: i32,
    /// Original calling uid field.
    pub calling_uid: i32,
    /// Original class name field.
    pub class_name: String,
    /// Original method name field.
    pub method_name: String,
    /// Original screen interactive field.
    pub screen_interactive: bool,
    /// Original cpu time micros field.
    pub cpu_time_micros: i64,
    /// Original max cpu time micros field.
    pub max_cpu_time_micros: i64,
    /// Original latency micros field.
    pub latency_micros: i64,
    /// Original max latency micros field.
    pub max_latency_micros: i64,
    /// Original call count field.
    pub call_count: i64,
    /// Original recorded call count field.
    pub recorded_call_count: i64,
    /// Original max request size bytes field.
    pub max_request_size_bytes: i64,
    /// Original max reply size bytes field.
    pub max_reply_size_bytes: i64,
    /// Original exception count field.
    pub exception_count: i64,
}

#[derive(Default)]
struct UidEntry {
    incremental_call_count: i64,
    call_count: i64,
    recorded_call_count: i64,
    cpu_time_micros: i64,
    record_all_transactions: bool,
    call_stats: BTreeMap<CallStatKey, BinderCallStat>,
}

#[derive(Default)]
struct CallSession {
    binder_class: String,
    method_name: String,
    transaction_code: i32,
    calling_uid: i32,
    exception_thrown: bool,
    recorded_call: bool,
    cpu_time_started: i64,
    time_started: i64,
}

struct State {
    dependencies: Option<Dependencies>,
    detailed_tracking: bool,
    periodic_sampling_interval: i32,
    max_binder_call_stats_count: i64,
    track_screen_interactive: bool,
    track_direct_calling_uid: bool,
    ignore_battery_status: bool,
    collect_latency_data: bool,
    sharding_modulo: i32,
    sharding_offset: i32,
    recording_all_transactions_for_uid: bool,
    add_debug_entries: bool,
    call_stats_count: i64,
    uid_entries: BTreeMap<i32, UidEntry>,
    exception_counts: BTreeMap<String, i32>,
    native_tids: Vec<i32>,
    pending_observer_uids: BTreeSet<i32>,
    own_process_uid: i32,
    start_elapsed_time_millis: i64,
}

impl State {
    fn new(own_process_uid: i32) -> Self {
        Self {
            dependencies: None,
            detailed_tracking: DETAILED_TRACKING_DEFAULT,
            periodic_sampling_interval: PERIODIC_SAMPLING_INTERVAL_DEFAULT,
            max_binder_call_stats_count: MAX_BINDER_CALL_STATS_COUNT_DEFAULT,
            track_screen_interactive: TRACK_SCREEN_INTERACTIVE_DEFAULT,
            track_direct_calling_uid: TRACK_DIRECT_CALLING_UID_DEFAULT,
            ignore_battery_status: IGNORE_BATTERY_STATUS_DEFAULT,
            collect_latency_data: COLLECT_LATENCY_DATA_DEFAULT,
            sharding_modulo: SHARDING_MODULO_DEFAULT,
            sharding_offset: random_bounded(SHARDING_MODULO_DEFAULT) as i32,
            recording_all_transactions_for_uid: false,
            add_debug_entries: false,
            call_stats_count: 0,
            uid_entries: BTreeMap::new(),
            exception_counts: BTreeMap::new(),
            native_tids: Vec::new(),
            pending_observer_uids: BTreeSet::new(),
            own_process_uid,
            start_elapsed_time_millis: elapsed_realtime_micros() / 1_000,
        }
    }

    fn can_collect(&self) -> bool {
        if self.recording_all_transactions_for_uid || self.ignore_battery_status {
            return true;
        }
        let Some(dependencies) = self.dependencies.as_ref() else {
            return false;
        };
        // CachedDeviceState.Readonly is expressly a fast readonly LocalService.  Do not replace
        // it with a host cache and do not hold a second state machine here.
        !dependencies.device.is_charging()
    }

    fn screen_interactive(&self) -> bool {
        if !self.track_screen_interactive {
            return false;
        }
        let Some(dependencies) = self.dependencies.as_ref() else {
            return false;
        };
        dependencies.device.is_screen_interactive()
    }

    fn reset(&mut self) {
        self.call_stats_count = 0;
        self.uid_entries.clear();
        self.exception_counts.clear();
        self.recording_all_transactions_for_uid = false;
        self.pending_observer_uids.clear();
        self.start_elapsed_time_millis = elapsed_realtime_micros() / 1_000;
        if let Some(dependencies) = self.dependencies.as_ref() {
            dependencies.battery_stopwatch.reset();
        }
    }
}

/// Original Framework BinderCallsStats accounting object and callback leases.
pub struct BinderCallsStats {
    state: Mutex<State>,
    work_source_provider: Arc<dyn WorkSourceProvider>,
    sessions: Mutex<Vec<CallSession>>,
    delayed_flush: TypedHandler<()>,
    delayed_flush_token: CallbackToken,
    latency: Arc<LatencyObserver>,
}

impl BinderCallsStats {
    /// Constructs the original accounting object with its actual service work-source provider.
    pub fn new(
        background_handler: Handler,
        own_process_uid: i32,
        work_source_provider: Arc<dyn WorkSourceProvider>,
    ) -> Arc<Self> {
        let latency = LatencyObserver::new(background_handler);
        Arc::new_cyclic(|weak: &Weak<Self>| {
            let main_handler = Looper::main_handler()
                .expect("BinderCallsStats onStart requires the existing system-server main Looper");
            let flush_weak = Weak::clone(weak);
            let delayed_flush = main_handler.typed(Arc::new(move |_| {
                if let Some(stats) = flush_weak.upgrade() {
                    stats.flush_call_stats_to_battery();
                }
            }));
            Self {
                work_source_provider,
                state: Mutex::new(State::new(own_process_uid)),
                sessions: Mutex::new(Vec::new()),
                delayed_flush,
                delayed_flush_token: CallbackToken::new(),
                latency,
            }
        })
    }

    /// Installs the original phase-500 device state and call statistics observer.
    pub fn set_dependencies(&self, device: CachedDeviceStateReadonly, observer: Arc<dyn CallStatsObserver>)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        if lock(&self.state).dependencies.is_some() {
            return Ok(false);
        }
        let dependencies = Dependencies {
            battery_stopwatch: device.create_time_on_battery_stopwatch(),
            observer,
            device,
        };
        {
            let mut state = lock(&self.state);
            if state.dependencies.is_some() {
                return Ok(false);
            }
            state.dependencies = Some(dependencies);
        }
        // setCallStatsObserver immediately sends the copy-on-write Binder-thread list and starts
        // its debounce cadence, before Settings installs the global Binder observer.
        self.note_binder_thread_native_ids()?;
        self.schedule_call_stats_flush();
        Ok(true)
    }


    fn schedule_call_stats_flush(&self) {
        self.delayed_flush
            .handler()
            .remove_callbacks(self.delayed_flush_token, None);
        if let Err(error) = self.delayed_flush.send_delayed(
            (),
            CALL_STATS_OBSERVER_DEBOUNCE_MILLIS,
            MessageOptions {
                callback_token: Some(self.delayed_flush_token),
                ..MessageOptions::default()
            },
        ) {
            log_error(format!("Unable to schedule BinderCallsStats observer delivery: {error}"));
        }
    }

    fn note_binder_thread_native_ids(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let (sink, tids) = {
            let state = lock(&self.state);
            let Some(dependencies) = state.dependencies.as_ref() else { return Ok(()); };
            let mut tids = Vec::new();
            tids.try_reserve_exact(state.native_tids.len())
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            tids.extend_from_slice(&state.native_tids);
            (dependencies.observer.clone(), tids)
        };
        // The original data lock ends before entering BatteryStatsService's lock.
        sink.note_binder_thread_native_ids(&tids)
    }

    fn note_native_thread_id(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let tid = unsafe { native_binder_calls_stats_current_tid() };
        if lock(&self.state).native_tids.binary_search(&tid).is_ok() { return Ok(()); }
        {
            let mut state = lock(&self.state);
            if let Err(index) = state.native_tids.binary_search(&tid) {
                state.native_tids.try_reserve(1)
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                state.native_tids.insert(index, tid);
            }
        }
        // A competing insertion after the first check still reaches the observer, as in
        // Java's copy-on-write double-check. Publish the TID before a callback failure.
        self.note_binder_thread_native_ids()
    }

    fn obtain_session(&self) -> CallSession {
        lock(&self.sessions).pop().unwrap_or_default()
    }

    fn recycle_session(&self, mut session: CallSession) {
        session.binder_class.clear();
        session.method_name.clear();
        let mut sessions = lock(&self.sessions);
        if sessions.len() < CALL_SESSIONS_POOL_SIZE {
            sessions.push(session);
        }
    }

    fn call_started(
        self: &Arc<Self>,
        binder_class: String,
        method_name: String,
        transaction_code: i32,
        calling_uid: i32,
    ) -> Result<Option<CallHandle>, native_handler_runtime::CallbackFailure> {
        self.note_native_thread_id()?;
        let (collect_cpu, collect_latency, recording_all, sampling_interval) = {
            let state = lock(&self.state);
            (
                state.can_collect(),
                state.collect_latency_data,
                state.recording_all_transactions_for_uid,
                state.periodic_sampling_interval,
            )
        };
        if !collect_cpu && !collect_latency {
            return Ok(None);
        }
        let mut session = self.obtain_session();
        session.binder_class = binder_class;
        session.method_name = method_name;
        session.transaction_code = transaction_code;
        session.calling_uid = calling_uid;
        session.exception_thrown = false;
        session.recorded_call = random_bounded(sampling_interval) == 0;
        session.cpu_time_started = -1;
        session.time_started = -1;
        if collect_cpu && (recording_all || session.recorded_call) {
            session.cpu_time_started = thread_cpu_micros();
            session.time_started = elapsed_realtime_micros();
        } else if collect_latency {
            session.time_started = elapsed_realtime_micros();
        }
        Ok(Some(CallHandle { owner: Arc::clone(self), session }))
    }

    fn call_threw(&self, session: &mut CallSession, exception_name: String) {
        session.exception_thrown = true;
        let mut state = lock(&self.state);
        let key = if state.exception_counts.len() >= MAX_EXCEPTION_COUNT_SIZE {
            EXCEPTION_COUNT_OVERFLOW_NAME.to_owned()
        } else {
            exception_name
        };
        let count = state.exception_counts.entry(key).or_insert(0);
        *count = count.wrapping_add(1);
    }

    fn call_ended(&self, session: CallSession, request_size: i32, reply_size: i32,
                  untrusted_work_source_uid: i32) {
        let collect_latency = lock(&self.state).collect_latency_data;
        if collect_latency {
            self.latency.call_ended(&session);
        }

        let should_schedule = {
            let mut state = lock(&self.state);
            // BinderCallsStats intentionally checks the battery state again under its accounting
            // lock.  The readonly callback is the original fast LocalService query, not a stale
            // entry snapshot.
            if !state.can_collect() {
                false
            } else {
                let work_source_uid =
                    self.work_source_provider.resolve_work_source_uid(session.calling_uid, untrusted_work_source_uid);
                let record_call = session.recorded_call ||
                    (state.recording_all_transactions_for_uid && state
                        .uid_entries
                        .get(&work_source_uid)
                        .map_or(false, |entry| entry.record_all_transactions));
                let (cpu_duration, latency_duration) = if record_call {
                    (
                        thread_cpu_micros().wrapping_sub(session.cpu_time_started),
                        elapsed_realtime_micros().wrapping_sub(session.time_started),
                    )
                } else {
                    (0, 0)
                };
                let screen_interactive = state.screen_interactive();
                let calling_uid = if state.track_direct_calling_uid {
                    session.calling_uid
                } else {
                    OVERFLOW_CALLING_UID
                };

                if record_call {
                    let requested = CallStatKey {
                        calling_uid,
                        binder_class: session.binder_class.clone(),
                        transaction_code: session.transaction_code,
                        screen_interactive,
                    };
                    let existing = state
                        .uid_entries
                        .get(&work_source_uid)
                        .map_or(false, |entry| entry.call_stats.contains_key(&requested));
                    let key = if existing ||
                        state.call_stats_count < state.max_binder_call_stats_count {
                        requested
                    } else {
                        CallStatKey {
                            calling_uid: OVERFLOW_CALLING_UID,
                            binder_class: OVERFLOW_BINDER_CLASS.to_owned(),
                            transaction_code: OVERFLOW_TRANSACTION_CODE,
                            screen_interactive: false,
                        }
                    };
                    let is_new = !state
                        .uid_entries
                        .get(&work_source_uid)
                        .map_or(false, |entry| entry.call_stats.contains_key(&key));
                    if is_new {
                        state.call_stats_count = state.call_stats_count.wrapping_add(1);
                    }
                    let detailed_tracking = state.detailed_tracking;
                    {
                        let entry = state.uid_entries.entry(work_source_uid).or_default();
                        entry.call_count = entry.call_count.wrapping_add(1);
                        entry.incremental_call_count = entry.incremental_call_count.wrapping_add(1);
                        entry.cpu_time_micros = entry.cpu_time_micros.wrapping_add(cpu_duration);
                        entry.recorded_call_count = entry.recorded_call_count.wrapping_add(1);
                        let call_stat = entry
                            .call_stats
                            .entry(key.clone())
                            .or_insert_with(|| BinderCallStat::new(&key, &session.method_name));
                        call_stat.call_count = call_stat.call_count.wrapping_add(1);
                        call_stat.incremental_call_count =
                            call_stat.incremental_call_count.wrapping_add(1);
                        call_stat.recorded_call_count = call_stat.recorded_call_count.wrapping_add(1);
                        call_stat.cpu_time_micros =
                            call_stat.cpu_time_micros.wrapping_add(cpu_duration);
                        call_stat.max_cpu_time_micros =
                            call_stat.max_cpu_time_micros.max(cpu_duration);
                        call_stat.latency_micros =
                            call_stat.latency_micros.wrapping_add(latency_duration);
                        call_stat.max_latency_micros =
                            call_stat.max_latency_micros.max(latency_duration);
                        if detailed_tracking {
                            if session.exception_thrown {
                                call_stat.exception_count = call_stat.exception_count.wrapping_add(1);
                            }
                            call_stat.max_request_size_bytes = call_stat
                                .max_request_size_bytes
                                .max(request_size as i64);
                            call_stat.max_reply_size_bytes =
                                call_stat.max_reply_size_bytes.max(reply_size as i64);
                        }
                    }
                } else {
                    let key = CallStatKey {
                        calling_uid,
                        binder_class: session.binder_class.clone(),
                        transaction_code: session.transaction_code,
                        screen_interactive,
                    };
                    let entry = state.uid_entries.entry(work_source_uid).or_default();
                    entry.call_count = entry.call_count.wrapping_add(1);
                    entry.incremental_call_count = entry.incremental_call_count.wrapping_add(1);
                    if let Some(call_stat) = entry.call_stats.get_mut(&key) {
                        call_stat.call_count = call_stat.call_count.wrapping_add(1);
                        call_stat.incremental_call_count =
                            call_stat.incremental_call_count.wrapping_add(1);
                    }
                }
                if !is_core_uid(work_source_uid) {
                    state.pending_observer_uids.insert(work_source_uid);
                    true
                } else {
                    false
                }
            }
        };
        if should_schedule {
            self.schedule_call_stats_flush();
        }
        self.recycle_session(session);
    }

    fn flush_call_stats_to_battery(&self) {
        if lock(&self.state).dependencies.is_none() {
            return;
        }
        // With an observer installed, re-schedule even when no app UID has accumulated data.
        self.schedule_call_stats_flush();
        let mut state = lock(&self.state);
        let Some(dependencies) = state.dependencies.as_ref() else { return; };
        let observer = dependencies.observer.clone();
        let pending_uids = state.pending_observer_uids.iter().copied().collect::<Vec<_>>();
        // AOSP delivers each cloned batch under mLock, then resets that UID's increments.
        // BatteryStats transfers the batch to its existing Handler.
        for uid in pending_uids {
            let Some(entry) = state.uid_entries.get_mut(&uid) else { continue; };
            let stats = entry.call_stats.values().cloned().collect();
            observer.note_call_stats(uid, entry.incremental_call_count, stats);
            entry.incremental_call_count = 0;
            for stat in entry.call_stats.values_mut() {
                stat.incremental_call_count = 0;
            }
        }
        state.pending_observer_uids.clear();
    }

    /// Applies the original detailed-tracking setting and reset boundary.
    pub fn set_detailed_tracking(&self, enabled: bool) {
        let changed = {
            let mut state = lock(&self.state);
            if state.detailed_tracking == enabled {
                false
            } else {
                state.detailed_tracking = enabled;
                state.reset();
                true
            }
        };
        if changed {
            // Java resets BinderCallsStats only; latency is deliberately independent.
        }
    }

    /// Applies the original screen-interactive tracking setting.
    pub fn set_track_screen_interactive(&self, enabled: bool) {
        let mut state = lock(&self.state);
        if state.track_screen_interactive != enabled {
            state.track_screen_interactive = enabled;
            state.reset();
        }
    }

    /// Applies the original direct-caller UID tracking setting.
    pub fn set_track_direct_calling_uid(&self, enabled: bool) {
        let mut state = lock(&self.state);
        if state.track_direct_calling_uid != enabled {
            state.track_direct_calling_uid = enabled;
            state.reset();
        }
    }

    /// Applies the original battery-status tracking setting.
    pub fn set_ignore_battery_status(&self, enabled: bool) {
        let mut state = lock(&self.state);
        if state.ignore_battery_status != enabled {
            state.ignore_battery_status = enabled;
            state.reset();
        }
    }

    /// Applies the original periodic sampling interval.
    pub fn set_sampling_interval(&self, interval: i32) {
        if interval <= 0 {
            log_warning(format!("Ignored invalid sampling interval (value must be positive): {interval}"));
            return;
        }
        let mut state = lock(&self.state);
        if state.periodic_sampling_interval != interval {
            state.periodic_sampling_interval = interval;
            state.reset();
        }
    }

    /// Applies the original maximum accounting entry count.
    pub fn set_max_binder_call_stats(&self, max: i32) {
        if max <= 0 {
            log_warning(format!("Ignored invalid max value (value must be positive): {max}"));
            return;
        }
        let mut state = lock(&self.state);
        if state.max_binder_call_stats_count != max as i64 {
            state.max_binder_call_stats_count = max as i64;
            state.reset();
        }
    }

    /// Applies the original accounting sharding modulo.
    pub fn set_sharding_modulo(&self, modulo: i32) {
        if modulo <= 0 {
            log_warning(format!("Ignored invalid sharding modulo (value must be positive): {modulo}"));
            return;
        }
        let mut state = lock(&self.state);
        if state.sharding_modulo != modulo {
            state.sharding_modulo = modulo;
            state.sharding_offset = random_bounded(modulo) as i32;
            state.reset();
        }
    }

    /// Applies the original latency collection setting.
    pub fn set_collect_latency_data(&self, enabled: bool) {
        lock(&self.state).collect_latency_data = enabled;
    }

    /// Resets the original accounting state and battery stopwatch.
    pub fn reset(&self) {
        lock(&self.state).reset();
    }

    /// Returns the original exported statistics snapshot.
    pub fn exported_call_stats(&self) -> Vec<ExportedCallStat> {
        let (mut exported, debug) = {
            let state = lock(&self.state);
            // BinderCallsStats.Internal forwards this exact early return; debug entries are not
            // an alternate output channel when detailed tracking is disabled.
            if !state.detailed_tracking {
                return Vec::new();
            }
            let mut exported = Vec::new();
            for (&work_source_uid, entry) in &state.uid_entries {
                for stat in entry.call_stats.values() {
                    exported.push(ExportedCallStat {
                        work_source_uid,
                        calling_uid: stat.calling_uid,
                        class_name: stat.binder_class.clone(),
                        method_name: stat.method_name.clone(),
                        screen_interactive: stat.screen_interactive,
                        cpu_time_micros: stat.cpu_time_micros,
                        max_cpu_time_micros: stat.max_cpu_time_micros,
                        latency_micros: stat.latency_micros,
                        max_latency_micros: stat.max_latency_micros,
                        call_count: stat.call_count,
                        recorded_call_count: stat.recorded_call_count,
                        max_request_size_bytes: stat.max_request_size_bytes,
                        max_reply_size_bytes: stat.max_reply_size_bytes,
                        exception_count: stat.exception_count,
                    });
                }
            }
            // Java resolves names after releasing mLock and then has class/code ordering. Native
            // marked dispatch bodies supplied that resolved AIDL name at callStarted, so retain
            // the equivalent class/method order without a reflection resolver.
            exported.sort_by(|left, right| {
                (&left.class_name, &left.method_name, left.calling_uid, left.screen_interactive)
                    .cmp(&(
                        &right.class_name,
                        &right.method_name,
                        right.calling_uid,
                        right.screen_interactive,
                    ))
            });
            let debug = if state.add_debug_entries {
                state.dependencies.as_ref().map(|dependencies| {
                    (
                        state.own_process_uid,
                        state.start_elapsed_time_millis,
                        state.periodic_sampling_interval as i64,
                        state.sharding_modulo as i64,
                        dependencies.battery_stopwatch.clone(),
                    )
                })
            } else {
                None
            };
            (exported, debug)
        };
        if let Some((own_process_uid, start_time, sampling_interval, sharding_modulo,
            stopwatch)) = debug {
            let battery_time = stopwatch.get_millis();
            exported.push(debug_exported_call_stat(
                own_process_uid,
                "__DEBUG_start_time_millis",
                start_time,
            ));
            exported.push(debug_exported_call_stat(
                own_process_uid,
                "__DEBUG_end_time_millis",
                elapsed_realtime_micros() / 1_000,
            ));
            exported.push(debug_exported_call_stat(
                own_process_uid,
                "__DEBUG_battery_time_millis",
                battery_time,
            ));
            exported.push(debug_exported_call_stat(
                own_process_uid,
                "__DEBUG_sampling_interval",
                sampling_interval,
            ));
            exported.push(debug_exported_call_stat(
                own_process_uid,
                "__DEBUG_sharding_modulo",
                sharding_modulo,
            ));
        }
        exported
    }

    /// Returns the original exported exception statistics snapshot.
    pub fn exported_exception_stats(&self) -> Vec<(String, i32)> {
        lock(&self.state)
            .exception_counts
            .iter()
            .map(|(name, count)| (name.clone(), *count))
            .collect()
    }




    /// Installs this original Binder observer after the existing dependency facts are ready.
    pub fn install_as_binder_observer(self: &Arc<Self>, trustlist_ready: bool) -> Result<(), String> {
        if lock(&self.state).dependencies.is_none() || !trustlist_ready {
            return Err("BinderCallsStats requires phase500 DeviceState, BatteryStats, and trustlist".to_owned());
        }
        *lock(&INSTALLED_OBSERVER) = Some(Arc::clone(self));
        Ok(())
    }

    /// Removes this observer only if Binder still retains this exact object.
    pub fn remove_as_binder_observer(&self) {
        let mut installed = lock(&INSTALLED_OBSERVER);
        if installed.as_ref().map_or(false, |observer| std::ptr::eq(Arc::as_ptr(observer), self as *const _)) {
            *installed = None;
        }
    }

    /// Preserves the existing debug-setting and reset mutation under the accounting lock.
    pub fn reset_with_debug_entries(&self, enabled: bool) {
        let mut state = lock(&self.state);
        state.add_debug_entries = enabled;
        state.reset();
    }

    /// Returns the original latency observer object, preserving its identity and state.
    pub fn latency_observer(&self) -> &LatencyObserver {
        &self.latency
    }

}

fn debug_exported_call_stat(
    own_process_uid: i32,
    method_name: &str,
    value: i64,
) -> ExportedCallStat {
    ExportedCallStat {
        work_source_uid: own_process_uid,
        calling_uid: own_process_uid,
        class_name: String::new(),
        method_name: method_name.to_owned(),
        screen_interactive: false,
        cpu_time_micros: 0,
        max_cpu_time_micros: 0,
        latency_micros: value,
        max_latency_micros: 0,
        call_count: 1,
        recorded_call_count: 1,
        max_request_size_bytes: 0,
        max_reply_size_bytes: 0,
        exception_count: 0,
    }
}

impl Drop for BinderCallsStats {
    fn drop(&mut self) {
        self.delayed_flush
            .handler()
            .remove_callbacks(self.delayed_flush_token, None);
    }
}

/// The accounting snapshot for one Binder dispatch, retaining its original observer.
pub struct CallHandle {
    owner: Arc<BinderCallsStats>,
    session: CallSession,
}

impl CallHandle {
    /// Records the original exception reported by Binder's catch path.
    pub fn threw(&mut self, name: &str) {
        self.owner.call_threw(&mut self.session, name.to_owned());
    }

    /// Performs Binder's callEnded and returns the session to the same accounting owner.
    pub fn finish(self, request_size: i32, reply_size: i32, untrusted_work_source_uid: i32) {
        self.owner.call_ended(self.session, request_size, reply_size, untrusted_work_source_uid);
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct LatencyKey {
    binder_class: String,
    method_name: String,
    transaction_code: i32,
}

struct LatencyState {
    histograms: BTreeMap<LatencyKey, Vec<i32>>,
    sampling_interval: i32,
    sharding_modulo: i32,
    sharding_offset: i32,
    push_interval_minutes: i32,
    bucket_count: i32,
    first_bucket_size: i32,
    bucket_scale_factor: f32,
    thresholds: binder_latency_buckets::BinderLatencyBuckets,
}

impl LatencyState {
    fn new() -> Self {
        let thresholds = make_latency_thresholds(
            LATENCY_BUCKET_COUNT_DEFAULT,
            LATENCY_FIRST_BUCKET_SIZE_DEFAULT,
            LATENCY_BUCKET_SCALE_FACTOR_DEFAULT,
        ).expect("valid BinderLatencyObserver defaults");
        Self {
            histograms: BTreeMap::new(),
            sampling_interval: LATENCY_SAMPLING_INTERVAL_DEFAULT,
            sharding_modulo: LATENCY_SHARDING_MODULO_DEFAULT,
            sharding_offset: random_bounded(LATENCY_SHARDING_MODULO_DEFAULT) as i32,
            push_interval_minutes: LATENCY_PUSH_INTERVAL_MINUTES_DEFAULT,
            bucket_count: LATENCY_BUCKET_COUNT_DEFAULT,
            first_bucket_size: LATENCY_FIRST_BUCKET_SIZE_DEFAULT,
            bucket_scale_factor: LATENCY_BUCKET_SCALE_FACTOR_DEFAULT,
            thresholds,
        }
    }
}

/// Original Framework BinderLatencyObserver histogram and delayed-callback owner.
pub struct LatencyObserver {
    state: Mutex<LatencyState>,
    handler: TypedHandler<()>,
    callback_token: CallbackToken,
}

impl LatencyObserver {
    fn new(background_handler: Handler) -> Arc<Self> {
        Arc::new_cyclic(|weak: &Weak<Self>| {
            let callback_weak = Weak::clone(weak);
            let handler = background_handler.typed(Arc::new(move |_| {
                if let Some(observer) = callback_weak.upgrade() {
                    observer.push_to_statsd();
                }
            }));
            let observer = Self {
                state: Mutex::new(LatencyState::new()),
                handler,
                callback_token: CallbackToken::new(),
            };
            observer.schedule_next();
            observer
        })
    }

    fn schedule_next(&self) {
        self.handler
            .handler()
            .remove_callbacks(self.callback_token, None);
        let delay = {
            let state = lock(&self.state);
            (state.push_interval_minutes as u64).saturating_mul(60_000)
        };
        if let Err(error) = self.handler.send_delayed(
            (),
            delay,
            MessageOptions {
                callback_token: Some(self.callback_token),
                ..MessageOptions::default()
            },
        ) {
            log_error(format!("Unable to schedule BinderLatencyObserver push: {error}"));
        }
    }

    /// Applies the original latency observer reset operation.
    pub fn reset(&self) {
        lock(&self.state).histograms.clear();
        self.schedule_next();
    }

    /// Applies the original latency observer configure operation.
    pub fn configure(&self, sampling: i32, sharding: i32, bucket_count: i32,
                 first_bucket_size: i32, scale: f32, push_minutes: i32) {
        self.set_sampling_interval(sampling);
        self.set_sharding_modulo(sharding);
        self.set_histogram_buckets(bucket_count, first_bucket_size, scale);
        self.set_push_interval(push_minutes);
    }

    fn set_sampling_interval(&self, interval: i32) {
        if interval <= 0 {
            log_warning(format!("Ignored invalid latency sampling interval: {interval}"));
            return;
        }
        let changed = {
            let mut state = lock(&self.state);
            if state.sampling_interval == interval {
                false
            } else {
                state.sampling_interval = interval;
                state.histograms.clear();
                true
            }
        };
        if changed {
            self.schedule_next();
        }
    }

    fn set_sharding_modulo(&self, modulo: i32) {
        if modulo <= 0 {
            log_warning(format!("Ignored invalid latency sharding modulo: {modulo}"));
            return;
        }
        let changed = {
            let mut state = lock(&self.state);
            if state.sharding_modulo == modulo {
                false
            } else {
                state.sharding_modulo = modulo;
                state.sharding_offset = random_bounded(modulo) as i32;
                state.histograms.clear();
                true
            }
        };
        if changed {
            self.schedule_next();
        }
    }

    fn set_histogram_buckets(&self, bucket_count: i32, first_bucket_size: i32, scale: f32) {
        let thresholds = match make_latency_thresholds(bucket_count, first_bucket_size, scale) {
            Ok(thresholds) => thresholds,
            Err(error) => {
                log_warning(format!("Ignored invalid latency histogram configuration: {error}"));
                return;
            }
        };
        let changed = {
            let mut state = lock(&self.state);
            if state.bucket_count == bucket_count && state.first_bucket_size == first_bucket_size &&
                state.bucket_scale_factor == scale {
                false
            } else {
                state.bucket_count = bucket_count;
                state.first_bucket_size = first_bucket_size;
                state.bucket_scale_factor = scale;
                state.thresholds = thresholds;
                state.histograms.clear();
                true
            }
        };
        if changed {
            self.schedule_next();
        }
    }

    fn set_push_interval(&self, minutes: i32) {
        if minutes <= 0 {
            log_warning(format!("Ignored invalid latency push interval: {minutes}"));
            return;
        }
        let changed = {
            let mut state = lock(&self.state);
            if state.push_interval_minutes == minutes {
                false
            } else {
                state.push_interval_minutes = minutes;
                state.histograms.clear();
                true
            }
        };
        if changed {
            self.schedule_next();
        }
    }

    fn call_ended(&self, session: &CallSession) {
        if session.exception_thrown {
            return;
        }
        let mut state = lock(&self.state);
        if random_bounded(state.sampling_interval) != 0 {
            return;
        }
        let hash = session
            .transaction_code
            .wrapping_mul(31)
            .wrapping_add(java_string_hash(&session.binder_class));
        if hash.wrapping_add(state.sharding_offset) % state.sharding_modulo != 0 {
            return;
        }
        let duration = elapsed_realtime_micros().wrapping_sub(session.time_started);
        let duration = duration.min(i32::MAX as i64) as i32;
        let bucket = sample_to_bucket(&state.thresholds, duration);
        let bucket_count = state.bucket_count as usize;
        let key = LatencyKey {
            binder_class: session.binder_class.clone(),
            method_name: session.method_name.clone(),
            transaction_code: session.transaction_code,
        };
        let histogram = state
            .histograms
            .entry(key)
            .or_insert_with(|| vec![0; bucket_count]);
        histogram[bucket] = histogram[bucket].saturating_add(1);
    }

    fn push_to_statsd(&self) {
        // The Java runnable schedules again before copying and clearing its map.
        self.schedule_next();
        let (snapshot, sampling, sharding, bucket_count, first_size, scale) = {
            let mut state = lock(&self.state);
            let snapshot = std::mem::take(&mut state.histograms);
            (
                snapshot,
                state.sampling_interval as f32,
                state.sharding_modulo,
                state.bucket_count,
                state.first_bucket_size,
                state.bucket_scale_factor,
            )
        };
        let records = snapshot.into_iter().collect::<Vec<_>>();
        let abi = records
            .iter()
            .map(|(key, buckets)| LatencyHistogramAbi {
                binder_class: key.binder_class.as_ptr(),
                binder_class_length: key.binder_class.len(),
                method_name: key.method_name.as_ptr(),
                method_name_length: key.method_name.len(),
                buckets: buckets.as_ptr(),
                bucket_count: buckets.len(),
            })
            .collect::<Vec<_>>();
        if !abi.is_empty() {
            unsafe {
                native_binder_calls_stats_write_latency(
                    abi.as_ptr(),
                    abi.len(),
                    sampling,
                    sharding,
                    bucket_count,
                    first_size,
                    scale,
                );
            }
        }
    }
}

impl Drop for LatencyObserver {
    fn drop(&mut self) {
        self.handler
            .handler()
            .remove_callbacks(self.callback_token, None);
    }
}

fn make_latency_thresholds(bucket_count: i32, first_bucket_size: i32, scale: f32)
    -> Result<binder_latency_buckets::BinderLatencyBuckets, String> {
    binder_latency_buckets::BinderLatencyBuckets::new(bucket_count, first_bucket_size, scale)
        .map_err(|error| error.to_string())
}

fn sample_to_bucket(thresholds: &binder_latency_buckets::BinderLatencyBuckets, sample: i32) -> usize {
    thresholds.sample_to_bucket(sample)
}

/// Captures the installed observer at Binder's original callStarted point.
pub fn start_call(binder_class: &[u8], method_name: &[u8], transaction_code: i32, calling_uid: i32)
    -> Result<Option<CallHandle>, native_handler_runtime::CallbackFailure> {
    let observer = lock(&INSTALLED_OBSERVER).as_ref().cloned();
    let Some(observer) = observer else { return Ok(None); };
    observer.call_started(
        String::from_utf8_lossy(binder_class).into_owned(),
        String::from_utf8_lossy(method_name).into_owned(),
        transaction_code,
        calling_uid,
    )
}
