// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/job/controllers/QuotaController.java
// Copyright (C) 2018 The Android Open Source Project

//! QuotaController's original constructor registrations and phase-500 installer cache.
//! No listener is replayed by registration. Handler events retain the full UsageEvents.Event
//! owner and the same QuotaController lifetime, including a partially failed constructor.

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(target_os = "android")]
use native_framework::native_activity_manager_framework_client;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;

use crate::native_job_store::{job_status::WITHIN_QUOTA, service::{JobSchedulerService, ServiceError},
    StoredJob};
use binder::Status;
use native_activity_manager_framework_client::{RawUidObserver,
    RawUidObserverCallbacks, RawUidObserverRegistrationError};
use native_framework::native_activity_thread_runtime::{NativeApplicationContext, NativeContextAlarmManager};
use native_framework::native_arrays::stable_sort_by;
use crate::native_alarm_queue::AlarmQueue;
use native_framework::native_alarm_manager_client::OnAlarmListener;
use crate::native_appstandby_networkpolicy::{
    AppIdleStateChangeListener, NativeAppStandbyNetworkPolicyOwner,
};
use crate::native_appscheduling_thread::AppSchedulingModuleThread;
use native_framework::native_context_abi::StatusRef;
use native_device_config_read::NativeDeviceConfigProperties;
use crate::native_device_idle::{PowerAllowlistInternal, TempAllowlistChangeListener, TempAllowlistListener};
use native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions,
    ObjectToken, TypedEventDispatcher, TypedHandler};
use crate::native_usage_stats_internal_client::{UsageEvent, UsageEventListener,
    UsageEventReference, UsageEventReply, UsageStatsInternal};
use once_cell::sync::OnceCell;
use std::{collections::{BTreeMap, BTreeSet}, ffi::c_void, sync::{Arc, Mutex, Weak}};

const SYSTEM_APP_CHECK_FLAGS: i64 = 0x004c_3000;
const INSTALL_PACKAGES: &str = "android.permission.INSTALL_PACKAGES";
const PROCESS_STATE_TOP: i32 = 2;
const PROCESS_STATE_FOREGROUND_SERVICE: i32 = 4;
const MSG_UID_PROCESS_STATE_CHANGED: i32 = 3;
const MSG_PROCESS_USAGE_EVENT: i32 = 5;
const MSG_END_GRACE_PERIOD: i32 = 6;
const MSG_REACHED_QUOTA: i32 = 0;
const MSG_CLEAN_UP_SESSIONS: i32 = 1;
const MIN_QUOTA_CHECK_DELAY_MS: i64 = 60_000;
// QcConstants' constructor defaults. DeviceConfig qc_* updates still have a separate explicit
// gate; these values are only used before any JobServiceContext has created timing sessions.
const DEFAULT_ALLOWED_TIME_MS: [i64; 7] = [600_000, 600_000, 600_000, 600_000, 0, 600_000, 600_000];
const DEFAULT_JOB_LIMIT: [i32; 7] = [75, 120, 200, 48, 0, 10, 75];
const DEFAULT_SESSION_LIMIT: [i32; 7] = [75, 10, 8, 3, 0, 1, 75];
const DEFAULT_MAX_EXECUTION_TIME_MS: i64 = 4 * 60 * 60 * 1_000;
const MAX_PERIOD_MS: i64 = 24 * 60 * 60 * 1_000;
const DEFAULT_WINDOW_MS: [i64; 7] = [600_000, 7_200_000, 28_800_000,
    86_400_000, 0, 86_400_000, 600_000];
const DEFAULT_RATE_JOB_LIMIT: i32 = 20;
const DEFAULT_RATE_SESSION_LIMIT: i32 = 20;
const DEFAULT_RATE_WINDOW_MS: i64 = 60_000;
const DEFAULT_EJ_LIMIT_MS: [i64; 7] = [1_800_000, 1_800_000, 600_000,
    600_000, 0, 300_000, 3_600_000];
const DEFAULT_EJ_INSTALLER_ADDITION_MS: i64 = 1_800_000;
const DEFAULT_EJ_TOP_CHUNK_MS: i64 = 30_000;
const DEFAULT_EJ_TOP_REWARD_MS: i64 = 10_000;
const DEFAULT_EJ_INTERACTION_REWARD_MS: i64 = 15_000;
const DEFAULT_EJ_NOTIFICATION_SEEN_REWARD_MS: i64 = 0;

struct ShrinkableDebits {
    tally: i64,
    standby_bucket: i32,
}
impl ShrinkableDebits {
    fn transact(&mut self, amount: i64) -> i64 {
        let leftover = if amount < 0 && amount.wrapping_abs() > self.tally {
            self.tally.wrapping_add(amount)
        } else { 0 };
        self.tally = self.tally.wrapping_add(amount).max(0);
        leftover
    }
}

#[derive(Default)]
struct TopAppTimer {
    activities: BTreeMap<i32, UsageEvent>,
    start_elapsed: i64,
}
impl TopAppTimer {
    fn pending_reward(&self, now: i64) -> i64 {
        let elapsed = now.wrapping_sub(self.start_elapsed);
        let mut chunks = (elapsed / DEFAULT_EJ_TOP_CHUNK_MS) as i32;
        if elapsed % DEFAULT_EJ_TOP_CHUNK_MS >= 1_000 {
            chunks = chunks.wrapping_add(1);
        }
        DEFAULT_EJ_TOP_REWARD_MS.wrapping_mul(i64::from(chunks))
    }
}

enum QuotaMessage {
    ChargingUpdate,
    Usage { user: i32, event: UsageEvent },
    UidState { uid: i32, process_state: i32 },
    EndGrace { uid: i32 },
    Bucket { user: i32, package: String, bucket: i32 },
    CheckPackage { user: i32, package: String },
    ReachedQuota { user: i32, package: String },
    CleanupSessions,
}

struct TimingSession {
    start_elapsed: i64,
    end_elapsed: i64,
    bg_job_count: i32,
}

struct RegularQuotaView {
    remaining_ms: i64,
    window_duration_ms: i64,
    max_duration_ms: i64,
    jobs_in_window: i32,
    sessions_in_window: i32,
    in_quota_elapsed: i64,
}

struct RegularTimer {
    // UserPackage.of() returns one cached object identity for Handler MSG_REACHED_QUOTA.
    token: ObjectToken,
    running: BTreeMap<usize, StoredJob>,
    start_elapsed: i64,
    bg_job_count: i32,
}

#[derive(Default)]
struct RateCounts {
    job_expiration_elapsed: i64,
    jobs: i32,
    session_expiration_elapsed: i64,
    sessions: i32,
}

impl Default for RegularTimer {
    fn default() -> Self {
        Self { token: ObjectToken::new(), running: BTreeMap::new(),
            start_elapsed: 0, bg_job_count: 0 }
    }
}

struct QuotaDispatcher(Mutex<Weak<QuotaController>>);
impl TypedEventDispatcher<QuotaMessage> for QuotaDispatcher {
    fn dispatch(&self, message: QuotaMessage) {
        self.try_dispatch(message).expect("QuotaController Handler callback failed");
    }
    fn try_dispatch(&self, message: QuotaMessage) -> Result<(), CallbackFailure> {
        let owner = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade();
        owner.map_or(Ok(()), |owner| owner.dispatch(message)
            .map_err(ServiceError::into_callback_failure))
    }
}

fn package_iteration_key((user, package): &(i32, String)) -> (i32, i32) {
    let hash = package.encode_utf16().fold(0i32, |hash, unit|
        hash.wrapping_mul(31).wrapping_add(i32::from(unit)));
    (*user, hash)
}

fn package_iteration_order(left: &(i32, String), right: &(i32, String)) -> std::cmp::Ordering {
    package_iteration_key(left).cmp(&package_iteration_key(right))
}

struct QuotaState {
    enabled: bool,
    system_installers: BTreeMap<i32, BTreeSet<String>>,
    top_trackers: BTreeMap<(i32, String), TopAppTimer>,
    ej_debits: BTreeMap<(i32, String), Arc<Mutex<ShrinkableDebits>>>,
    foreground_uids: BTreeSet<i32>,
    top_uids: BTreeSet<i32>,
    top_grace_until: BTreeMap<i32, i64>,
    temp_allowlisted_uids: BTreeSet<i32>,
    temp_grace_until: BTreeMap<i32, i64>,
    standby_buckets: BTreeMap<(i32, String), i32>,
    // Regular execution timers begin when JobServiceContext starts tracking. EJ debits and
    // top trackers instead exist as soon as the original UsageEvent/query creates them.
    // ArraySet<JobStatus> uses object identity; a replacement with the same JobKey is a
    // different entry until the old status has finished and stopped tracking.
    tracked_jobs: BTreeMap<(i32, String), Vec<StoredJob>>,
    top_started_jobs: BTreeSet<usize>,
    regular_timers: BTreeMap<(i32, String), RegularTimer>,
    timing_sessions: BTreeMap<(i32, String), Vec<TimingSession>>,
    rate_counts: BTreeMap<(i32, String), RateCounts>,
    next_cleanup_elapsed: i64,
}

impl Default for QuotaState {
    fn default() -> Self {
        Self { enabled: true, system_installers: BTreeMap::new(),
            top_trackers: BTreeMap::new(), ej_debits: BTreeMap::new(),
            foreground_uids: BTreeSet::new(),
            top_uids: BTreeSet::new(), top_grace_until: BTreeMap::new(),
            temp_allowlisted_uids: BTreeSet::new(), temp_grace_until: BTreeMap::new(),
            standby_buckets: BTreeMap::new(), tracked_jobs: BTreeMap::new(),
            top_started_jobs: BTreeSet::new(), regular_timers: BTreeMap::new(),
            timing_sessions: BTreeMap::new(), rate_counts: BTreeMap::new(),
            next_cleanup_elapsed: 0 }
    }
}

pub(crate) struct QuotaController {
    service: Weak<JobSchedulerService>,
    context: NativeApplicationContext,
    handler: TypedHandler<QuotaMessage>,
    shared_handler: TypedHandler<QuotaMessage>,
    alarm_manager: Option<NativeContextAlarmManager>,
    cleanup_listener: OnceCell<OnAlarmListener>,
    _in_quota_alarm: Arc<AlarmQueue<(i32, String)>>,
    state: Mutex<QuotaState>,
}

struct StandbyListener(Arc<QuotaController>);
impl AppIdleStateChangeListener for StandbyListener {
    fn on_app_idle_state_changed(&self, package: &str, user: i32, _idle: bool,
        bucket: i32, _reason: i32) -> Result<(), CallbackFailure> {
        match self.0.shared_handler.send(QuotaMessage::Bucket {
            user, package: package.to_owned(), bucket,
        }, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn trigger_temporary_quota_bump(&self, package: &str, user: i32)
        -> Result<(), CallbackFailure> {
        self.0.temporary_quota_bump(user, package).map_err(CallbackFailure::new)
    }
}

struct AllowlistListener(Arc<QuotaController>);
impl TempAllowlistChangeListener for AllowlistListener {
    fn on_app_added(&self, uid: i32) -> Result<(), CallbackFailure> {
        self.0.temp_allowlist_changed(uid, true)
            .map_err(ServiceError::into_callback_failure)
    }
    fn on_app_removed(&self, uid: i32) -> Result<(), CallbackFailure> {
        self.0.temp_allowlist_changed(uid, false)
            .map_err(ServiceError::into_callback_failure)
    }
}

struct UidListener(Arc<QuotaController>);
impl RawUidObserverCallbacks for UidListener {
    fn on_uid_state_changed(&self, uid: i32, process_state: i32, _sequence: i64,
        _capability: i32) -> binder::Result<()> {
        match self.0.handler.send(QuotaMessage::UidState { uid, process_state },
            MessageOptions { what: MSG_UID_PROCESS_STATE_CHANGED, ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some(&error.to_string()))),
        }
    }
    fn on_uid_gone(&self, _uid: i32, _disabled: bool) -> binder::Result<()> { Ok(()) }
}

impl QuotaController {
    fn ej_debits(&self, service: &JobSchedulerService, key: &(i32, String))
        -> Result<Arc<Mutex<ShrinkableDebits>>, ServiceError> {
        if let Some(debits) = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).ej_debits.get(key).cloned() {
            return Ok(debits);
        }
        // Keep the original JobScheduler monitor, but never a Rust fields lock, over the
        // original standby query. Like SparseArrayMap.add, publish AFTER it returns.
        let bucket = service.standby_bucket_for_source(&key.1, key.0)?;
        let debits = Arc::new(Mutex::new(ShrinkableDebits { tally: 0,
            standby_bucket: bucket }));
        let replaced = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .ej_debits.insert(key.clone(), debits.clone());
        drop(replaced);
        Ok(debits)
    }

    fn remaining_ej_execution_time(&self, service: &JobSchedulerService,
        key: &(i32, String)) -> Result<i64, ServiceError> {
        let debits = self.ej_debits(service, key)?;
        let (bucket, tally) = {
            let debits = debits.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (debits.standby_bucket, debits.tally)
        };
        if bucket == 4 { return Ok(0); }
        let index = usize::try_from(bucket).map_err(|_| ServiceError::Order(
            "QuotaController negative EJ debit bucket"))?;
        let base = *DEFAULT_EJ_LIMIT_MS.get(index).ok_or(ServiceError::Order(
            "QuotaController unknown EJ debit bucket"))?;
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let addition = if state.system_installers.get(&key.0)
            .map_or(false, |packages| packages.contains(&key.1)) {
                DEFAULT_EJ_INSTALLER_ADDITION_MS
            } else { 0 };
        let now = native_system_clock_client::elapsed_realtime();
        let pending = state.top_trackers.get(key).filter(|timer| !timer.activities.is_empty())
            .map_or(0, |timer| timer.pending_reward(now));
        // EJ tracking is still explicitly rejected before any EJ Timer/session is created.
        // Thus there is no EJ session to expire or running duration to deduct in this issued
        // state. Do not substitute regular Timer/history or fabricate a persisted EJ balance.
        Ok(base.wrapping_add(addition).wrapping_sub(tally).wrapping_add(pending))
    }

    fn transact_quota(&self, debits: &Arc<Mutex<ShrinkableDebits>>, credit: i64) -> bool {
        let mut debits = debits.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let old = debits.tally;
        let _leftover = debits.transact(credit.wrapping_neg());
        // Original excess credit affects only an ACTIVE EJ Timer. None can be constructed
        // before the still-unpaired expedited tracking branch; never adjust a regular timer.
        old != debits.tally
    }

    fn grant_instant_reward(&self, key: &(i32, String), credit: i64)
        -> Result<(), ServiceError> {
        if credit == 0 { return Ok(()); }
        let service = self.service.upgrade().ok_or(ServiceError::Order(
            "QuotaController service before UsageEvent reward"))?;
        let _lock = service.job_monitor().enter();
        let now = native_system_clock_client::elapsed_realtime();
        let debits = self.ej_debits(&service, key)?;
        if self.transact_quota(&debits, credit) {
            self.update_package_constraints(&service, key, now)?;
        }
        Ok(())
    }

    fn increment_job_rate(state: &mut QuotaState, key: &(i32, String), count: i32,
        now: i64) {
        let rate = state.rate_counts.entry(key.clone()).or_default();
        if rate.job_expiration_elapsed <= now {
            rate.job_expiration_elapsed = now.wrapping_add(DEFAULT_RATE_WINDOW_MS);
            rate.jobs = 0;
        }
        rate.jobs = rate.jobs.wrapping_add(count);
    }

    fn increment_session_rate(state: &mut QuotaState, key: &(i32, String), now: i64) {
        let rate = state.rate_counts.entry(key.clone()).or_default();
        if rate.session_expiration_elapsed <= now {
            rate.session_expiration_elapsed = now.wrapping_add(DEFAULT_RATE_WINDOW_MS);
            rate.sessions = 0;
        }
        rate.sessions = rate.sessions.wrapping_add(1);
    }

    fn within_regular_quota(state: &QuotaState, key: &(i32, String), bucket: usize,
        now: i64) -> bool {
        if bucket == 4 { return false; }
        let view = Self::regular_quota_view(state, key, bucket, now);
        let rate = state.rate_counts.get(key);
        let jobs_under_rate = rate.map_or(true, |rate|
            rate.job_expiration_elapsed <= now || rate.jobs < DEFAULT_RATE_JOB_LIMIT);
        let sessions_under_rate = rate.map_or(true, |rate|
            rate.session_expiration_elapsed <= now
                || rate.sessions < DEFAULT_RATE_SESSION_LIMIT);
        view.remaining_ms > 0 && view.jobs_in_window < DEFAULT_JOB_LIMIT[bucket]
            && view.sessions_in_window < DEFAULT_SESSION_LIMIT[bucket]
            && jobs_under_rate && sessions_under_rate
    }

    fn job_within_quota(&self, service: &JobSchedulerService, job: &StoredJob,
        now: i64) -> Result<bool, ServiceError> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.enabled { return Ok(true); }
        let ui = job.info.fields().flags & (1 << 5) != 0
            && job.internal_flags & ((1 << 1) | (1 << 2)) == 0;
        if ui || state.top_started_jobs.contains(&(Arc::as_ptr(&job.runtime) as usize))
            || job.source_uid.rem_euclid(100_000) < 10_000
            || state.foreground_uids.contains(&job.source_uid) { return Ok(true); }
        drop(state);
        let effective = service.effective_standby_bucket(job)?;
        if effective == 4 { return Ok(false); }
        if service.is_battery_charging() && effective != 5 { return Ok(true); }
        let index = usize::try_from(effective).map_err(|_| ServiceError::Order(
            "QuotaController negative effective bucket before UID update"))?;
        if index >= DEFAULT_ALLOWED_TIME_MS.len() { return Err(ServiceError::Order(
            "QuotaController unknown effective bucket before UID update")); }
        let package = job.source_package.as_deref().ok_or(ServiceError::Order(
            "JobStatus source package before UID quota update"))?;
        let key = (job.source_user_id, package.to_owned());
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(Self::within_regular_quota(&state, &key, index, now))
    }

    fn regular_quota_view(state: &QuotaState, key: &(i32, String), bucket: usize,
        now: i64) -> RegularQuotaView {
        let window_start = now.wrapping_sub(DEFAULT_WINDOW_MS[bucket]);
        let max_start = now.wrapping_sub(MAX_PERIOD_MS);
        let mut window_duration = 0i64;
        let mut max_duration = 0i64;
        let mut jobs_in_window = 0i32;
        let mut sessions_in_window = 0i32;
        let mut in_quota_elapsed = 0i64;
        let allowed_into_quota = DEFAULT_ALLOWED_TIME_MS[bucket].wrapping_sub(30_000);
        let maximum_into_quota = DEFAULT_MAX_EXECUTION_TIME_MS.wrapping_sub(30_000);
        if let Some(timer) = state.regular_timers.get(key) {
            if timer.bg_job_count > 0 {
                let duration = now.wrapping_sub(timer.start_elapsed);
                window_duration = duration;
                max_duration = duration;
                jobs_in_window = timer.bg_job_count;
                if duration >= allowed_into_quota {
                    in_quota_elapsed = in_quota_elapsed.max(now
                        .wrapping_sub(allowed_into_quota)
                        .wrapping_add(DEFAULT_WINDOW_MS[bucket]));
                }
                if duration >= maximum_into_quota {
                    in_quota_elapsed = in_quota_elapsed.max(now
                        .wrapping_sub(maximum_into_quota).wrapping_add(MAX_PERIOD_MS));
                }
                if timer.bg_job_count >= DEFAULT_JOB_LIMIT[bucket] {
                    in_quota_elapsed = in_quota_elapsed.max(now
                        .wrapping_add(DEFAULT_WINDOW_MS[bucket]));
                }
            }
        }
        if let Some(events) = state.timing_sessions.get(key) {
            let mut next_start: Option<i64> = None;
            for event in events.iter().rev() {
                if event.end_elapsed > window_start {
                    let start = event.start_elapsed.max(window_start);
                    window_duration = window_duration.wrapping_add(event.end_elapsed
                        .wrapping_sub(start));
                    jobs_in_window = jobs_in_window.wrapping_add(event.bg_job_count);
                    if window_duration >= allowed_into_quota {
                        in_quota_elapsed = in_quota_elapsed.max(start
                            .wrapping_add(window_duration)
                            .wrapping_sub(allowed_into_quota)
                            .wrapping_add(DEFAULT_WINDOW_MS[bucket]));
                    }
                    if jobs_in_window >= DEFAULT_JOB_LIMIT[bucket] {
                        in_quota_elapsed = in_quota_elapsed.max(event.end_elapsed
                            .wrapping_add(DEFAULT_WINDOW_MS[bucket]));
                    }
                    if next_start.map_or(true, |start| start.wrapping_sub(event.end_elapsed)
                        > 5_000) {
                        sessions_in_window += 1;
                        if sessions_in_window >= DEFAULT_SESSION_LIMIT[bucket] {
                            in_quota_elapsed = in_quota_elapsed.max(event.end_elapsed
                                .wrapping_add(DEFAULT_WINDOW_MS[bucket]));
                        }
                    }
                }
                if event.end_elapsed > max_start {
                    let start = event.start_elapsed.max(max_start);
                    max_duration = max_duration.wrapping_add(event.end_elapsed
                        .wrapping_sub(start));
                    if max_duration >= maximum_into_quota {
                        in_quota_elapsed = in_quota_elapsed.max(start
                            .wrapping_add(max_duration)
                            .wrapping_sub(maximum_into_quota)
                            .wrapping_add(MAX_PERIOD_MS));
                    }
                } else { break; }
                next_start = Some(event.start_elapsed);
            }
        }
        RegularQuotaView { remaining_ms:
            DEFAULT_ALLOWED_TIME_MS[bucket].wrapping_sub(window_duration)
                .min(DEFAULT_MAX_EXECUTION_TIME_MS.wrapping_sub(max_duration)),
            window_duration_ms: window_duration, max_duration_ms: max_duration,
            jobs_in_window, sessions_in_window, in_quota_elapsed }
    }

    fn calculate_time_until_consumed(events: &[TimingSession], window_start: i64,
        mut dead_space: i64) -> i64 {
        let mut consumed = 0i64;
        let mut start = window_start;
        for session in events {
            if session.end_elapsed < window_start { continue; }
            if session.start_elapsed <= window_start {
                consumed = consumed.wrapping_add(session.end_elapsed
                    .wrapping_sub(window_start));
                start = session.end_elapsed;
            } else {
                let gap = session.start_elapsed.wrapping_sub(start);
                if gap > dead_space { break; }
                consumed = consumed.wrapping_add(gap).wrapping_add(session.end_elapsed
                    .wrapping_sub(session.start_elapsed));
                dead_space = dead_space.wrapping_sub(gap);
                start = session.end_elapsed;
            }
        }
        consumed.wrapping_add(dead_space)
    }

    fn time_until_quota_consumed(state: &QuotaState, key: &(i32, String),
        bucket: usize, now: i64) -> i64 {
        if bucket == 4 { return 0; }
        let Some(events) = state.timing_sessions.get(key) else {
            return if DEFAULT_WINDOW_MS[bucket] == DEFAULT_ALLOWED_TIME_MS[bucket] {
                DEFAULT_MAX_EXECUTION_TIME_MS
            } else { DEFAULT_ALLOWED_TIME_MS[bucket] };
        };
        if events.is_empty() {
            return if DEFAULT_WINDOW_MS[bucket] == DEFAULT_ALLOWED_TIME_MS[bucket] {
                DEFAULT_MAX_EXECUTION_TIME_MS
            } else { DEFAULT_ALLOWED_TIME_MS[bucket] };
        }
        let view = Self::regular_quota_view(state, key, bucket, now);
        let max_remaining = DEFAULT_MAX_EXECUTION_TIME_MS
            .wrapping_sub(view.max_duration_ms);
        let max = Self::calculate_time_until_consumed(events,
            now.wrapping_sub(MAX_PERIOD_MS), max_remaining);
        if DEFAULT_WINDOW_MS[bucket] == DEFAULT_ALLOWED_TIME_MS[bucket] { return max; }
        let window = Self::calculate_time_until_consumed(events,
            now.wrapping_sub(DEFAULT_WINDOW_MS[bucket]),
            DEFAULT_ALLOWED_TIME_MS[bucket].wrapping_sub(view.window_duration_ms));
        max.min(window)
    }
    pub(crate) fn process_constant(&self, _properties: &NativeDeviceConfigProperties,
        key: &str) -> Result<(), ServiceError> {
        if key.starts_with("qc_") {
            return Err(ServiceError::Incomplete(
                "QuotaController QcConstants update and tracked-job reevaluation"));
        }
        Ok(())
    }

    /// The original non-expedited query uses the package's live Timer and completed sessions,
    /// including a prior session that can phase out while this job is running.
    pub(crate) fn max_job_execution_time_ms(&self, job: &StoredJob)
        -> Result<i64, ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Order(
            "QuotaController JobSchedulerService before execution-time query"))?;
        let fields = job.info.fields();
        let runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order("JobStatus runtime before Quota max"))?
            .clone();
        if fields.flags & (1 << 4) != 0
            && runtime.expedited_quota_approved && runtime.expedited_tare_approved {
            return Err(ServiceError::Incomplete(
                "QuotaController expedited runtime and EJ timed history"));
        }
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let foreground = job.source_uid.rem_euclid(100_000) < 10_000
            || state.foreground_uids.contains(&job.source_uid);
        let top = state.top_uids.contains(&job.source_uid)
            || state.top_started_jobs.contains(&(Arc::as_ptr(&job.runtime) as usize));
        drop(state);
        if service.is_battery_charging() || foreground || top {
            return Ok(service.runtime_free_quota_max_limit_ms());
        }
        let package = job.source_package.as_deref().ok_or(ServiceError::Order(
            "JobStatus source package before Quota runtime"))?;
        let bucket = service.standby_bucket_for_source(package, job.source_user_id)?;
        if bucket == 4 { return Ok(0); }
        let index = usize::try_from(bucket).map_err(|_| ServiceError::Order(
            "JobStatus invalid standby bucket before Quota runtime"))?;
        if index >= DEFAULT_ALLOWED_TIME_MS.len() {
            return Err(ServiceError::Order("JobStatus invalid standby bucket before Quota runtime"));
        }
        let key = (job.source_user_id, package.to_owned());
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(Self::time_until_quota_consumed(&state, &key, index,
            native_system_clock_client::elapsed_realtime()))
    }

    /// Constructor side effects retain registration order: AlarmQueue, AppStandby, UsageStats,
    /// PowerAllowlist, then two distinct AMS UID observers. A RemoteException in either AMS
    /// registration is caught by the one Java try/catch; all earlier registrations stay live.
    pub(crate) fn new(service: &Arc<JobSchedulerService>, context: NativeApplicationContext,
        app_thread: &AppSchedulingModuleThread) -> Result<Arc<Self>, ServiceError> {
        let queue = app_thread.queue().ok_or(ServiceError::Incomplete(
            "QuotaController AppSchedulingModuleThread Looper"))?;
        let dispatcher = Arc::new(QuotaDispatcher(Mutex::new(Weak::new())));
        let handler = queue.create_handler(false, false).typed(dispatcher.clone());
        let shared_handler = AppSchedulingModuleThread::get_handler()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?
            .ok_or(ServiceError::Incomplete("AppSchedulingModuleThread shared Handler"))?
            .typed(dispatcher.clone());
        let alarm_manager = context.alarm_manager().map_err(ServiceError::QuotaBinder)?;
        let in_quota_alarm = Arc::new(AlarmQueue::new(context.clone(), queue,
            "*job.quota_check*".to_owned(), "In quota".to_owned(), false,
            MIN_QUOTA_CHECK_DELAY_MS)
            .map_err(|error| ServiceError::Quota(error.to_string()))?);
        let owner = Arc::new(Self { service: Arc::downgrade(service), context, handler,
            shared_handler, alarm_manager, cleanup_listener: OnceCell::new(),
            _in_quota_alarm: in_quota_alarm,
            state: Mutex::new(QuotaState::default()) });
        *dispatcher.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Arc::downgrade(&owner);
        let _ = owner.cleanup_listener.set(OnAlarmListener::for_owner(&owner, |owner| {
            match owner.handler.send(QuotaMessage::CleanupSessions,
                MessageOptions { what: MSG_CLEAN_UP_SESSIONS, ..Default::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
                Err(error) => Err(CallbackFailure::new(error)),
            }
        }));
        let weak = Arc::downgrade(&owner);
        owner._in_quota_alarm.set_expiry_callback(Arc::new(move |keys| {
            if let Some(owner) = weak.upgrade() {
                for (user, package) in keys {
                    match owner.handler.send(QuotaMessage::CheckPackage { user, package },
                        MessageOptions { what: 2, ..Default::default() }) {
                        Ok(()) | Err(HandlerError::QueueClosed) => (),
                        Err(HandlerError::CallbackFailed(error)) => return Err(error),
                        Err(error) => return Err(CallbackFailure::new(error)),
                    }
                }
            }
            Ok(())
        })).map_err(|error| ServiceError::Quota(error.to_string()))?;

        let app_standby = NativeAppStandbyNetworkPolicyOwner::get().ok_or(ServiceError::Incomplete(
            "QuotaController AppStandbyInternal LocalService"))?;
        app_standby.add_listener(Arc::new(StandbyListener(owner.clone())));
        let usage = UsageStatsInternal::get().ok_or(ServiceError::Incomplete(
            "QuotaController UsageStatsManagerInternal LocalService"))?;
        usage.register_listener(&UsageEventListener {
            identity: Arc::as_ptr(&owner) as usize,
            identity_hash: ((Arc::as_ptr(&owner) as usize >> 3) & 0x7fff_ffff) as i32,
            context: Arc::as_ptr(&owner).cast_mut().cast(),
            invoke: usage_event, retain: retain_usage, release: release_usage,
        });
        let power_allowlist = PowerAllowlistInternal::get().ok_or(ServiceError::Incomplete(
            "QuotaController PowerAllowlistInternal LocalService"))?;
        let listener: TempAllowlistListener = Arc::new(AllowlistListener(owner.clone()));
        power_allowlist.register_temp_allowlist_change_listener(&listener)
            .map_err(ServiceError::QuotaBinder)?;

        for cutpoint in [PROCESS_STATE_FOREGROUND_SERVICE, PROCESS_STATE_TOP] {
            let observer = RawUidObserver::new(Arc::new(UidListener(owner.clone())));
            match observer.register(1, cutpoint, None) {
                Ok(()) => {},
                Err(RawUidObserverRegistrationError::Transaction(status))
                    if status.local_exception().is_none()
                        && status.is_remote_transport_failure() => break,
                Err(error) => return Err(ServiceError::Quota(error.to_string())),
            }
        }
        Ok(owner)
    }

    /// phase500 onSystemServicesReady runs under the service mLock, enumerates user 0 with
    /// original flags and iterates PackageInfo in reverse order before each permission check.
    pub(crate) fn on_system_services_ready(&self) -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Incomplete(
            "QuotaController JobSchedulerService lifetime"))?;
        let _lock = service.job_monitor().enter();
        let manager = self.context.package_manager().map_err(ServiceError::Package)?
            .ok_or(ServiceError::Incomplete("QuotaController Context PackageManager"))?;
        let packages = manager.installed_package_permissions_as_user(SYSTEM_APP_CHECK_FLAGS, 0)
            .map_err(ServiceError::Package)?;
        for package in packages.into_iter().rev() {
            let requested = package.requestedPermissions.as_ref().map_or(false, |permissions|
                permissions.iter().any(|permission|
                    permission.as_deref() == Some(INSTALL_PACKAGES)));
            if !requested || !package.hasApplicationInfo { continue; }
            let granted = self.context.check_permission(Some(INSTALL_PACKAGES), -1,
                package.applicationUid).map_err(ServiceError::Package)? == 0;
            if granted {
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .system_installers.entry(package.applicationUid / 100_000)
                    .or_default().insert(package.packageName);
            }
        }
        Ok(())
    }

    /// ConstantsObserver calls every controller after the same TARE mode snapshot update.
    /// Mode changes with tracked jobs still require the original per-package reevaluation.
    pub(crate) fn on_constants_updated(&self, use_tare_policy: bool)
        -> Result<(), ServiceError> {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let enabled = !use_tare_policy;
        if state.enabled == enabled { return Ok(()); }
        state.enabled = enabled;
        if !state.tracked_jobs.values().any(|jobs| !jobs.is_empty()) { Ok(()) }
        else { Err(ServiceError::Incomplete(
            "QuotaController mode switch tracked JobStatus reevaluation")) }
    }

    /// Initial phase-600 tracking consumes the same restored JobStatus. Usage-event ledgers
    /// already exist independently of jobs; execution sessions start only in JobServiceContext.
    pub(crate) fn track_job(&self, job: &StoredJob) -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Incomplete(
            "QuotaController JobSchedulerService lifetime"))?;
        let package = job.source_package.as_deref().ok_or(ServiceError::Order(
            "JobStatus source package before QuotaController"))?;
        let key = (job.source_user_id, package.to_owned());
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let jobs = state.tracked_jobs.entry(key).or_default();
            if !jobs.iter().any(|tracked| Arc::ptr_eq(&tracked.runtime, &job.runtime)) {
                jobs.push(job.clone());
            }
        }
        {
            let mut runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            runtime.as_mut().ok_or(ServiceError::Order(
                "JobStatus runtime before QuotaController"))?.tracking_controllers |= 1 << 6;
        }
        let fields = job.info.fields();
        let (enabled, foreground) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // isUidInForeground returns true for every core appId even without an AMS
            // UID-state callback. This matters for the five restored UID-1000 jobs.
            (state.enabled, job.source_uid.rem_euclid(100_000) < 10_000
                || state.foreground_uids.contains(&job.source_uid))
        };
        let effective_bucket = if enabled {
            service.effective_standby_bucket(job)?
        } else { job.standby_bucket() };
        if fields.flags & (1 << 4) != 0 {
            return Err(ServiceError::Incomplete(
                "QuotaController restored expedited-job EJ debits and approval"));
        }
        let bucket = usize::try_from(effective_bucket).map_err(|_| ServiceError::Order(
            "JobStatus negative effective standby bucket"))?;
        if bucket >= DEFAULT_ALLOWED_TIME_MS.len() {
            return Err(ServiceError::Order("JobStatus unknown effective standby bucket"));
        }
        let within = !enabled || (fields.flags & (1 << 5) != 0
            && job.internal_flags & ((1 << 1) | (1 << 2)) == 0)
            || foreground || (effective_bucket != 4
                && (service.is_battery_charging() && effective_bucket != 5
                    || {
                        let state = self.state.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        Self::within_regular_quota(&state,
                            &(job.source_user_id, package.to_owned()), bucket,
                            native_system_clock_client::elapsed_realtime())
                    }));
        let now = native_system_clock_client::elapsed_realtime();
        if !within {
            let mut runtime = job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let runtime = runtime.as_mut().ok_or(ServiceError::Order(
                "JobStatus runtime before standby deferral"))?;
            if runtime.when_standby_deferred == 0 { runtime.when_standby_deferred = now; }
        }
        service.set_job_constraint(job, WITHIN_QUOTA, now, within)?;
        if !within {
            self.maybe_schedule_start_alarm(&(job.source_user_id, package.to_owned()),
                bucket, now)?;
        }
        Ok(())
    }

    pub(crate) fn stop_job(&self, job: &StoredJob) -> Result<(), ServiceError> {
        let tracked = {
            let mut runtime = job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let runtime = runtime.as_mut().ok_or(ServiceError::Order(
                "JobStatus runtime before QuotaController stop"))?;
            let tracked = runtime.tracking_controllers & (1 << 6) != 0;
            runtime.tracking_controllers &= !(1 << 6);
            tracked
        };
        if !tracked { return Ok(()); }
        self.unprepare_from_execution(job)?;
        if let Some(package) = job.source_package.as_deref() {
            let key = (job.source_user_id, package.to_owned());
            let last = {
                let mut state = self.state.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.tracked_jobs.get_mut(&key).map_or(false, |jobs| {
                    let removed = jobs.iter().position(|tracked|
                        Arc::ptr_eq(&tracked.runtime, &job.runtime))
                        .map(|index| jobs.remove(index)).is_some();
                    removed && jobs.is_empty()
                })
            };
            if last { self._in_quota_alarm.remove_alarm_for_key(&key); }
        }
        Ok(())
    }

    /// Timer.startTrackingJobLocked runs from the controller prepare pass before JSC binds.
    /// The timer retains the same JobStatus identity even while quota is free; only its active
    /// session and cutoff message are conditional on charging and UID foreground state.
    pub(crate) fn prepare_for_execution(&self, job: &StoredJob)
        -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Order(
            "QuotaController service before Timer prepare"))?;
        let package = job.source_package.as_deref().ok_or(ServiceError::Order(
            "JobStatus source package before Quota Timer"))?;
        let key = (job.source_user_id, package.to_owned());
        let identity = Arc::as_ptr(&job.runtime) as usize;
        let user_initiated = {
            let runtime = job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let runtime = runtime.as_ref().ok_or(ServiceError::Order(
                "JobStatus runtime before Quota Timer"))?;
            job.info.fields().flags & (1 << 5) != 0
                && runtime.internal_flags & ((1 << 1) | (1 << 2)) == 0
        };
        let real_bucket = service.standby_bucket_for_source(package, job.source_user_id)?;
        let quota_free = service.is_battery_charging() && real_bucket != 5;
        let (top, foreground) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.top_uids.contains(&job.source_uid),
                state.foreground_uids.contains(&job.source_uid))
        };
        if top {
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .top_started_jobs.insert(identity);
            return Ok(());
        }
        if user_initiated { return Ok(()); }
        let now = native_system_clock_client::elapsed_realtime();
        let mut cutoff = None;
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let (inserted_and_counted, first_active) = {
                let timer = state.regular_timers.entry(key.clone()).or_default();
                if timer.running.insert(identity, job.clone()).is_some()
                    || quota_free || foreground { (false, false) }
                else {
                    timer.bg_job_count += 1;
                    if timer.running.len() == 1 {
                        timer.start_elapsed = now;
                        (true, true)
                    } else { (true, false) }
                }
            };
            if inserted_and_counted {
                Self::increment_job_rate(&mut state, &key, 1, now);
            }
            if first_active {
                let index = usize::try_from(real_bucket).map_err(|_| ServiceError::Order(
                    "JobStatus invalid real standby bucket before Quota Timer"))?;
                let limit = Self::time_until_quota_consumed(&state, &key, index, now);
                let token = state.regular_timers.get(&key).expect("inserted Timer").token;
                cutoff = Some((token, limit));
            }
        }
        if let Some((token, limit)) = cutoff {
            let options = MessageOptions { what: MSG_REACHED_QUOTA,
                object_token: Some(token), ..Default::default() };
            match self.handler.send_delayed(QuotaMessage::ReachedQuota {
                user: key.0, package: key.1,
            }, limit.max(0) as u64, options) {
                Ok(()) | Err(HandlerError::QueueClosed) => {},
                Err(error) => return Err(ServiceError::Dispatch(error.to_string())),
            }
        }
        Ok(())
    }

    /// Timer.stopTrackingJob and the original unprepareFromExecutionLocked share this call;
    /// the last active job records one TimingSession before its cutoff is removed.
    pub(crate) fn unprepare_from_execution(&self, job: &StoredJob)
        -> Result<(), ServiceError> {
        let identity = Arc::as_ptr(&job.runtime) as usize;
        let package = job.source_package.as_deref().ok_or(ServiceError::Order(
            "JobStatus source package before Quota Timer stop"))?;
        let key = (job.source_user_id, package.to_owned());
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.top_started_jobs.remove(&identity) { return Ok(()); }
            if !state.regular_timers.get(&key).map_or(false, |timer|
                timer.running.contains_key(&identity)) { return Ok(()); }
        }
        let service = self.service.upgrade().ok_or(ServiceError::Order(
            "QuotaController service before Timer stop"))?;
        let now = native_system_clock_client::elapsed_realtime();
        let bucket = service.standby_bucket_for_source(package, job.source_user_id)?;
        let quota_free = service.is_battery_charging() && bucket != 5;
        let mut ended = None;
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(timer) = state.regular_timers.get_mut(&key) {
                if timer.running.remove(&identity).is_some() && timer.running.is_empty()
                    && !quota_free && timer.bg_job_count > 0 {
                    ended = Some((timer.token, TimingSession {
                        start_elapsed: timer.start_elapsed, end_elapsed: now,
                        bg_job_count: timer.bg_job_count,
                    }));
                }
            }
            if let Some((_, session)) = &ended {
                state.timing_sessions.entry(key.clone()).or_default().push(TimingSession {
                    start_elapsed: session.start_elapsed,
                    end_elapsed: session.end_elapsed,
                    bg_job_count: session.bg_job_count,
                });
            }
        }
        if let Some((token, _)) = ended {
            // saveTimingSession's cleanup alarm precedes Timer.emitSession resetting its
            // active debit, cancelling the cutoff, and incrementing session rate count.
            self.maybe_schedule_cleanup_alarm()?;
            if let Some(timer) = self.state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .regular_timers.get_mut(&key) { timer.bg_job_count = 0; }
            self.handler.handler().remove_messages_with_token(MSG_REACHED_QUOTA,
                Some(token)).map_err(|error| ServiceError::Dispatch(error.to_string()))?;
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            Self::increment_session_rate(&mut state, &key, now);
        }
        Ok(())
    }

    /// saveTimingSession schedules the one original ELAPSED_REALTIME cleanup alarm after the
    /// first event. The listener itself posts a second turn to QcHandler; ListenerWrapper's
    /// completion therefore does not wait for stale sessions to be removed.
    fn maybe_schedule_cleanup_alarm(&self) -> Result<(), ServiceError> {
        let now = native_system_clock_client::elapsed_realtime();
        let next = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.next_cleanup_elapsed > now { return Ok(()); }
            let earliest = state.timing_sessions.values().filter_map(|events|
                events.first().map(|event| event.end_elapsed)).min();
            let Some(earliest) = earliest else { return Ok(()); };
            let mut next = earliest.wrapping_add(MAX_PERIOD_MS);
            if next.wrapping_sub(state.next_cleanup_elapsed) <= 600_000 {
                next = state.next_cleanup_elapsed.wrapping_add(600_000);
            }
            state.next_cleanup_elapsed = next;
            next
        };
        self.alarm_manager.as_ref().ok_or(ServiceError::Incomplete(
            "QuotaController Context AlarmManager before session cleanup"))?
            .set_listener_legacy(3, next, Some("*job.cleanup*"),
                self.cleanup_listener.get().expect("Quota cleanup listener set in constructor"),
                Some(self.handler.handler()))
            .map_err(ServiceError::QuotaBinder)
    }

    fn delete_obsolete_sessions(&self) {
        let cutoff = native_system_clock_client::elapsed_realtime()
            .wrapping_sub(MAX_PERIOD_MS);
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for events in state.timing_sessions.values_mut() {
            events.retain(|event| event.end_elapsed > cutoff);
        }
    }

    fn maybe_schedule_start_alarm(&self, key: &(i32, String), bucket: usize,
        now: i64) -> Result<(), ServiceError> {
        if bucket == 4 { return Ok(()); }
        let (tracked, in_regular_quota, in_quota_elapsed) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let tracked = state.tracked_jobs.get(key).map_or(false, |jobs| !jobs.is_empty());
            let in_regular = Self::within_regular_quota(&state, key, bucket, now);
            let view = Self::regular_quota_view(&state, key, bucket, now);
            let mut in_quota = view.in_quota_elapsed;
            if let Some(rate) = state.rate_counts.get(key) {
                if rate.job_expiration_elapsed > now && rate.jobs >= DEFAULT_RATE_JOB_LIMIT
                    && view.jobs_in_window < DEFAULT_JOB_LIMIT[bucket] {
                    in_quota = in_quota.max(rate.job_expiration_elapsed);
                }
                if rate.session_expiration_elapsed > now
                    && rate.sessions >= DEFAULT_RATE_SESSION_LIMIT
                    && view.sessions_in_window < DEFAULT_SESSION_LIMIT[bucket] {
                    in_quota = in_quota.max(rate.session_expiration_elapsed);
                }
            }
            (tracked, in_regular, in_quota)
        };
        if !tracked {
            self._in_quota_alarm.remove_alarm_for_key(key);
            return Ok(());
        }
        let service = self.service.upgrade().ok_or(ServiceError::Order(
            "QuotaController service before in-quota alarm balance query"))?;
        let remaining_ej = self.remaining_ej_execution_time(&service, key)?;
        if in_regular_quota && remaining_ej > 0 {
            self._in_quota_alarm.remove_alarm_for_key(key);
            return match self.handler.send(QuotaMessage::CheckPackage {
                user: key.0, package: key.1.clone(),
            }, MessageOptions { what: 2, ..Default::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
                Err(error) => Err(ServiceError::Dispatch(error.to_string())),
            };
        }
        // No EJ Timer or completed EJ session is issued while expedited tracking is gated.
        // Match the original no-session inconsistency branch, not a fabricated replenishment.
        if in_regular_quota && remaining_ej <= 0 {
            let _ = native_log_wtf::wtf_message(native_log_wtf::SYSTEM,
                "JobScheduler.Quota", &format!("<{}>{} has 0 EJ quota without running anything",
                    key.0, key.1));
            return Ok(());
        }
        let alarm_elapsed = if in_quota_elapsed <= now {
            let _ = native_log_wtf::wtf_message(native_log_wtf::SYSTEM,
                "JobScheduler.Quota", "Calculated in-quota time already elapsed");
            now.wrapping_add(300_000)
        } else { in_quota_elapsed };
        self._in_quota_alarm.add_alarm(key.clone(), alarm_elapsed)
            .map_err(|error| ServiceError::Quota(error.to_string()))
    }

    fn update_package_constraints(&self, service: &Arc<JobSchedulerService>,
        key: &(i32, String), now: i64) -> Result<(), ServiceError> {
        service.on_controller_jobs_changed(
            self.collect_package_constraints(service, key, now)?)
    }

    fn collect_package_constraints(&self, service: &Arc<JobSchedulerService>,
        key: &(i32, String), now: i64) -> Result<Vec<StoredJob>, ServiceError> {
        let jobs = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .tracked_jobs.get(key).cloned().unwrap_or_default();
        if jobs.is_empty() { return Ok(Vec::new()); }
        let real_bucket = jobs[0].standby_bucket();
        let real_index = usize::try_from(real_bucket).map_err(|_| ServiceError::Order(
            "QuotaController real standby bucket before package update"))?;
        if real_index >= DEFAULT_ALLOWED_TIME_MS.len() { return Err(ServiceError::Order(
            "QuotaController unknown standby bucket before package update")); }
        let charging = service.is_battery_charging();
        let real_in_quota = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            !state.enabled || real_bucket != 4 && (charging && real_bucket != 5
                || Self::within_regular_quota(&state, key, real_index, now))
        };
        let mut changed = Vec::new();
        for job in jobs.iter().rev() {
            if job.info.fields().flags & (1 << 4) != 0 {
                return Err(ServiceError::Incomplete(
                    "QuotaController expedited package update and EJ approval"));
            }
            let top_started = self.state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .top_started_jobs.contains(&(Arc::as_ptr(&job.runtime) as usize));
            let within = if top_started { true }
                else if real_bucket != 0 && real_bucket != 6
                    && real_bucket == service.effective_standby_bucket(job)? {
                    real_in_quota
                } else {
                    self.job_within_quota(service, job, now)?
                };
            if !within {
                let mut runtime = job.runtime.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let runtime = runtime.as_mut().ok_or(ServiceError::Order(
                    "JobStatus runtime before quota standby deferral"))?;
                if runtime.when_standby_deferred == 0 { runtime.when_standby_deferred = now; }
            }
            if service.set_job_constraint(job, WITHIN_QUOTA, now, within)? {
                changed.push(job.clone());
            }
        }
        if !real_in_quota { self.maybe_schedule_start_alarm(key, real_index, now)?; }
        else { self._in_quota_alarm.remove_alarm_for_key(key); }
        Ok(changed)
    }

    /// BatteryStateTracker calls this synchronously during its reverse controller pass.
    /// Regular Timers change first; the all-package constraint pass is posted to the shared
    /// AppScheduling Handler, exactly as QuotaController's original charging callback does.
    pub(crate) fn on_battery_state_changed(&self,
        service: &Arc<JobSchedulerService>) -> Result<(), ServiceError> {
        let now = native_system_clock_client::elapsed_realtime();
        let charging = service.is_battery_charging();
        let mut keys = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .regular_timers.keys().cloned().collect::<Vec<_>>();
        stable_sort_by(&mut keys, package_iteration_order);
        for key in keys {
            if service.standby_bucket_for_source(&key.1, key.0)? != 5 {
                self.regular_timer_state_changed(service, &key, now, charging)?;
            }
        }
        match self.shared_handler.send(QuotaMessage::ChargingUpdate,
            MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(ServiceError::Dispatch(error.to_string())),
        }
    }

    fn maybe_update_all_constraints(&self,
        service: &Arc<JobSchedulerService>) -> Result<(), ServiceError> {
        let now = native_system_clock_client::elapsed_realtime();
        let mut keys = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .tracked_jobs.keys().cloned().collect::<Vec<_>>();
        // SparseArrayMap visits user IDs numerically, then each ArrayMap's signed String hash.
        stable_sort_by(&mut keys, package_iteration_order);
        let mut changed = Vec::new();
        for key in keys {
            for job in self.collect_package_constraints(service, &key, now)? {
                if !changed.iter().any(|existing: &StoredJob|
                    Arc::ptr_eq(&existing.runtime, &job.runtime)) {
                    changed.push(job);
                }
            }
        }
        service.on_controller_jobs_changed(changed)
    }

    /// UidConstraintUpdater visits the source-UID JobSet and schedules per-package alarms
    /// before returning the changed identities to StateChangedListener.
    fn maybe_update_constraints_for_uid(&self, service: &Arc<JobSchedulerService>, uid: i32,
        now: i64) -> Result<(), ServiceError> {
        let mut changed = Vec::new();
        let mut alarms: Vec<((i32, String), usize)> = Vec::new();
        for job in service.jobs_for_source_uid(uid)? {
            if job.info.fields().flags & (1 << 4) != 0 {
                return Err(ServiceError::Incomplete(
                    "QuotaController UID update expedited-job debit and approval"));
            }
            let within = self.job_within_quota(service, &job, now)?;
            if service.set_job_constraint(&job, WITHIN_QUOTA, now, within)? {
                changed.push(job.clone());
            }
            let package = job.source_package.as_deref().ok_or(ServiceError::Order(
                "JobStatus source package before UID quota update"))?;
            let bucket = usize::try_from(job.standby_bucket()).map_err(|_|
                ServiceError::Order("QuotaController negative real bucket on UID update"))?;
            if bucket >= DEFAULT_ALLOWED_TIME_MS.len() { return Err(ServiceError::Order(
                "QuotaController unknown real bucket on UID update")); }
            if let Some((_, existing_bucket)) = alarms.iter_mut()
                .find(|((user, name), _)| *user == job.source_user_id && name == package) {
                *existing_bucket = bucket;
            } else {
                alarms.push(((job.source_user_id, package.to_owned()), bucket));
            }
        }
        // SparseArrayMap visits users numerically, then packages by signed Java
        // String hash, preserving first insertion order on collisions.
        stable_sort_by(&mut alarms, |(left, _), (right, _)| package_iteration_order(left, right));
        for (key, bucket) in alarms { self.maybe_schedule_start_alarm(&key, bucket, now)?; }
        service.on_controller_jobs_changed(changed)
    }

    fn dispatch(&self, message: QuotaMessage) -> Result<(), ServiceError> {
        let message = match message {
            // Unlike the other selected Handler arms, UsageEvent takes mLock only inside
            // its original TopApp/instant cases. Zero reward returns before taking it.
            QuotaMessage::Usage { user, event } => return self.usage_event(user, event),
            message => message,
        };
        let service = self.service.upgrade().ok_or(ServiceError::Order(
            "QuotaController JobSchedulerService before Handler message"))?;
        let _lock = service.job_monitor().enter();
        match message {
            QuotaMessage::ChargingUpdate => self.maybe_update_all_constraints(&service),
            QuotaMessage::Usage { .. } => unreachable!("UsageEvent dispatched before mLock"),
            QuotaMessage::CleanupSessions => {
                self.delete_obsolete_sessions();
                self.maybe_schedule_cleanup_alarm()
            },
            QuotaMessage::UidState { uid, process_state } =>
                self.uid_state_changed(uid, process_state),
            QuotaMessage::EndGrace { uid } => self.end_grace(uid),
            QuotaMessage::Bucket { user, package, bucket } =>
                self.standby_bucket_changed(user, package, bucket),
            QuotaMessage::CheckPackage { user, package } => {
                self.update_package_constraints(&service, &(user, package),
                    native_system_clock_client::elapsed_realtime())
            },
            QuotaMessage::ReachedQuota { user, package } => {
                let key = (user, package);
                let real_bucket = service.standby_bucket_for_source(&key.1, key.0)?;
                let bucket = usize::try_from(real_bucket).map_err(|_| ServiceError::Order(
                    "QuotaController real bucket before cutoff message"))?;
                if bucket >= DEFAULT_ALLOWED_TIME_MS.len() { return Err(ServiceError::Order(
                    "QuotaController unknown real bucket before cutoff message")); }
                let now = native_system_clock_client::elapsed_realtime();
                let (remaining, token) = {
                    let state = self.state.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let remaining = if bucket == 4 { 0 } else {
                        Self::regular_quota_view(&state, &key, bucket, now).remaining_ms
                    };
                    (remaining, state.regular_timers.get(&key).map(|timer| timer.token))
                };
                if remaining <= 50 { self.update_package_constraints(&service, &key, now) }
                else {
                    let token = token.ok_or(ServiceError::Order(
                        "QuotaController cutoff message without Timer"))?;
                    let delay = Self::time_until_quota_consumed(
                        &self.state.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner),
                        &key, bucket, now).max(0) as u64;
                    match self.handler.send_delayed(QuotaMessage::ReachedQuota {
                        user: key.0, package: key.1,
                    }, delay, MessageOptions { what: MSG_REACHED_QUOTA,
                        object_token: Some(token), ..Default::default() }) {
                        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
                        Err(error) => Err(ServiceError::Dispatch(error.to_string())),
                    }
                }
            },
        }
    }

    fn usage_event(&self, user: i32, event: UsageEvent) -> Result<(), ServiceError> {
        let package = event.package();
        let key = (user, package);
        match event.event_type() {
            1 | 2 | 23 | 24 => {
                let service = self.service.upgrade().ok_or(ServiceError::Order(
                    "QuotaController service before TopApp UsageEvent"))?;
                let _lock = service.job_monitor().enter();
                // TopAppTimer is created even for unmatched stops and remains after the last
                // activity leaves. Its time base is H's elapsed clock, NOT event.timestamp.
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .top_trackers.entry(key.clone()).or_default();
                let now = native_system_clock_client::elapsed_realtime();
                let (reward, retired_event) = {
                    let mut state = self.state.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let timer = state.top_trackers.get_mut(&key)
                        .expect("TopAppTimer constructed under mLock");
                    if event.event_type() == 1 {
                        if timer.activities.is_empty() { timer.start_elapsed = now; }
                        (None, timer.activities.insert(event.instance_id(), event))
                    } else {
                        let retired = timer.activities.remove(&event.instance_id());
                        let reward = (retired.is_some() && timer.activities.is_empty())
                            .then(|| timer.pending_reward(now));
                        (reward, retired)
                    }
                };
                // Preserve the original removed Event through processing, but never invoke
                // its final release with the extra Rust fields mutex held.
                if let Some(credit) = reward {
                    let debits = self.ej_debits(&service, &key)?;
                    if self.transact_quota(&debits, credit) {
                        self.update_package_constraints(&service, &key, now)?;
                    }
                }
                drop(retired_event);
            },
            7 | 9 | 12 => self.grant_instant_reward(&key, DEFAULT_EJ_INTERACTION_REWARD_MS)?,
            10 => self.grant_instant_reward(&key, DEFAULT_EJ_NOTIFICATION_SEEN_REWARD_MS)?,
            _ => {},
        }
        Ok(())
    }

    fn uid_state_changed(&self, uid: i32, process_state: i32)
        -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Order(
            "QuotaController service before UID state callback"))?;
        let now = native_system_clock_client::elapsed_realtime();
        let (reprocess, is_quota_free, end_top_grace, has_user_timers) = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut end_top_grace = false;
            let (reprocess, is_quota_free) = if process_state <= PROCESS_STATE_TOP {
                state.top_uids.insert(uid);
                state.top_grace_until.remove(&uid);
                // TOP from an already-foreground UID changes the TOP cache but does not
                // reprocess timers or jobs in the original Handler.
                let reprocess = state.foreground_uids.insert(uid);
                (reprocess, true)
            } else {
                if state.top_uids.remove(&uid) {
                    state.top_grace_until.insert(uid, now.wrapping_add(60_000));
                    end_top_grace = true;
                }
                if process_state <= PROCESS_STATE_FOREGROUND_SERVICE {
                    (state.foreground_uids.insert(uid), true)
                } else {
                    state.foreground_uids.remove(&uid);
                    (true, false)
                }
            };
            (reprocess, is_quota_free, end_top_grace,
                state.regular_timers.keys().any(|(user, _)| *user == uid.div_euclid(100_000)))
        };
        if end_top_grace {
            self.handler.send_delayed(QuotaMessage::EndGrace { uid }, 60_000,
                MessageOptions { what: MSG_END_GRACE_PERIOD, ..Default::default() })
                .map_err(|error| ServiceError::Dispatch(error.to_string()))?;
        }
        if !reprocess { return Ok(()); }
        // Query AppGlobals' direct IPackageManager only if either Timer map has this user.
        // A restored JobSet without running Timers must not trigger a speculative query.
        if has_user_timers {
            if let Some(packages) = service.packages_for_uid_locked(uid)? {
                for package in packages.iter().rev() {
                    let key = (uid.div_euclid(100_000), package.clone());
                    self.regular_timer_state_changed(&service, &key, now, is_quota_free)?;
                }
            }
        }
        self.maybe_update_constraints_for_uid(&service, uid, now)
    }

    fn regular_timer_state_changed(&self, service: &JobSchedulerService,
        key: &(i32, String), now: i64, is_quota_free: bool) -> Result<(), ServiceError> {
        let active = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .regular_timers.get(key).map_or(false, |timer| timer.bg_job_count > 0);
        if is_quota_free {
            if !active { return Ok(()); }
            let (token, session) = {
                let mut state = self.state.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let timer = state.regular_timers.get(key).ok_or(ServiceError::Order(
                    "QuotaController UID Timer disappeared under mLock"))?;
                let session = TimingSession { start_elapsed: timer.start_elapsed,
                    end_elapsed: now, bg_job_count: timer.bg_job_count };
                let token = timer.token;
                state.timing_sessions.entry(key.clone()).or_default().push(TimingSession {
                    start_elapsed: session.start_elapsed, end_elapsed: session.end_elapsed,
                    bg_job_count: session.bg_job_count,
                });
                (token, session)
            };
            // saveTimingSession precedes the Timer reset/cancel/count even if AlarmManager
            // subsequently fails; mLock still protects this original partial-state prefix.
            self.maybe_schedule_cleanup_alarm()?;
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(timer) = state.regular_timers.get_mut(key) { timer.bg_job_count = 0; }
            drop(state);
            self.handler.handler().remove_messages_with_token(MSG_REACHED_QUOTA, Some(token))
                .map_err(|error| ServiceError::Dispatch(error.to_string()))?;
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            Self::increment_session_rate(&mut state, key, session.end_elapsed);
            return Ok(());
        }
        if active { return Ok(()); }
        let bucket = service.standby_bucket_for_source(&key.1, key.0)?;
        if service.is_battery_charging() && bucket != 5 { return Ok(()); }
        let cutoff = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let foreground = state.regular_timers.get(key).and_then(|timer|
                timer.running.values().next()).map_or(false, |job|
                    state.foreground_uids.contains(&job.source_uid));
            if foreground { return Ok(()); }
            let timer = state.regular_timers.get_mut(key).ok_or(ServiceError::Order(
                "QuotaController UID Timer disappeared under mLock"))?;
            if timer.running.is_empty() { return Ok(()); }
            timer.start_elapsed = now;
            timer.bg_job_count = i32::try_from(timer.running.len()).map_err(|_|
                ServiceError::Order("QuotaController running Timer count overflow"))?;
            let count = timer.bg_job_count;
            let token = timer.token;
            Self::increment_job_rate(&mut state, key, count, now);
            let index = usize::try_from(bucket).map_err(|_|
                ServiceError::Order("QuotaController negative Timer bucket"))?;
            if index >= DEFAULT_ALLOWED_TIME_MS.len() { return Err(ServiceError::Order(
                "QuotaController unknown Timer bucket")); }
            (token, Self::time_until_quota_consumed(&state, key, index, now))
        };
        match self.handler.send_delayed(QuotaMessage::ReachedQuota {
            user: key.0, package: key.1.clone(),
        }, cutoff.1.max(0) as u64, MessageOptions { what: MSG_REACHED_QUOTA,
            object_token: Some(cutoff.0), ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(ServiceError::Dispatch(error.to_string())),
        }
    }

    fn temp_allowlist_changed(&self, uid: i32, added: bool) -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Incomplete(
            "QuotaController JobSchedulerService lifetime"))?;
        let _lock = service.job_monitor().enter();
        let now = native_system_clock_client::elapsed_realtime();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut end_temp_grace = false;
        if added {
            state.temp_allowlisted_uids.insert(uid);
        } else {
            state.temp_allowlisted_uids.remove(&uid);
            state.temp_grace_until.insert(uid, now.wrapping_add(180_000));
            end_temp_grace = true;
        }
        drop(state);
        if end_temp_grace {
            self.handler.send_delayed(QuotaMessage::EndGrace { uid }, 180_000,
                MessageOptions { what: MSG_END_GRACE_PERIOD, ..Default::default() })
                .map_err(|error| ServiceError::Dispatch(error.to_string()))?;
        }
        if added {
            // TempAllowlistTracker queries the JobSchedulerService cache even without a Timer.
            // Its EJ Timer table cannot contain an entry until expedited tracking is paired.
            if service.packages_for_uid_locked(uid)?.is_some() {
                return self.maybe_update_constraints_for_uid(&service, uid, now);
            }
        }
        Ok(())
    }

    fn end_grace(&self, uid: i32) -> Result<(), ServiceError> {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.temp_allowlisted_uids.contains(&uid) || state.top_uids.contains(&uid) {
            return Ok(());
        }
        let now = native_system_clock_client::elapsed_realtime();
        if now < *state.temp_grace_until.get(&uid).unwrap_or(&0)
            || now < *state.top_grace_until.get(&uid).unwrap_or(&0) { return Ok(()); }
        state.temp_grace_until.remove(&uid);
        state.top_grace_until.remove(&uid);
        drop(state);
        let service = self.service.upgrade().ok_or(ServiceError::Order(
            "QuotaController service before end-grace UID query"))?;
        if service.packages_for_uid_locked(uid)?.is_some() {
            self.maybe_update_constraints_for_uid(&service, uid, now)
        } else { Ok(()) }
    }

    fn standby_bucket_changed(&self, user: i32, package: String, bucket: i32)
        -> Result<(), ServiceError> {
        let index = if bucket == 50 { 4 } else if bucket > 40 { 5 }
            else if bucket > 30 { 3 } else if bucket > 20 { 2 }
            else if bucket > 10 { 1 } else if bucket > 5 { 0 } else { 6 };
        let service = self.service.upgrade().ok_or(ServiceError::Order(
            "QuotaController service before standby bucket callback"))?;
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.standby_buckets.insert((user, package.clone()), index);
        let key = (user, package);
        let debits = state.ej_debits.get(&key).cloned();
        let jobs = state.tracked_jobs.get(&key).map_or(Vec::new(), |jobs|
            jobs.iter().rev().cloned().collect());
        drop(state);
        // The original updates an existing ledger even if no job is currently tracked.
        if let Some(debits) = debits {
            debits.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .standby_bucket = index;
        }
        if jobs.is_empty() { return Ok(()); }
        let mut restricted_changed = false;
        for job in &jobs {
            if (index == 5 || job.standby_bucket() == 5)
                && index != job.standby_bucket() { restricted_changed = true; }
            job.set_standby_bucket(index)
                .map_err(|error| ServiceError::Store(error.to_string()))?;
        }
        self.reschedule_regular_cutoff(&key, index)?;
        self.update_package_constraints(&service, &key,
            native_system_clock_client::elapsed_realtime())?;
        if restricted_changed { return Err(ServiceError::Incomplete(
            "JobSchedulerService restrictive controllers on standby bucket transition")); }
        Ok(())
    }

    fn reschedule_regular_cutoff(&self, key: &(i32, String), bucket: i32)
        -> Result<(), ServiceError> {
        let index = usize::try_from(bucket).map_err(|_|
            ServiceError::Order("QuotaController negative bucket on Timer reschedule"))?;
        if index >= DEFAULT_ALLOWED_TIME_MS.len() { return Err(ServiceError::Order(
            "QuotaController unknown bucket on Timer reschedule")); }
        let (token, active) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.regular_timers.get(key).map_or((None, false), |timer|
                (Some(timer.token), timer.bg_job_count > 0))
        };
        if !active { return Ok(()); }
        let token = token.ok_or(ServiceError::Order(
            "QuotaController active Timer lost token"))?;
        self.handler.handler().remove_messages_with_token(MSG_REACHED_QUOTA, Some(token))
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?;
        let now = native_system_clock_client::elapsed_realtime();
        let delay = Self::time_until_quota_consumed(
            &self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
            key, index, now).max(0) as u64;
        match self.handler.send_delayed(QuotaMessage::ReachedQuota {
            user: key.0, package: key.1.clone(),
        }, delay, MessageOptions { what: MSG_REACHED_QUOTA,
            object_token: Some(token), ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(ServiceError::Dispatch(error.to_string())),
        }
    }

    fn temporary_quota_bump(&self, user: i32, package: &str) -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Order(
            "QuotaController service before temporary quota bump"))?;
        let _lock = service.job_monitor().enter();
        // The original ignores a bump only before the first completed TimingEvent. Once a
        // session exists it appends a QuotaBump and asynchronously rechecks the package;
        // returning success without those two effects would silently change future quota.
        let has_events = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .timing_sessions.get(&(user, package.to_owned()))
            .map_or(false, |events| !events.is_empty());
        if has_events { Err(ServiceError::Incomplete(
            "QuotaController QuotaBump event and MSG_CHECK_PACKAGE")) }
        else { Ok(()) }
    }
}

unsafe extern "C" fn retain_usage(context: *mut c_void) {
    Arc::increment_strong_count(context.cast::<QuotaController>());
}
unsafe extern "C" fn release_usage(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<QuotaController>()));
}
unsafe extern "C" fn usage_event(context: *mut c_void, user: i32,
    reference: *const UsageEventReference, reply: UsageEventReply, output: *mut c_void) {
    let owner = &*context.cast::<QuotaController>();
    let event = UsageEvent::retain_borrowed(&*reference);
    match owner.handler.send(QuotaMessage::Usage { user, event },
        MessageOptions { what: MSG_PROCESS_USAGE_EVENT, ..Default::default() }) {
        Ok(()) | Err(HandlerError::QueueClosed) => reply(output, StatusRef::OK),
        Err(error) => {
            let status = Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some(&error.to_string()));
            reply(output, StatusRef::borrow(&status));
        },
    }
}
