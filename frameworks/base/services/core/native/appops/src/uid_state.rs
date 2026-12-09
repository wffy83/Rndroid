// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOps UID process-state and foreground-mode authority.
//!
//! This is a mechanical Rust projection of Android 14's `AppOpsUidStateTrackerImpl`. Immediate
//! ActivityManager updates are committed synchronously. Less-important background transitions are
//! represented by an owner-specific typed event on the existing AppOps ActivityManager owner Looper.

use super::{
    lock_unpoisoned, AppOpsActivityManagerQueueError, AppOpsActivityManagerQueueHandle,
    AppOpsUidStateEventSink, UidStateTransition,
};
use crate::native_appops_state::{MODE_ALLOWED, MODE_FOREGROUND, MODE_IGNORED};
use native_framework::native_handler_runtime::elapsed_realtime_millis;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};

/// `ActivityManager.PROCESS_STATE_UNKNOWN`.
pub const PROCESS_STATE_UNKNOWN: i32 = -1;
/// `ActivityManager.PROCESS_STATE_PERSISTENT_UI`.
pub const PROCESS_STATE_PERSISTENT_UI: i32 = 1;
/// `ActivityManager.PROCESS_STATE_TOP`.
pub const PROCESS_STATE_TOP: i32 = 2;
/// `ActivityManager.PROCESS_STATE_BOUND_TOP`.
pub const PROCESS_STATE_BOUND_TOP: i32 = 3;
/// `ActivityManager.PROCESS_STATE_FOREGROUND_SERVICE`.
pub const PROCESS_STATE_FOREGROUND_SERVICE: i32 = 4;
/// `ActivityManager.PROCESS_STATE_BOUND_FOREGROUND_SERVICE`.
pub const PROCESS_STATE_BOUND_FOREGROUND_SERVICE: i32 = 5;
/// `ActivityManager.PROCESS_STATE_RECEIVER`.
pub const PROCESS_STATE_RECEIVER: i32 = 11;
/// `ActivityManager.PROCESS_STATE_NONEXISTENT`.
pub const PROCESS_STATE_NONEXISTENT: i32 = 20;

/// No ActivityManager while-in-use capability.
pub const PROCESS_CAPABILITY_NONE: u32 = 0;
/// ActivityManager foreground-location capability bit.
pub const PROCESS_CAPABILITY_FOREGROUND_LOCATION: u32 = 1 << 0;
/// ActivityManager foreground-camera capability bit.
pub const PROCESS_CAPABILITY_FOREGROUND_CAMERA: u32 = 1 << 1;
/// ActivityManager foreground-microphone capability bit.
pub const PROCESS_CAPABILITY_FOREGROUND_MICROPHONE: u32 = 1 << 2;

/// AppOps persistent UID state.
pub const UID_STATE_PERSISTENT: i32 = 100;
/// AppOps top UID state.
pub const UID_STATE_TOP: i32 = 200;
/// AppOps foreground-service UID state.
pub const UID_STATE_FOREGROUND_SERVICE: i32 = 400;
/// AppOps foreground UID state.
pub const UID_STATE_FOREGROUND: i32 = 500;
/// AppOps background UID state.
pub const UID_STATE_BACKGROUND: i32 = 600;
/// AppOps cached UID state.
pub const UID_STATE_CACHED: i32 = 700;

const UID_STATE_MAX_LAST_NON_RESTRICTED: i32 = UID_STATE_FOREGROUND;
const OP_COARSE_LOCATION: u32 = 0;
const OP_FINE_LOCATION: u32 = 1;
const OP_CAMERA: u32 = 26;
const OP_RECORD_AUDIO: u32 = 27;
const OP_MONITOR_LOCATION: u32 = 41;
const OP_MONITOR_HIGH_POWER_LOCATION: u32 = 42;
const OP_RECEIVE_EXPLICIT_USER_INTERACTION_AUDIO: u32 = 121;

/// Maps API-34 ActivityManager process state to AppOps' coarser UID state.
pub fn process_state_to_uid_state(process_state: i32) -> i32 {
    if process_state == PROCESS_STATE_UNKNOWN {
        UID_STATE_CACHED
    } else if process_state <= PROCESS_STATE_PERSISTENT_UI {
        UID_STATE_PERSISTENT
    } else if process_state <= PROCESS_STATE_TOP {
        UID_STATE_TOP
    } else if process_state <= PROCESS_STATE_BOUND_TOP {
        UID_STATE_FOREGROUND
    } else if process_state <= PROCESS_STATE_FOREGROUND_SERVICE {
        UID_STATE_FOREGROUND_SERVICE
    } else if process_state <= PROCESS_STATE_BOUND_FOREGROUND_SERVICE {
        UID_STATE_FOREGROUND
    } else if process_state <= PROCESS_STATE_RECEIVER {
        UID_STATE_BACKGROUND
    } else {
        UID_STATE_CACHED
    }
}

/// Runtime-configurable Android 14 AppOps UID-state settle delays.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppOpsUidStateSettleTimes {
    /// Delay after leaving top state.
    pub top_millis: i64,
    /// Delay after leaving foreground-service state.
    pub foreground_service_millis: i64,
    /// Delay for a less-important background transition.
    pub background_millis: i64,
}

impl Default for AppOpsUidStateSettleTimes {
    fn default() -> Self {
        Self {
            top_millis: 5_000,
            foreground_service_millis: 5_000,
            background_millis: 1_000,
        }
    }
}

/// ActivityManager-owned facts consulted while evaluating `MODE_FOREGROUND`.
pub trait AppOpsUidStateEnvironment: Send + Sync {
    /// Whether ActivityManager is preparing this UID to become top.
    fn is_pending_top_uid(&self, uid: u32) -> bool;
    /// Whether the UID has a temporary while-in-use foreground-service allowance.
    fn is_temp_allowlisted_for_fgs_while_in_use(&self, uid: u32) -> bool;
}

/// One AppOpsService consumer of committed UID-state changes.
pub trait AppOpsUidStateChangedCallback: Send + Sync {
    /// Receives one committed UID-state transition on the ActivityManager owner queue.
    fn on_uid_state_changed(&self, uid: u32, uid_state: i32, foreground_mode_may_change: bool);
}

impl<F> AppOpsUidStateChangedCallback for F
where
    F: Fn(u32, i32, bool) + Send + Sync,
{
    fn on_uid_state_changed(&self, uid: u32, uid_state: i32, foreground_mode_may_change: bool) {
        self(uid, uid_state, foreground_mode_may_change)
    }
}

/// Callback registration error matching the Java tracker's duplicate/missing rejection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppOpsUidStateCallbackError {
    /// The same callback allocation is already registered.
    AlreadyRegistered,
    /// The registration token is unknown.
    NotRegistered,
}

impl fmt::Display for AppOpsUidStateCallbackError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyRegistered => formatter.write_str("UID-state callback already registered"),
            Self::NotRegistered => formatter.write_str("UID-state callback is not registered"),
        }
    }
}

impl std::error::Error for AppOpsUidStateCallbackError {}

/// Retained asynchronous UID-state diagnostic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsUidStateDiagnostic {
    /// The ActivityManager owner queue rejected a follow-up callback.
    ActivityManagerQueueRejected(AppOpsActivityManagerQueueError),
    /// A live `Settings.Global.APP_OPS_CONSTANTS` read failed after registration.
    SettingsUpdateFailed(String),
    /// The complete comma-delimited setting was malformed; AOSP clears the parser in this case.
    BadSettings(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct UidSnapshot {
    state: i32,
    capability: u32,
    app_widget_visible: bool,
}

impl Default for UidSnapshot {
    fn default() -> Self {
        Self {
            state: UID_STATE_CACHED,
            capability: PROCESS_CAPABILITY_NONE,
            app_widget_visible: false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct UidRecord {
    current: UidSnapshot,
    pending: UidSnapshot,
    pending_deadline_millis: Option<u64>,
    pending_gone: bool,
    generation: u64,
}

impl Default for UidRecord {
    fn default() -> Self {
        let current = UidSnapshot::default();
        Self {
            current,
            pending: current,
            pending_deadline_millis: None,
            pending_gone: false,
            generation: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PendingToken {
    uid: u32,
    generation: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PendingSchedule {
    token: PendingToken,
    delay_millis: u64,
}

#[derive(Default)]
struct MutationActions {
    schedule: Option<PendingSchedule>,
    cancel: Option<PendingToken>,
    transition: Option<UidStateTransition>,
}

trait ElapsedRealtimeClock: Send + Sync {
    fn now_millis(&self) -> u64;
}

struct SystemElapsedRealtimeClock;

impl ElapsedRealtimeClock for SystemElapsedRealtimeClock {
    fn now_millis(&self) -> u64 {
        elapsed_realtime_millis()
    }
}

struct TrackerState {
    records: BTreeMap<u32, UidRecord>,
    callbacks: Vec<(u64, Arc<dyn AppOpsUidStateChangedCallback>)>,
    next_callback_id: u64,
    settle_times: AppOpsUidStateSettleTimes,
    diagnostics: Vec<AppOpsUidStateDiagnostic>,
}

impl TrackerState {
    fn new(settle_times: AppOpsUidStateSettleTimes) -> Self {
        Self {
            records: BTreeMap::new(),
            callbacks: Vec::new(),
            next_callback_id: 1,
            settle_times,
            diagnostics: Vec::new(),
        }
    }
}

/// AppOps-owned UID-state tracker bound to the existing ActivityManager owner typed queue.
pub struct AppOpsUidStateTracker {
    state: Mutex<TrackerState>,
    activity_manager_queue: AppOpsActivityManagerQueueHandle,
    environment: Arc<dyn AppOpsUidStateEnvironment>,
    elapsed_clock: Arc<dyn ElapsedRealtimeClock>,
}

impl AppOpsUidStateTracker {
    /// Binds one tracker to the AppOps ActivityManager queue. Binding is owner-local and one-shot.
    pub fn attach(
        activity_manager_queue: AppOpsActivityManagerQueueHandle,
        environment: Arc<dyn AppOpsUidStateEnvironment>,
        settle_times: AppOpsUidStateSettleTimes,
    ) -> Result<Arc<Self>, String> {
        Self::attach_with_elapsed_clock(
            activity_manager_queue,
            environment,
            settle_times,
            Arc::new(SystemElapsedRealtimeClock),
        )
    }

    fn attach_with_elapsed_clock(
        activity_manager_queue: AppOpsActivityManagerQueueHandle,
        environment: Arc<dyn AppOpsUidStateEnvironment>,
        settle_times: AppOpsUidStateSettleTimes,
        elapsed_clock: Arc<dyn ElapsedRealtimeClock>,
    ) -> Result<Arc<Self>, String> {
        let tracker = Arc::new(Self {
            state: Mutex::new(TrackerState::new(settle_times)),
            activity_manager_queue: activity_manager_queue.clone(),
            environment,
            elapsed_clock,
        });
        let sink: Arc<dyn AppOpsUidStateEventSink> = tracker.clone();
        activity_manager_queue.bind_uid_state_sink(Arc::downgrade(&sink))?;
        Ok(tracker)
    }

    /// Registers a callback dispatched in stable registration order on ActivityManager owner.
    pub fn add_uid_state_changed_callback(
        &self,
        callback: Arc<dyn AppOpsUidStateChangedCallback>,
    ) -> Result<u64, AppOpsUidStateCallbackError> {
        let mut state = lock_unpoisoned(&self.state);
        if state.callbacks.iter().any(|(_, current)| {
            std::ptr::eq(
                Arc::as_ptr(current).cast::<()>(),
                Arc::as_ptr(&callback).cast::<()>(),
            )
        }) {
            return Err(AppOpsUidStateCallbackError::AlreadyRegistered);
        }
        let id = state.next_callback_id;
        state.next_callback_id = state.next_callback_id.wrapping_add(1).max(1);
        state.callbacks.push((id, callback));
        Ok(id)
    }

    /// Removes one callback registration token.
    pub fn remove_uid_state_changed_callback(
        &self,
        callback_id: u64,
    ) -> Result<(), AppOpsUidStateCallbackError> {
        let mut state = lock_unpoisoned(&self.state);
        let Some(index) = state
            .callbacks
            .iter()
            .position(|(id, _)| *id == callback_id)
        else {
            return Err(AppOpsUidStateCallbackError::NotRegistered);
        };
        state.callbacks.remove(index);
        Ok(())
    }

    /// Applies one ActivityManager process-state/capability observation.
    pub fn update_uid_proc_state(
        &self,
        uid: u32,
        process_state: i32,
        capability: u32,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        let now = self.elapsed_clock.now_millis();
        let actions = {
            let mut state = lock_unpoisoned(&self.state);
            let current = state.records.get(&uid).cloned();
            let (next_record, actions) = update_record(
                uid,
                current,
                process_state,
                capability,
                now,
                state.settle_times,
            );
            if let Some(schedule) = actions.schedule {
                self.activity_manager_queue.enqueue_uid_state_commit_after(
                    schedule.token.uid,
                    schedule.token.generation,
                    schedule.delay_millis,
                )?;
            }
            publish_record(&mut state.records, uid, next_record);
            actions
        };
        self.finish_actions(actions)
    }

    /// Atomically replaces the live Settings-backed settle values under AppOps' state lock.
    /// Existing pending records keep their already-computed deadline, matching API 34.
    pub fn set_settle_times(&self, settle_times: AppOpsUidStateSettleTimes) {
        lock_unpoisoned(&self.state).settle_times = settle_times;
    }

    /// Retains a visible error from the live Settings observer path.
    pub fn record_settings_update_failure(&self, error: impl Into<String>) {
        lock_unpoisoned(&self.state)
            .diagnostics
            .push(AppOpsUidStateDiagnostic::SettingsUpdateFailed(error.into()));
    }

    /// Retains API-34's whole-string `KeyValueListParser.setString` failure.
    pub fn record_bad_settings(&self, value: impl Into<String>) {
        lock_unpoisoned(&self.state)
            .diagnostics
            .push(AppOpsUidStateDiagnostic::BadSettings(value.into()));
    }

    /// Commits one AppWidget visibility observation immediately, as in AOSP.
    pub fn update_app_widget_visibility(
        &self,
        uid: u32,
        visible: bool,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        let actions = {
            let mut state = lock_unpoisoned(&self.state);
            let current = state.records.get(&uid).cloned();
            let (next_record, actions) = update_widget_record(uid, current, visible);
            publish_record(&mut state.records, uid, next_record);
            actions
        };
        self.finish_actions(actions)
    }

    /// Returns the committed UID state, first applying a due pending transition.
    pub fn get_uid_state(&self, uid: u32) -> i32 {
        self.current_snapshot(uid).state
    }

    /// Resolves `MODE_FOREGROUND` using AppWidget, pending-top, temporary allowlist, capability,
    /// and UID-state semantics. Other modes pass through unchanged.
    pub fn eval_mode(&self, uid: u32, code: u32, mode: i32) -> i32 {
        if mode != MODE_FOREGROUND {
            return mode;
        }
        let snapshot = self.current_snapshot(uid);
        if snapshot.app_widget_visible
            || self.environment.is_pending_top_uid(uid)
            || self
                .environment
                .is_temp_allowlisted_for_fgs_while_in_use(uid)
        {
            return MODE_ALLOWED;
        }
        let required_capability = op_capability(code);
        if required_capability != PROCESS_CAPABILITY_NONE {
            if snapshot.capability & required_capability == 0 {
                MODE_IGNORED
            } else {
                MODE_ALLOWED
            }
        } else if snapshot.state > UID_STATE_MAX_LAST_NON_RESTRICTED {
            MODE_IGNORED
        } else {
            MODE_ALLOWED
        }
    }

    /// Whether a capability-independent foreground mode evaluates to allowed.
    pub fn is_uid_in_foreground(&self, uid: u32) -> bool {
        self.eval_mode(uid, 10, MODE_FOREGROUND) == MODE_ALLOWED
    }

    /// Returns the pending settle deadline and opaque generation token for diagnostics.
    pub fn pending_commit(&self, uid: u32) -> Option<(u64, u64)> {
        lock_unpoisoned(&self.state)
            .records
            .get(&uid)
            .and_then(|record| {
                record
                    .pending_deadline_millis
                    .map(|deadline| (deadline, record.generation))
            })
    }

    /// Drains retained queue-rejection diagnostics.
    pub fn drain_diagnostics(&self) -> Vec<AppOpsUidStateDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.state).diagnostics)
    }

    fn current_snapshot(&self, uid: u32) -> UidSnapshot {
        let now = self.elapsed_clock.now_millis();
        let (snapshot, actions) = {
            let mut state = lock_unpoisoned(&self.state);
            let Some(record) = state.records.get(&uid).cloned() else {
                return UidSnapshot::default();
            };
            let (next_record, actions) = commit_if_due(uid, record, None, now);
            let snapshot = next_record
                .as_ref()
                .map(|record| record.current)
                .unwrap_or_default();
            publish_record(&mut state.records, uid, next_record);
            (snapshot, actions)
        };
        if let Err(error) = self.finish_actions(actions) {
            lock_unpoisoned(&self.state).diagnostics.push(
                AppOpsUidStateDiagnostic::ActivityManagerQueueRejected(error),
            );
        }
        snapshot
    }

    fn finish_actions(
        &self,
        actions: MutationActions,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        if let Some(token) = actions.cancel {
            self.activity_manager_queue
                .cancel_uid_state_commit(token.uid, token.generation);
        }
        if let Some(transition) = actions.transition {
            if let Err(error) = self
                .activity_manager_queue
                .enqueue_uid_state_changed(transition)
            {
                lock_unpoisoned(&self.state).diagnostics.push(
                    AppOpsUidStateDiagnostic::ActivityManagerQueueRejected(error),
                );
                return Err(error);
            }
        }
        Ok(())
    }

    fn commit_scheduled(
        &self,
        uid: u32,
        generation: u64,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        let now = self.elapsed_clock.now_millis();
        let actions = {
            let mut state = lock_unpoisoned(&self.state);
            let Some(record) = state.records.get(&uid).cloned() else {
                return Ok(());
            };
            let (next_record, actions) = commit_if_due(uid, record, Some(generation), now);
            publish_record(&mut state.records, uid, next_record);
            actions
        };
        self.finish_actions(actions)
    }

    fn deliver_transition(&self, transition: UidStateTransition) {
        let callbacks = lock_unpoisoned(&self.state)
            .callbacks
            .iter()
            .map(|(_, callback)| Arc::clone(callback))
            .collect::<Vec<_>>();
        for callback in callbacks {
            callback.on_uid_state_changed(
                transition.uid,
                transition.uid_state,
                transition.foreground_mode_may_change,
            );
        }
    }
}

impl AppOpsUidStateEventSink for AppOpsUidStateTracker {
    fn commit_uid_state_if_due(&self, uid: u32, generation: u64) -> Result<(), String> {
        self.commit_scheduled(uid, generation)
            .map_err(|error| error.to_string())
    }

    fn notify_uid_state_changed(&self, transition: UidStateTransition) -> Result<(), String> {
        self.deliver_transition(transition);
        Ok(())
    }
}

fn update_record(
    uid: u32,
    existing: Option<UidRecord>,
    process_state: i32,
    capability: u32,
    now: u64,
    settle_times: AppOpsUidStateSettleTimes,
) -> (Option<UidRecord>, MutationActions) {
    let mut record = existing.clone().unwrap_or_default();
    let uid_state = process_state_to_uid_state(process_state);
    let comparison = if record.pending_deadline_millis.is_some() {
        record.pending
    } else {
        record.current
    };
    if comparison.state == uid_state && comparison.capability == capability {
        return (existing, MutationActions::default());
    }

    record.pending.state = uid_state;
    record.pending.capability = capability;
    if process_state == PROCESS_STATE_NONEXISTENT {
        record.pending_gone = true;
        return commit_record(uid, record);
    }
    record.pending_gone = false;

    let prev = record.current;
    let commit_immediately = uid_state < prev.state
        || (uid_state == prev.state && capability != prev.capability)
        || uid_state <= UID_STATE_MAX_LAST_NON_RESTRICTED;
    if commit_immediately {
        return commit_record(uid, record);
    }

    if record.pending_deadline_millis.is_none() {
        let settle_millis = if prev.state <= UID_STATE_TOP {
            settle_times.top_millis
        } else if prev.state <= UID_STATE_FOREGROUND_SERVICE {
            settle_times.foreground_service_millis
        } else {
            settle_times.background_millis
        };
        record.generation = record.generation.wrapping_add(1);
        let deadline_millis = if settle_millis >= 0 {
            now.saturating_add(settle_millis as u64)
        } else {
            now.saturating_sub(settle_millis.unsigned_abs())
        };
        record.pending_deadline_millis = Some(deadline_millis);
        let token = PendingToken {
            uid,
            generation: record.generation,
        };
        return (
            Some(record),
            MutationActions {
                // AppOps stores the state deadline in elapsedRealtime but Handler.postDelayed
                // schedules against uptime.  The extra millisecond is in the API-34 owner.
                schedule: Some(PendingSchedule {
                    token,
                    delay_millis: settle_millis.saturating_add(1).max(0) as u64,
                }),
                ..MutationActions::default()
            },
        );
    }
    (Some(record), MutationActions::default())
}

fn update_widget_record(
    uid: u32,
    existing: Option<UidRecord>,
    visible: bool,
) -> (Option<UidRecord>, MutationActions) {
    let mut record = existing.clone().unwrap_or_default();
    if record.pending.app_widget_visible == visible && record.current.app_widget_visible == visible
    {
        return (existing, MutationActions::default());
    }
    record.pending.app_widget_visible = visible;
    commit_record(uid, record)
}

fn commit_if_due(
    uid: u32,
    record: UidRecord,
    generation: Option<u64>,
    now: u64,
) -> (Option<UidRecord>, MutationActions) {
    let Some(deadline) = record.pending_deadline_millis else {
        return (Some(record), MutationActions::default());
    };
    if generation.map_or(false, |generation| generation != record.generation) || now < deadline {
        return (Some(record), MutationActions::default());
    }
    commit_record(uid, record)
}

fn commit_record(uid: u32, mut record: UidRecord) -> (Option<UidRecord>, MutationActions) {
    let old = record.current;
    let new = record.pending;
    let cancel = record.pending_deadline_millis.map(|_| PendingToken {
        uid,
        generation: record.generation,
    });
    record.pending_deadline_millis = None;
    let transition = (old != new).then_some(UidStateTransition {
        uid,
        uid_state: new.state,
        foreground_mode_may_change: (old.state <= UID_STATE_MAX_LAST_NON_RESTRICTED)
            != (new.state <= UID_STATE_MAX_LAST_NON_RESTRICTED)
            || old.capability != new.capability
            || old.app_widget_visible != new.app_widget_visible,
    });
    let next = if record.pending_gone {
        None
    } else {
        record.current = new;
        record.pending = new;
        Some(record)
    };
    (
        next,
        MutationActions {
            cancel,
            transition,
            ..MutationActions::default()
        },
    )
}

fn publish_record(records: &mut BTreeMap<u32, UidRecord>, uid: u32, record: Option<UidRecord>) {
    if let Some(record) = record {
        records.insert(uid, record);
    } else {
        records.remove(&uid);
    }
}

fn op_capability(code: u32) -> u32 {
    match code {
        OP_COARSE_LOCATION
        | OP_FINE_LOCATION
        | OP_MONITOR_LOCATION
        | OP_MONITOR_HIGH_POWER_LOCATION => PROCESS_CAPABILITY_FOREGROUND_LOCATION,
        OP_CAMERA => PROCESS_CAPABILITY_FOREGROUND_CAMERA,
        OP_RECORD_AUDIO | OP_RECEIVE_EXPLICIT_USER_INTERACTION_AUDIO => {
            PROCESS_CAPABILITY_FOREGROUND_MICROPHONE
        }
        _ => PROCESS_CAPABILITY_NONE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::AppOpsActivityManagerQueue;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::time::Duration;

    #[derive(Default)]
    struct Environment {
        pending_top: AtomicBool,
        temp_allowlisted: AtomicBool,
    }

    impl AppOpsUidStateEnvironment for Environment {
        fn is_pending_top_uid(&self, _uid: u32) -> bool {
            self.pending_top.load(Ordering::SeqCst)
        }

        fn is_temp_allowlisted_for_fgs_while_in_use(&self, _uid: u32) -> bool {
            self.temp_allowlisted.load(Ordering::SeqCst)
        }
    }

    struct TestElapsedRealtimeClock(AtomicU64);

    impl TestElapsedRealtimeClock {
        fn new(now_millis: u64) -> Self {
            Self(AtomicU64::new(now_millis))
        }

        fn set(&self, now_millis: u64) {
            self.0.store(now_millis, Ordering::SeqCst);
        }
    }

    impl ElapsedRealtimeClock for TestElapsedRealtimeClock {
        fn now_millis(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    fn tracker(
        settle_times: AppOpsUidStateSettleTimes,
    ) -> (
        AppOpsActivityManagerQueue,
        Arc<AppOpsUidStateTracker>,
        Arc<Environment>,
    ) {
        let queue = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let environment = Arc::new(Environment::default());
        let tracker =
            AppOpsUidStateTracker::attach(queue.handle(), environment.clone(), settle_times)
                .unwrap();
        (queue, tracker, environment)
    }

    #[test]
    fn process_state_mapping_matches_api34_thresholds() {
        assert_eq!(
            process_state_to_uid_state(PROCESS_STATE_UNKNOWN),
            UID_STATE_CACHED
        );
        assert_eq!(process_state_to_uid_state(0), UID_STATE_PERSISTENT);
        assert_eq!(process_state_to_uid_state(PROCESS_STATE_TOP), UID_STATE_TOP);
        assert_eq!(
            process_state_to_uid_state(PROCESS_STATE_BOUND_TOP),
            UID_STATE_FOREGROUND
        );
        assert_eq!(
            process_state_to_uid_state(PROCESS_STATE_FOREGROUND_SERVICE),
            UID_STATE_FOREGROUND_SERVICE
        );
        assert_eq!(
            process_state_to_uid_state(PROCESS_STATE_BOUND_FOREGROUND_SERVICE),
            UID_STATE_FOREGROUND
        );
        assert_eq!(process_state_to_uid_state(10), UID_STATE_BACKGROUND);
        assert_eq!(
            process_state_to_uid_state(PROCESS_STATE_NONEXISTENT),
            UID_STATE_CACHED
        );
    }

    #[test]
    fn foreground_capabilities_match_camera_microphone_and_location_ops() {
        let (queue, tracker, _) = tracker(AppOpsUidStateSettleTimes::default());
        tracker
            .update_uid_proc_state(10_001, 10, PROCESS_CAPABILITY_FOREGROUND_MICROPHONE)
            .unwrap();
        queue.dispatch_ready().unwrap();
        assert_eq!(
            tracker.eval_mode(10_001, OP_RECORD_AUDIO, MODE_FOREGROUND),
            MODE_ALLOWED
        );
        assert_eq!(
            tracker.eval_mode(10_001, OP_CAMERA, MODE_FOREGROUND),
            MODE_IGNORED
        );
        assert_eq!(
            tracker.eval_mode(10_001, OP_FINE_LOCATION, MODE_FOREGROUND),
            MODE_IGNORED
        );
        assert_eq!(tracker.eval_mode(10_001, 10, MODE_FOREGROUND), MODE_IGNORED);

        tracker
            .update_uid_proc_state(
                10_001,
                10,
                PROCESS_CAPABILITY_FOREGROUND_CAMERA | PROCESS_CAPABILITY_FOREGROUND_LOCATION,
            )
            .unwrap();
        assert_eq!(
            tracker.eval_mode(10_001, OP_CAMERA, MODE_FOREGROUND),
            MODE_ALLOWED
        );
        assert_eq!(
            tracker.eval_mode(10_001, OP_COARSE_LOCATION, MODE_FOREGROUND),
            MODE_ALLOWED
        );
        assert_eq!(
            tracker.eval_mode(10_001, OP_RECORD_AUDIO, MODE_FOREGROUND),
            MODE_IGNORED
        );
    }

    #[test]
    fn app_widget_pending_top_and_temp_allowlist_override_background_restriction() {
        let (queue, tracker, environment) = tracker(AppOpsUidStateSettleTimes::default());
        tracker.update_uid_proc_state(10_001, 10, 0).unwrap();
        queue.dispatch_ready().unwrap();
        assert!(!tracker.is_uid_in_foreground(10_001));

        tracker.update_app_widget_visibility(10_001, true).unwrap();
        assert!(tracker.is_uid_in_foreground(10_001));
        tracker.update_app_widget_visibility(10_001, false).unwrap();
        environment.pending_top.store(true, Ordering::SeqCst);
        assert!(tracker.is_uid_in_foreground(10_001));
        environment.pending_top.store(false, Ordering::SeqCst);
        environment.temp_allowlisted.store(true, Ordering::SeqCst);
        assert!(tracker.is_uid_in_foreground(10_001));
    }

    #[test]
    fn foreground_to_background_uses_typed_settle_token_and_return_cancels_it() {
        let (queue, tracker, _) = tracker(AppOpsUidStateSettleTimes {
            top_millis: 10_000,
            foreground_service_millis: 5_000,
            background_millis: 1_000,
        });
        tracker
            .update_uid_proc_state(10_001, PROCESS_STATE_TOP, 0)
            .unwrap();
        queue.dispatch_ready().unwrap();
        tracker.update_uid_proc_state(10_001, 10, 0).unwrap();
        let (_, generation) = tracker.pending_commit(10_001).unwrap();
        assert!(tracker
            .activity_manager_queue
            .has_uid_state_commit(10_001, generation));
        assert_eq!(tracker.get_uid_state(10_001), UID_STATE_TOP);

        tracker
            .update_uid_proc_state(10_001, PROCESS_STATE_TOP, 0)
            .unwrap();
        assert_eq!(tracker.pending_commit(10_001), None);
        assert!(!tracker
            .activity_manager_queue
            .has_uid_state_commit(10_001, generation));
        assert_eq!(tracker.get_uid_state(10_001), UID_STATE_TOP);
    }

    #[test]
    fn due_settle_and_callback_both_run_on_the_attached_activity_manager_queue() {
        let (queue, tracker, _) = tracker(AppOpsUidStateSettleTimes {
            top_millis: 0,
            foreground_service_millis: 0,
            background_millis: 0,
        });
        let observed = Arc::new(Mutex::new(Vec::new()));
        let callback_observed = observed.clone();
        tracker
            .add_uid_state_changed_callback(Arc::new(move |uid, state, foreground| {
                lock_unpoisoned(&callback_observed).push((uid, state, foreground));
            }))
            .unwrap();

        tracker
            .update_uid_proc_state(10_001, PROCESS_STATE_TOP, 0)
            .unwrap();
        assert!(lock_unpoisoned(&observed).is_empty());
        assert_eq!(queue.dispatch_ready().unwrap(), 1);
        assert_eq!(
            lock_unpoisoned(&observed).as_slice(),
            &[(10_001, UID_STATE_TOP, true)]
        );

        tracker.update_uid_proc_state(10_001, 10, 0).unwrap();
        assert!(tracker.pending_commit(10_001).is_some());
        assert_eq!(lock_unpoisoned(&observed).len(), 1);
        // API 34 posts the settle callback at `settleTime + 1` milliseconds.
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(queue.dispatch_ready().unwrap(), 2);
        assert_eq!(
            lock_unpoisoned(&observed).last(),
            Some(&(10_001, UID_STATE_BACKGROUND, true))
        );
    }

    #[test]
    fn elapsed_deadline_can_commit_after_suspend_before_uptime_handler_deadline() {
        let queue = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let environment = Arc::new(Environment::default());
        let clock = Arc::new(TestElapsedRealtimeClock::new(100));
        let tracker = AppOpsUidStateTracker::attach_with_elapsed_clock(
            queue.handle(),
            environment,
            AppOpsUidStateSettleTimes {
                top_millis: 5_000,
                foreground_service_millis: 5_000,
                background_millis: 1_000,
            },
            clock.clone(),
        )
        .unwrap();

        tracker
            .update_uid_proc_state(10_001, PROCESS_STATE_TOP, 0)
            .unwrap();
        queue.dispatch_ready().unwrap();
        tracker.update_uid_proc_state(10_001, 10, 0).unwrap();
        let (deadline, generation) = tracker.pending_commit(10_001).unwrap();
        assert_eq!(deadline, 5_100);
        assert!(tracker
            .activity_manager_queue
            .has_uid_state_commit(10_001, generation));

        // elapsedRealtime advances through suspend while Handler uptime does not. A synchronous
        // query must commit the due state and cancel the still-future uptime callback.
        clock.set(6_000);
        assert_eq!(tracker.get_uid_state(10_001), UID_STATE_BACKGROUND);
        assert_eq!(tracker.pending_commit(10_001), None);
        assert!(!tracker
            .activity_manager_queue
            .has_uid_state_commit(10_001, generation));
    }

    #[test]
    fn live_settle_update_only_affects_future_demotion_deadlines() {
        let queue = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let environment = Arc::new(Environment::default());
        let clock = Arc::new(TestElapsedRealtimeClock::new(100));
        let tracker = AppOpsUidStateTracker::attach_with_elapsed_clock(
            queue.handle(),
            environment,
            AppOpsUidStateSettleTimes {
                top_millis: 5_000,
                foreground_service_millis: 5_000,
                background_millis: 1_000,
            },
            clock,
        )
        .unwrap();

        tracker
            .update_uid_proc_state(10_001, PROCESS_STATE_TOP, 0)
            .unwrap();
        tracker.update_uid_proc_state(10_001, 10, 0).unwrap();
        assert_eq!(tracker.pending_commit(10_001).unwrap().0, 5_100);

        tracker.set_settle_times(AppOpsUidStateSettleTimes {
            top_millis: 50,
            foreground_service_millis: 50,
            background_millis: 50,
        });
        assert_eq!(tracker.pending_commit(10_001).unwrap().0, 5_100);

        tracker
            .update_uid_proc_state(10_002, PROCESS_STATE_TOP, 0)
            .unwrap();
        tracker.update_uid_proc_state(10_002, 10, 0).unwrap();
        assert_eq!(tracker.pending_commit(10_002).unwrap().0, 150);
    }

    #[test]
    fn nonexistent_commits_cached_callback_then_releases_uid_record() {
        let (queue, tracker, _) = tracker(AppOpsUidStateSettleTimes::default());
        tracker
            .update_uid_proc_state(10_001, PROCESS_STATE_TOP, 0)
            .unwrap();
        queue.dispatch_ready().unwrap();
        tracker
            .update_uid_proc_state(10_001, PROCESS_STATE_NONEXISTENT, 0)
            .unwrap();
        assert_eq!(tracker.get_uid_state(10_001), UID_STATE_CACHED);
        assert_eq!(tracker.pending_commit(10_001), None);
    }

    #[test]
    fn callback_duplicate_and_missing_removal_are_rejected() {
        let (_queue, tracker, _) = tracker(AppOpsUidStateSettleTimes::default());
        let callback: Arc<dyn AppOpsUidStateChangedCallback> = Arc::new(|_, _, _| {});
        let id = tracker
            .add_uid_state_changed_callback(callback.clone())
            .unwrap();
        assert_eq!(
            tracker.add_uid_state_changed_callback(callback),
            Err(AppOpsUidStateCallbackError::AlreadyRegistered)
        );
        tracker.remove_uid_state_changed_callback(id).unwrap();
        assert_eq!(
            tracker.remove_uid_state_changed_callback(id),
            Err(AppOpsUidStateCallbackError::NotRegistered)
        );
    }

    #[test]
    fn post_quit_delayed_transition_is_rejected_before_pending_state_publication() {
        let (queue, tracker, _) = tracker(AppOpsUidStateSettleTimes::default());
        tracker
            .update_uid_proc_state(10_001, PROCESS_STATE_TOP, 0)
            .unwrap();
        queue.dispatch_ready().unwrap();
        queue.quit(false);

        assert_eq!(
            tracker.update_uid_proc_state(10_001, 10, 0),
            Err(AppOpsActivityManagerQueueError::QueueClosed)
        );
        assert_eq!(tracker.pending_commit(10_001), None);
        assert_eq!(tracker.get_uid_state(10_001), UID_STATE_TOP);
    }
}
