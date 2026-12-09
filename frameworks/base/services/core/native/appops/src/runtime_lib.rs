// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOps-owned replacement for the delayed `Handler` write callback.
//!
//! `ActivityManagerService` constructs AppOps with its foreground-priority owner `Handler`, not
//! the process main Handler. This queue attaches to that already-existing owner Looper and carries
//! only AppOps typed events. When a delayed write becomes due, it submits actual I/O to the
//! process-shared AsyncTask-equivalent executor, matching `AsyncTask.THREAD_POOL_EXECUTOR` rather
//! than `android.bg` or an AppOps-owned background Looper.

#[cfg(not(native_services_image))]
extern crate self as native_appops_runtime;
#[cfg(not(native_services_image))]
extern crate native_activity_manager_runtime;
#[cfg(not(native_services_image))]
extern crate native_appops_state;

use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::{
    CallbackToken, Handler, HandlerError, Looper, MessageOptions, ObjectToken, SystemUptimeClock,
    TypedEventDispatcher, TypedHandler, UptimeClock as _,
};
#[cfg(test)]
use native_handler_runtime::{LooperError, PollResult};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
#[cfg(test)]
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

#[cfg(not(native_services_image))]
pub use crate::native_appops_state::{AppOpsRecentAccessFiles, AppOpsRecentAccessLoadSource};

mod activity_manager_consumer;
mod async_noted;
mod exceptions;
pub use exceptions::historical_consumer_null_pointer;
mod audio;
mod binder_authority;
mod historical_runtime;
mod mode_watcher;
mod operation;
mod operation_watcher;
mod owner;
#[cfg(test)]
mod reentrant_gate;
mod restriction;
mod role_consumer;
mod runtime_sampling;
mod uid_state;

pub use activity_manager_consumer::ActivityManagerAppOpsUidEnvironment;
pub use async_noted::{
    AppOpsAsyncNotedCallback,
    AppOpsAsyncNotedOp,
    AppOpsAsyncNotedOps,
    AppOpsRuntimeMessageCollector,
};
#[cfg(not(native_services_image))]
pub use async_noted::{MAX_UNFORWARDED_ASYNC_NOTED_OPS};
pub use audio::{AppOpsAudioRestrictions};
#[cfg(not(native_services_image))]
pub use audio::{
    AppOpsAudioRestrictionDiagnostic,
    CAMERA_AUDIO_RESTRICTION_NONE,
    CAMERA_AUDIO_RESTRICTION_VIBRATION,
    CAMERA_AUDIO_RESTRICTION_VIBRATION_SOUND,
    OP_PLAY_AUDIO,
    OP_VIBRATE,
};
pub use binder_authority::{
    AppOpsBinderAuthority, AppOpsBinderCaller, AppOpsBinderEnvironment, AppOpsBinderError,
    AppOpsBinderPermission, AppOpsBinderProxyRequest, AppOpsBinderResult, AppOpsBinderTarget,
    AppOpsHistoricalAccess, AppOpsIncomingUserError, AppOpsInstrumentationQuery, AppOpsManagementEnvironment,
    AppOpsPackageFacts, AppOpsPackageManager,
};
pub use historical_runtime::{
    AppOpsBackgroundThreadQueue,
    AppOpsBackgroundThreadQueueHandle,
    AppOpsHistoricalQuery,
    AppOpsHistoricalQueryCallback,
    AppOpsHistoricalQueryDispatcher,
    AppOpsHistoricalQueryResult,
    AppOpsHistoricalRegistryAuthority,
    AppOpsHistoricalRegistryConfig,
    AppOpsHistoricalRegistryDiagnostic,
    HISTORICAL_MODE_DISABLED,
    HISTORICAL_MODE_ENABLED_ACTIVE,
    HISTORICAL_MODE_ENABLED_PASSIVE,
    HISTORY_FLAG_AGGREGATE,
    HISTORY_FLAG_GET_ATTRIBUTION_CHAINS,
};
#[cfg(not(native_services_image))]
pub use historical_runtime::{
    AppOpsBackgroundThreadDiagnostic,
    AppOpsBackgroundThreadPollResult,
    AppOpsBackgroundThreadQueueError,
    AppOpsHistoricalQueryError,
    HISTORY_FLAG_DISCRETE,
};
pub use mode_watcher::{
    AppOpsModeWatcherCallback,
    AppOpsModeWatcherCallbackFailure,
    AppOpsModeWatcherEnvironment,
    AppOpsModeWatcherError,
    AppOpsModeWatcherRegistration,
    AppOpsModeWatchers,
    UID_ANY,
};
#[cfg(not(native_services_image))]
pub use mode_watcher::{
    AppOpsModeWatcherDiagnostic,
    CALL_BACK_ON_SWITCHED_OP,
    OP_NONE,
    WATCH_FOREGROUND_CHANGES,
};
pub use operation::{
    AppOpsAccessEvent,
    AppOpsEventKey,
    AppOpsFinishRequest,
    AppOpsOperationClock,
    AppOpsOperationError,
    AppOpsOperationOwner,
    AppOpsOperationResult,
    AppOpsPackageOpsSnapshot,
    AppOpsProxyInfo,
    AppOpsProxyStartRequest,
    AppOpsShutdownFlushError,
    AppOpsStartRequest,
    AppOpsVerifiedNote,
    AppOpsVerifiedProxyParty,
    SystemAppOpsOperationClock,
    OP_FLAG_SELF,
    OP_FLAG_TRUSTED_PROXIED,
    OP_FLAG_TRUSTED_PROXY,
    OP_FLAG_UNTRUSTED_PROXIED,
    OP_FLAG_UNTRUSTED_PROXY,
};
#[cfg(not(native_services_image))]
pub use operation::{
    AppOpsOperationDiagnostic,
    AppOpsOperationSnapshot,
    AppOpsOperationSnapshotKey,
    AppOpsProxyFinishRequest,
    AppOpsProxyNoteRequest,
    AppOpsQueryOpEntry,
    ATTRIBUTION_CHAIN_ID_NONE,
    ATTRIBUTION_FLAGS_NONE,
    ATTRIBUTION_FLAG_TRUSTED,
    START_TYPE_FAILED,
    START_TYPE_RESUMED,
    START_TYPE_STARTED,
};
pub use operation_watcher::{
    AppOpsActiveChanged,
    AppOpsActiveWatcherCallback,
    AppOpsActiveWatcherRegistration,
    AppOpsNoted,
    AppOpsNotedWatcherCallback,
    AppOpsNotedWatcherRegistration,
    AppOpsOperationWatcherEnvironment,
    AppOpsOperationWatcherError,
    AppOpsOperationWatchers,
    AppOpsStarted,
    AppOpsStartedWatcherCallback,
    AppOpsStartedWatcherRegistration,
};
#[cfg(not(native_services_image))]
pub use operation_watcher::{AppOpsOperationWatcherDiagnostic};
pub use owner::{
    AppOpsModeAuthority,
    AppOpsModeOwner,
    AppOpsOwnerError,
    AppOpsResetChange,
    AppOpsResetEnvironment,
    AppOpsResetRequest,
    AppOpsResetResult,
    AppOpsVerifiedCheck,
};
#[cfg(not(native_services_image))]
pub use owner::{AppOpsOwnerDiagnostic};
pub use restriction::{
    is_restricted_due_to_suspend,
    AppOpsPackageTags,
    AppOpsRestrictionAuthority,
    AppOpsRestrictionBypass,
    AppOpsRestrictionError,
};
#[cfg(not(native_services_image))]
pub use restriction::{AppOpsRestrictionDiagnostic};
pub use role_consumer::RoleServiceAppOpsSource;
pub use runtime_sampling::{
    AppOpsRarelyUsedPackages,
    AppOpsRarelyUsedPackagesInitializer,
    AppOpsRuntimeAccessMessage,
    AppOpsRuntimeSampling,
    AppOpsRuntimeSamplingEnvironment,
    AppOpsSamplingConfig,
};
#[cfg(not(native_services_image))]
pub use runtime_sampling::{
    AppOpsRuntimeSamplingDiagnostic,
    AppOpsRuntimeSamplingError,
    AppOpsRuntimeSamplingRandom,
    SystemAppOpsRuntimeSamplingRandom,
    RARELY_USED_PACKAGES_INITIALIZATION_DELAY_MILLIS,
    SAMPLING_STRATEGY_BOOT_TIME_SAMPLING,
    SAMPLING_STRATEGY_DEFAULT,
    SAMPLING_STRATEGY_RARELY_USED,
    SAMPLING_STRATEGY_UNIFORM,
    SAMPLING_STRATEGY_UNIFORM_OPS,
};
pub use uid_state::{
    AppOpsUidStateCallbackError,
    AppOpsUidStateDiagnostic,
    AppOpsUidStateEnvironment,
    AppOpsUidStateSettleTimes,
    AppOpsUidStateTracker,
};
#[cfg(not(native_services_image))]
pub use uid_state::{
    process_state_to_uid_state,
    AppOpsUidStateChangedCallback,
    PROCESS_CAPABILITY_FOREGROUND_CAMERA,
    PROCESS_CAPABILITY_FOREGROUND_LOCATION,
    PROCESS_CAPABILITY_FOREGROUND_MICROPHONE,
    PROCESS_CAPABILITY_NONE,
    PROCESS_STATE_BOUND_FOREGROUND_SERVICE,
    PROCESS_STATE_BOUND_TOP,
    PROCESS_STATE_FOREGROUND_SERVICE,
    PROCESS_STATE_NONEXISTENT,
    PROCESS_STATE_PERSISTENT_UI,
    PROCESS_STATE_RECEIVER,
    PROCESS_STATE_TOP,
    PROCESS_STATE_UNKNOWN,
    UID_STATE_BACKGROUND,
    UID_STATE_CACHED,
    UID_STATE_FOREGROUND,
    UID_STATE_FOREGROUND_SERVICE,
    UID_STATE_PERSISTENT,
    UID_STATE_TOP,
};

/// Android 14's normal AppOps mode write delay.
pub const WRITE_DELAY_MILLIS: u64 = 30 * 60 * 1_000;
/// Android 14's fast AppOps mode write delay.
pub const FAST_WRITE_DELAY_MILLIS: u64 = 10 * 1_000;

/// Submission boundary to the process-shared AsyncTask-equivalent executor.
///
/// Implementations must enqueue and return; they must not serialize or write AppOps state on the
/// ActivityManager owner thread. Executor construction, pool sizing, naming, and lifecycle belong
/// to the shared Native process host, not AppOps.
pub trait AppOpsAsyncWriteSubmitter: Send + Sync {
    /// Asynchronously submits one snapshot-and-persist request.
    fn submit_appops_async_write(&self) -> Result<(), String>;
}

/// Submission boundary for `appops_accesses.xml` I/O on the same process-shared
/// AsyncTask-equivalent executor used by the mode authority.
pub trait AppOpsRecentAccessWriteSubmitter: Send + Sync {
    /// Asynchronously submits one recent-access snapshot-and-persist request.
    fn submit_appops_recent_access_async_write(&self) -> Result<(), String>;
}

trait AppOpsUidStateEventSink: Send + Sync {
    fn commit_uid_state_if_due(&self, uid: u32, generation: u64) -> Result<(), String>;
    fn notify_uid_state_changed(&self, transition: UidStateTransition) -> Result<(), String>;
}

trait AppOpsModeWatcherEventSink: Send + Sync {
    fn dispatch_mode_watcher_notification(&self, notification_id: u64)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

trait AppOpsOperationWatcherEventSink: Send + Sync {
    fn dispatch_operation_watcher_notification(&self, notification_id: u64) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

trait AppOpsOperationEventSink: Send + Sync {
    // AppOpsService creates/retains UidState for every committed UID-mode mutation, including
    // MODE_ERRORED where no running-operation pause/resume is performed.
    fn on_uid_mode_edited(&self, uid: u32) -> Result<(), String>;

    // UID-specific mode and UID-state calls originate in AppOpsModeOwner while its shared
    // transaction gate is held. The sink must not reacquire that gate. User restriction updates
    // arrive later through the ActivityManager owner queue and acquire the gate in the public owner path.
    fn update_started_op_mode_for_uid(
        &self,
        code: u32,
        restricted: bool,
        uid: u32,
    ) -> Result<(), String>;
    fn update_started_op_mode_for_user(
        &self,
        code: u32,
        restricted: bool,
        user_id: i32,
    ) -> Result<(), String>;
    fn on_uid_state_changed(&self, uid: u32) -> Result<(), String>;
    fn on_package_mode_edited(
        &self,
        code: u32,
        uid: u32,
        package_name: &str,
        changed: bool,
        is_default: bool,
    ) -> Result<(), String>;
}

trait AppOpsRuntimeSamplingEventSink: Send + Sync {
    fn initialize_runtime_sampling(self: Arc<Self>) -> Result<(), String>;
    fn resample_runtime_sampling(&self) -> Result<(), String>;
}

trait AppOpsHistoryEventSink: Send + Sync {
    fn clear_history(&self, request_id: u64) -> Result<(), String>;
}

trait AppOpsHistoricalQueryEventSink: Send + Sync {
    fn dispatch_historical_query(&self, request_id: u64) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    fn cancel_historical_query(&self, request_id: u64);
}

/// Narrow owner connector to AppOps `HistoricalRegistry`; it owns no execution context.
pub trait AppOpsHistoricalRegistry: Send + Sync {
    /// Records one allowed note/start in aggregate history and, when configured, discrete history.
    #[allow(clippy::too_many_arguments)]
    fn increment_op_accessed_count(
        &self,
        op_code: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        uid_state: i32,
        flags: u32,
        access_time_millis: i64,
        attribution_flags: u32,
        attribution_chain_id: i32,
    );
    /// Records one rejected note/start in aggregate history.
    fn increment_op_rejected(
        &self,
        op_code: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        uid_state: i32,
        flags: u32,
    );
    /// Adds one completed running segment to aggregate and configured discrete history.
    #[allow(clippy::too_many_arguments)]
    fn increase_op_access_duration(
        &self,
        op_code: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        uid_state: i32,
        flags: u32,
        event_start_time_millis: i64,
        increment_millis: i64,
        attribution_flags: u32,
        attribution_chain_id: i32,
    );
    /// Clears history for one removed package on the ActivityManager owner thread.
    fn clear_history(&self, uid: u32, package_name: &str);
    /// Persists and clears discrete history after a successful recent-access file write.
    fn write_and_clear_discrete_history(&self);
    /// Flushes/stops HistoricalRegistry during AppOps shutdown.
    fn shutdown(&self);
}

impl<F> AppOpsAsyncWriteSubmitter for F
where
    F: Fn() -> Result<(), String> + Send + Sync,
{
    fn submit_appops_async_write(&self) -> Result<(), String> {
        self()
    }
}

impl<F> AppOpsRecentAccessWriteSubmitter for F
where
    F: Fn() -> Result<(), String> + Send + Sync,
{
    fn submit_appops_recent_access_async_write(&self) -> Result<(), String> {
        self()
    }
}

/// Asynchronous AppOps ActivityManager-queue diagnostic retained by the owner.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsActivityManagerDiagnostic {
    /// The shared AsyncTask-equivalent executor rejected a due write request.
    WriteSubmissionFailed(String),
    /// The shared executor rejected a due recent-access write request.
    RecentAccessWriteSubmissionFailed(String),
    /// A UID-state settle or notification callback could not reach its bound owner.
    UidStateDispatchFailed(String),
    /// A mode-watcher notification could not reach its bound owner.
    ModeWatcherDispatchFailed(String),
    /// An active/started/noted watcher notification could not reach its bound owner.
    OperationWatcherDispatchFailed(String),
    /// A restriction-triggered started-op pause/resume event could not reach its owner.
    StartedOperationDispatchFailed(String),
    /// A runtime-message sampling event could not reach its owner.
    RuntimeSamplingDispatchFailed(String),
    /// A package-removal HistoricalRegistry clear could not reach its bound owner.
    HistoryDispatchFailed(String),
    /// libutils Looper returned `POLL_ERROR`.
    PollFailed,
}

/// Error returned by the AppOps ActivityManager owner typed queue.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppOpsActivityManagerQueueError {
    /// Queue shutdown has started.
    QueueClosed,
    /// The attached ActivityManager owner libutils Looper has been released.
    LooperUnavailable,
    /// Dispatch was attempted from a thread other than the attached ActivityManager owner thread.
    WrongThread,
    /// libutils Looper returned `POLL_ERROR`.
    PollFailed,
}

impl fmt::Display for AppOpsActivityManagerQueueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QueueClosed => formatter.write_str("AppOps ActivityManager queue has quit"),
            Self::LooperUnavailable => {
                formatter.write_str("ActivityManager owner Looper is unavailable")
            }
            Self::WrongThread => {
                formatter.write_str("AppOps queue dispatched off ActivityManager owner")
            }
            Self::PollFailed => formatter.write_str("ActivityManager owner Looper poll failed"),
        }
    }
}

impl std::error::Error for AppOpsActivityManagerQueueError {}

/// Result of one AppOps ActivityManager-loop poll/dispatch iteration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppOpsActivityManagerPollResult {
    /// One due write event was submitted.
    Dispatched,
    /// libutils woke without a due AppOps write event.
    Woken,
    /// Queue shutdown completed.
    Quit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ActivityManagerEvent {
    ModeWriteDue,
    RecentAccessWriteDue,
    UidStateCommitDue {
        uid: u32,
        generation: u64,
    },
    UidStateChanged(UidStateTransition),
    ModeWatcherNotify {
        notification_id: u64,
    },
    OperationWatcherNotify {
        notification_id: u64,
    },
    StartedOpModeForUser {
        code: u32,
        restricted: bool,
        user_id: i32,
    },
    RuntimeSamplingInitialize,
    RuntimeSamplingResample,
    HistoryClear {
        request_id: u64,
    },
    HistoricalQuery {
        request_id: u64,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct UidStateTransition {
    uid: u32,
    uid_state: i32,
    foreground_mode_may_change: bool,
}

const WHAT_MODE_WRITE: i32 = 1;
const WHAT_RECENT_ACCESS_WRITE: i32 = 2;
const WHAT_UID_STATE_COMMIT: i32 = 3;
const WHAT_UID_STATE_CHANGED: i32 = 4;
const WHAT_MODE_WATCHER: i32 = 5;
const WHAT_OPERATION_WATCHER: i32 = 6;
const WHAT_STARTED_OP_MODE: i32 = 7;
const WHAT_RUNTIME_SAMPLING_INITIALIZE: i32 = 8;
const WHAT_RUNTIME_SAMPLING_RESAMPLE: i32 = 9;
const WHAT_HISTORY_CLEAR: i32 = 10;
const WHAT_HISTORICAL_QUERY: i32 = 11;

#[derive(Default)]
struct QueueState {
    mode_write_scheduled: bool,
    mode_fast_write_scheduled: bool,
    recent_access_write_scheduled: bool,
    recent_access_fast_write_scheduled: bool,
    uid_state_commits: BTreeMap<(u32, u64), CallbackToken>,
    historical_queries: BTreeSet<u64>,
    pending_events: usize,
    dispatched_events: u64,
    quitting: bool,
    diagnostics: Vec<AppOpsActivityManagerDiagnostic>,
}

struct ActivityManagerQueueShared {
    queue: Mutex<QueueState>,
    async_write_submitter: Mutex<Option<Arc<dyn AppOpsAsyncWriteSubmitter>>>,
    recent_access_write_submitter: Mutex<Option<Arc<dyn AppOpsRecentAccessWriteSubmitter>>>,
    uid_state_sink: Mutex<Option<Weak<dyn AppOpsUidStateEventSink>>>,
    mode_watcher_sink: Mutex<Option<Weak<dyn AppOpsModeWatcherEventSink>>>,
    operation_watcher_sink: Mutex<Option<Weak<dyn AppOpsOperationWatcherEventSink>>>,
    operation_owner_sink: Mutex<Option<Weak<dyn AppOpsOperationEventSink>>>,
    runtime_sampling_sink: Mutex<Option<Weak<dyn AppOpsRuntimeSamplingEventSink>>>,
    history_sink: Mutex<Option<Weak<dyn AppOpsHistoryEventSink>>>,
    historical_query_sink: Mutex<Option<Weak<dyn AppOpsHistoricalQueryEventSink>>>,
}

/// Cloneable producer for AppOps delayed-write events targeting ActivityManager owner.
#[derive(Clone)]
pub struct AppOpsActivityManagerQueueHandle {
    shared: Arc<ActivityManagerQueueShared>,
    handler: TypedHandler<ActivityManagerEvent>,
    owner_token: ObjectToken,
}

impl AppOpsActivityManagerQueueHandle {
    /// Schedules at most one write for 30 minutes after the first normal mutation.
    pub fn schedule_write(&self) -> Result<(), AppOpsActivityManagerQueueError> {
        self.schedule_write_after(WRITE_DELAY_MILLIS, false)
    }

    /// Replaces a normal write with one fast write due after 10 seconds.
    pub fn schedule_fast_write(&self) -> Result<(), AppOpsActivityManagerQueueError> {
        self.schedule_write_after(FAST_WRITE_DELAY_MILLIS, true)
    }

    /// Whether any delayed AppOps mode write is currently queued.
    pub fn is_write_scheduled(&self) -> bool {
        lock_unpoisoned(&self.shared.queue).mode_write_scheduled
    }

    /// Whether the queued write is the fast 10-second variant.
    pub fn is_fast_write_scheduled(&self) -> bool {
        lock_unpoisoned(&self.shared.queue).mode_fast_write_scheduled
    }

    /// Removes the delayed write callback and clears both AOSP scheduled flags.
    pub fn cancel_write(&self) -> bool {
        let mut queue = lock_unpoisoned(&self.shared.queue);
        let scheduled = queue.mode_write_scheduled;
        queue.mode_write_scheduled = false;
        queue.mode_fast_write_scheduled = false;
        let removed = self
            .handler
            .handler()
            .remove_messages_with_token(WHAT_MODE_WRITE, Some(self.owner_token))
            .unwrap_or(0);
        queue.pending_events = queue.pending_events.saturating_sub(removed);
        scheduled
    }

    /// Schedules at most one recent-access write for 30 minutes after the first edit lookup.
    pub fn schedule_recent_access_write(&self) -> Result<(), AppOpsActivityManagerQueueError> {
        self.schedule_recent_access_write_after(WRITE_DELAY_MILLIS, false)
    }

    /// Replaces a normal recent-access write with one due after 10 seconds.
    pub fn schedule_fast_recent_access_write(&self) -> Result<(), AppOpsActivityManagerQueueError> {
        self.schedule_recent_access_write_after(FAST_WRITE_DELAY_MILLIS, true)
    }

    /// Whether any delayed recent-access write is currently queued.
    pub fn is_recent_access_write_scheduled(&self) -> bool {
        lock_unpoisoned(&self.shared.queue).recent_access_write_scheduled
    }

    /// Whether the queued recent-access write is the fast 10-second variant.
    pub fn is_fast_recent_access_write_scheduled(&self) -> bool {
        lock_unpoisoned(&self.shared.queue).recent_access_fast_write_scheduled
    }

    /// Removes the delayed recent-access callback and clears both AOSP scheduled flags.
    pub fn cancel_recent_access_write(&self) -> bool {
        let mut queue = lock_unpoisoned(&self.shared.queue);
        let scheduled = queue.recent_access_write_scheduled;
        queue.recent_access_write_scheduled = false;
        queue.recent_access_fast_write_scheduled = false;
        let removed = self
            .handler
            .handler()
            .remove_messages_with_token(WHAT_RECENT_ACCESS_WRITE, Some(self.owner_token))
            .unwrap_or(0);
        queue.pending_events = queue.pending_events.saturating_sub(removed);
        scheduled
    }

    /// Binds the owner-specific recent-access task producer to the process-shared executor.
    pub fn bind_recent_access_write_submitter(
        &self,
        submitter: Arc<dyn AppOpsRecentAccessWriteSubmitter>,
    ) -> Result<(), &'static str> {
        let mut slot = lock_unpoisoned(&self.shared.recent_access_write_submitter);
        if slot.is_some() {
            return Err("AppOps recent-access write submitter is already bound");
        }
        *slot = Some(submitter);
        Ok(())
    }

    /// Drains retained asynchronous diagnostics.
    pub fn drain_diagnostics(&self) -> Vec<AppOpsActivityManagerDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.shared.queue).diagnostics)
    }

    /// Stops only this AppOps attachment and leaves the AMS-owned Looper running.
    pub fn quit(&self, safely: bool) {
        let cancelled_queries = {
            let mut queue = lock_unpoisoned(&self.shared.queue);
            if queue.quitting {
                Vec::new()
            } else {
                queue.quitting = true;
                let cancelled = queue.historical_queries.iter().copied().collect::<Vec<_>>();
                queue.historical_queries.clear();
                queue.uid_state_commits.clear();
                queue.mode_write_scheduled = false;
                queue.mode_fast_write_scheduled = false;
                queue.recent_access_write_scheduled = false;
                queue.recent_access_fast_write_scheduled = false;
                let _ = safely;
                let removed = self
                    .handler
                    .handler()
                    .remove_callbacks_and_messages(Some(self.owner_token))
                    .unwrap_or(0);
                queue.pending_events = queue.pending_events.saturating_sub(removed);
                cancelled
            }
        };
        cancel_historical_queries(&self.shared, cancelled_queries);
    }

    /// Cancels this AppOps attachment's callbacks and returns the writes that shutdown must
    /// flush synchronously. The shared AMS Looper remains owned and alive outside AppOps.
    pub fn take_pending_writes_for_shutdown(
        &self,
    ) -> Result<AppOpsPendingWrites, AppOpsActivityManagerQueueError> {
        let (pending, cancelled_queries) = {
            let mut queue = lock_unpoisoned(&self.shared.queue);
            let pending = AppOpsPendingWrites {
                modes: queue.mode_write_scheduled,
                recent_accesses: queue.recent_access_write_scheduled,
            };
            let cancelled_queries = queue.historical_queries.iter().copied().collect::<Vec<_>>();
            queue.historical_queries.clear();
            queue.uid_state_commits.clear();
            queue.quitting = true;
            queue.mode_write_scheduled = false;
            queue.mode_fast_write_scheduled = false;
            queue.recent_access_write_scheduled = false;
            queue.recent_access_fast_write_scheduled = false;
            let removed = self
                .handler
                .handler()
                .remove_callbacks_and_messages(Some(self.owner_token))
                .unwrap_or(0);
            queue.pending_events = queue.pending_events.saturating_sub(removed);
            (pending, cancelled_queries)
        };
        cancel_historical_queries(&self.shared, cancelled_queries);
        Ok(pending)
    }

    fn schedule_write_after(
        &self,
        delay_millis: u64,
        fast: bool,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        let mut queue = lock_unpoisoned(&self.shared.queue);
        self.schedule_mode_write_locked(&mut queue, delay_millis, fast)
    }

    fn schedule_recent_access_write_after(
        &self,
        delay_millis: u64,
        fast: bool,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        let mut queue = lock_unpoisoned(&self.shared.queue);
        self.schedule_recent_access_write_locked(&mut queue, delay_millis, fast)
    }

    pub(crate) fn schedule_reset_writes(
        &self,
        mode_changed: bool,
        package_runtime_changed: bool,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        if !mode_changed && !package_runtime_changed {
            return Ok(());
        }
        let mut queue = lock_unpoisoned(&self.shared.queue);
        if mode_changed {
            self.schedule_mode_write_locked(&mut queue, WRITE_DELAY_MILLIS, false)?;
        }
        if package_runtime_changed {
            self.schedule_recent_access_write_locked(&mut queue, FAST_WRITE_DELAY_MILLIS, true)?;
        }
        Ok(())
    }

    pub(crate) fn schedule_removal_writes(
        &self,
        mode_changed: bool,
        recent_access_changed: bool,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        if !mode_changed && !recent_access_changed {
            return Ok(());
        }
        let mut queue = lock_unpoisoned(&self.shared.queue);
        if mode_changed {
            self.schedule_mode_write_locked(&mut queue, FAST_WRITE_DELAY_MILLIS, true)?;
        }
        if recent_access_changed {
            self.schedule_recent_access_write_locked(&mut queue, FAST_WRITE_DELAY_MILLIS, true)?;
        }
        Ok(())
    }

    fn bind_uid_state_sink(
        &self,
        sink: Weak<dyn AppOpsUidStateEventSink>,
    ) -> Result<(), &'static str> {
        let mut slot = lock_unpoisoned(&self.shared.uid_state_sink);
        if slot.as_ref().and_then(Weak::upgrade).is_some() {
            return Err("AppOps UID-state sink is already bound");
        }
        *slot = Some(sink);
        Ok(())
    }

    fn bind_mode_watcher_sink(
        &self,
        sink: Weak<dyn AppOpsModeWatcherEventSink>,
    ) -> Result<(), &'static str> {
        let mut slot = lock_unpoisoned(&self.shared.mode_watcher_sink);
        if slot.as_ref().and_then(Weak::upgrade).is_some() {
            return Err("AppOps mode-watcher sink is already bound");
        }
        *slot = Some(sink);
        Ok(())
    }

    fn bind_operation_watcher_sink(
        &self,
        sink: Weak<dyn AppOpsOperationWatcherEventSink>,
    ) -> Result<(), &'static str> {
        let mut slot = lock_unpoisoned(&self.shared.operation_watcher_sink);
        if slot.as_ref().and_then(Weak::upgrade).is_some() {
            return Err("AppOps operation-watcher sink is already bound");
        }
        *slot = Some(sink);
        Ok(())
    }

    fn bind_operation_owner_sink(
        &self,
        sink: Weak<dyn AppOpsOperationEventSink>,
    ) -> Result<(), &'static str> {
        let mut slot = lock_unpoisoned(&self.shared.operation_owner_sink);
        if slot.as_ref().and_then(Weak::upgrade).is_some() {
            return Err("AppOps started-operation sink is already bound");
        }
        *slot = Some(sink);
        Ok(())
    }

    fn bind_runtime_sampling_sink(
        &self,
        sink: Weak<dyn AppOpsRuntimeSamplingEventSink>,
    ) -> Result<(), &'static str> {
        let mut slot = lock_unpoisoned(&self.shared.runtime_sampling_sink);
        if slot.as_ref().and_then(Weak::upgrade).is_some() {
            return Err("AppOps runtime-sampling sink is already bound");
        }
        *slot = Some(sink);
        Ok(())
    }

    fn bind_history_sink(
        &self,
        sink: Weak<dyn AppOpsHistoryEventSink>,
    ) -> Result<(), &'static str> {
        let mut slot = lock_unpoisoned(&self.shared.history_sink);
        if slot.as_ref().and_then(Weak::upgrade).is_some() {
            return Err("AppOps history sink is already bound");
        }
        *slot = Some(sink);
        Ok(())
    }

    fn bind_historical_query_sink(
        &self,
        sink: Weak<dyn AppOpsHistoricalQueryEventSink>,
    ) -> Result<(), &'static str> {
        let mut slot = lock_unpoisoned(&self.shared.historical_query_sink);
        if slot.as_ref().and_then(Weak::upgrade).is_some() {
            return Err("AppOps historical-query sink is already bound");
        }
        *slot = Some(sink);
        Ok(())
    }

    fn enqueue_uid_state_commit_after(
        &self,
        uid: u32,
        generation: u64,
        delay_millis: u64,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        let mut queue = lock_unpoisoned(&self.shared.queue);
        if queue.quitting {
            return Err(AppOpsActivityManagerQueueError::QueueClosed);
        }
        if let Some(previous) = queue.uid_state_commits.remove(&(uid, generation)) {
            let removed = self
                .handler
                .handler()
                .remove_callbacks(previous, Some(self.owner_token));
            queue.pending_events = queue.pending_events.saturating_sub(removed);
        }
        let callback = CallbackToken::new();
        let deadline_millis = self.now_millis().saturating_add(delay_millis);
        self.send_locked(
            &mut queue,
            deadline_millis,
            ActivityManagerEvent::UidStateCommitDue { uid, generation },
            Some(callback),
        )?;
        queue.uid_state_commits.insert((uid, generation), callback);
        Ok(())
    }

    fn enqueue_uid_state_changed(
        &self,
        transition: UidStateTransition,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        self.enqueue_event(
            self.now_millis(),
            ActivityManagerEvent::UidStateChanged(transition),
        )
    }

    fn enqueue_mode_watcher_notification(
        &self,
        notification_id: u64,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        self.enqueue_event(
            self.now_millis(),
            ActivityManagerEvent::ModeWatcherNotify { notification_id },
        )
    }

    fn enqueue_operation_watcher_notification(
        &self,
        notification_id: u64,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        self.enqueue_event(
            self.now_millis(),
            ActivityManagerEvent::OperationWatcherNotify { notification_id },
        )
    }

    fn enqueue_started_op_mode_for_user(
        &self,
        code: u32,
        restricted: bool,
        user_id: i32,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        self.enqueue_event(
            self.now_millis(),
            ActivityManagerEvent::StartedOpModeForUser {
                code,
                restricted,
                user_id,
            },
        )
    }

    fn enqueue_runtime_sampling_initialization(
        &self,
        delay_millis: u64,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        self.enqueue_event(
            self.now_millis().saturating_add(delay_millis),
            ActivityManagerEvent::RuntimeSamplingInitialize,
        )
    }

    fn enqueue_runtime_sampling_resample(&self) -> Result<(), AppOpsActivityManagerQueueError> {
        self.enqueue_event(
            self.now_millis(),
            ActivityManagerEvent::RuntimeSamplingResample,
        )
    }

    fn enqueue_history_clear(
        &self,
        request_id: u64,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        self.enqueue_event(
            self.now_millis(),
            ActivityManagerEvent::HistoryClear { request_id },
        )
    }

    fn enqueue_historical_query(
        &self,
        request_id: u64,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        self.enqueue_event(
            self.now_millis(),
            ActivityManagerEvent::HistoricalQuery { request_id },
        )
    }

    fn enqueue_event(
        &self,
        deadline_millis: u64,
        event: ActivityManagerEvent,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        let mut queue = lock_unpoisoned(&self.shared.queue);
        if queue.quitting {
            return Err(AppOpsActivityManagerQueueError::QueueClosed);
        }
        if let ActivityManagerEvent::HistoricalQuery { request_id } = event {
            queue.historical_queries.insert(request_id);
        }
        if let Err(error) = self.send_locked(&mut queue, deadline_millis, event, None) {
            if let ActivityManagerEvent::HistoricalQuery { request_id } = event {
                queue.historical_queries.remove(&request_id);
            }
            return Err(error);
        }
        Ok(())
    }

    fn cancel_uid_state_commit(&self, uid: u32, generation: u64) -> bool {
        let mut queue = lock_unpoisoned(&self.shared.queue);
        let Some(callback) = queue.uid_state_commits.remove(&(uid, generation)) else {
            return false;
        };
        let removed = self
            .handler
            .handler()
            .remove_callbacks(callback, Some(self.owner_token));
        queue.pending_events = queue.pending_events.saturating_sub(removed);
        removed != 0
    }

    #[cfg(test)]
    fn has_uid_state_commit(&self, uid: u32, generation: u64) -> bool {
        lock_unpoisoned(&self.shared.queue)
            .uid_state_commits
            .contains_key(&(uid, generation))
    }

    fn now_millis(&self) -> u64 {
        SystemUptimeClock.uptime_millis()
    }

    #[cfg(test)]
    pub(crate) fn schedule_write_after_for_test(
        &self,
        delay_millis: u64,
        fast: bool,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        self.schedule_write_after(delay_millis, fast)
    }

    #[cfg(test)]
    pub(crate) fn schedule_recent_access_write_after_for_test(
        &self,
        delay_millis: u64,
        fast: bool,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        self.schedule_recent_access_write_after(delay_millis, fast)
    }

    fn schedule_mode_write_locked(
        &self,
        queue: &mut QueueState,
        delay_millis: u64,
        fast: bool,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        if (fast && queue.mode_fast_write_scheduled) || (!fast && queue.mode_write_scheduled) {
            return Ok(());
        }
        if fast && queue.mode_write_scheduled {
            let removed = self
                .handler
                .handler()
                .remove_messages_with_token(WHAT_MODE_WRITE, Some(self.owner_token))
                .unwrap_or(0);
            queue.pending_events = queue.pending_events.saturating_sub(removed);
        }
        queue.mode_write_scheduled = true;
        queue.mode_fast_write_scheduled = fast;
        let deadline = self.now_millis().saturating_add(delay_millis);
        self.post_write_locked(queue, deadline, ActivityManagerEvent::ModeWriteDue)
    }

    fn schedule_recent_access_write_locked(
        &self,
        queue: &mut QueueState,
        delay_millis: u64,
        fast: bool,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        if (fast && queue.recent_access_fast_write_scheduled)
            || (!fast && queue.recent_access_write_scheduled)
        {
            return Ok(());
        }
        if fast && queue.recent_access_write_scheduled {
            let removed = self
                .handler
                .handler()
                .remove_messages_with_token(WHAT_RECENT_ACCESS_WRITE, Some(self.owner_token))
                .unwrap_or(0);
            queue.pending_events = queue.pending_events.saturating_sub(removed);
        }
        queue.recent_access_write_scheduled = true;
        queue.recent_access_fast_write_scheduled = fast;
        let deadline = self.now_millis().saturating_add(delay_millis);
        self.post_write_locked(queue, deadline, ActivityManagerEvent::RecentAccessWriteDue)
    }

    // Both original write schedulers ignore Handler.postDelayed's false result. Keep flags
    // set on rejection, but count only messages actually queued. Other sends keep their own
    // contracts; this is not a blanket conversion of Handler errors to successful delivery.
    fn post_write_locked(&self, queue: &mut QueueState, deadline: u64,
        event: ActivityManagerEvent) -> Result<(), AppOpsActivityManagerQueueError> {
        if queue.quitting { return Ok(()); }
        let options = MessageOptions {
            what: event_what(event), object_token: Some(self.owner_token),
            ..MessageOptions::default()
        };
        match self.handler.send_at_time(event, deadline, options) {
            Ok(()) => queue.pending_events = queue.pending_events.saturating_add(1),
            Err(HandlerError::QueueClosed) => {}
            Err(error) => return Err(map_handler_error(error)),
        }
        Ok(())
    }

    fn send_locked(
        &self,
        queue: &mut QueueState,
        deadline_millis: u64,
        event: ActivityManagerEvent,
        callback_token: Option<CallbackToken>,
    ) -> Result<(), AppOpsActivityManagerQueueError> {
        let options = MessageOptions {
            what: event_what(event),
            object_token: Some(self.owner_token),
            callback_token,
            ..MessageOptions::default()
        };
        self.handler
            .send_at_time(event, deadline_millis, options)
            .map_err(map_handler_error)?;
        queue.pending_events = queue.pending_events.saturating_add(1);
        Ok(())
    }
}

/// AppOps adapter attached to an already-existing ActivityManager owner libutils Looper.
pub struct AppOpsActivityManagerQueue {
    shared: Arc<ActivityManagerQueueShared>,
    handler: TypedHandler<ActivityManagerEvent>,
    owner_token: ObjectToken,
    _test_looper: Option<Looper>,
}

/// Delayed persistence callbacks removed for synchronous AppOps shutdown flushing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppOpsPendingWrites {
    /// Whether mode `appops.xml` must be written synchronously.
    pub modes: bool,
    /// Whether recent `appops_accesses.xml` must be written synchronously.
    pub recent_accesses: bool,
}

impl AppOpsActivityManagerQueue {
    /// Attaches AppOps to the real Handler supplied by ActivityManager construction.
    pub fn attach_handler(
        handler: Handler,
        async_write_submitter: Arc<dyn AppOpsAsyncWriteSubmitter>,
    ) -> Self {
        Self::attach_handler_with_test_looper(handler, async_write_submitter, None)
    }

    /// Creates an isolated owner Looper for conformance tests.
    #[cfg(test)]
    #[doc(hidden)]
    pub fn attach_current_thread(
        async_write_submitter: Arc<dyn AppOpsAsyncWriteSubmitter>,
    ) -> io::Result<Self> {
        let looper = Looper::prepare_current_thread()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let handler = Handler::new(&looper);
        Ok(Self::attach_handler_with_test_looper(
            handler,
            async_write_submitter,
            Some(looper),
        ))
    }

    fn attach_handler_with_test_looper(
        handler: Handler,
        async_write_submitter: Arc<dyn AppOpsAsyncWriteSubmitter>,
        test_looper: Option<Looper>,
    ) -> Self {
        let shared = Arc::new(ActivityManagerQueueShared {
            queue: Mutex::new(QueueState::default()),
            async_write_submitter: Mutex::new(Some(async_write_submitter)),
            recent_access_write_submitter: Mutex::new(None),
            uid_state_sink: Mutex::new(None),
            mode_watcher_sink: Mutex::new(None),
            operation_watcher_sink: Mutex::new(None),
            operation_owner_sink: Mutex::new(None),
            runtime_sampling_sink: Mutex::new(None),
            history_sink: Mutex::new(None),
            historical_query_sink: Mutex::new(None),
        });
        let dispatcher: Arc<dyn TypedEventDispatcher<ActivityManagerEvent>> =
            Arc::new(ActivityManagerEventDispatcher {
                shared: Arc::downgrade(&shared),
            });
        let typed_handler = handler.typed(dispatcher);
        Self {
            shared,
            handler: typed_handler,
            owner_token: ObjectToken::new(),
            _test_looper: test_looper,
        }
    }

    /// Returns the cross-thread delayed-write producer.
    pub fn handle(&self) -> AppOpsActivityManagerQueueHandle {
        AppOpsActivityManagerQueueHandle {
            shared: Arc::clone(&self.shared),
            handler: self.handler.clone(),
            owner_token: self.owner_token,
        }
    }

    /// Returns the injected ActivityManager Handler for multi-owner construction tests.
    #[cfg(test)]
    #[doc(hidden)]
    pub fn owner_handler(&self) -> Handler {
        self.handler.handler().clone()
    }

    /// Dispatches all AppOps events currently due without polling.
    #[cfg(test)]
    pub fn dispatch_ready(&self) -> Result<usize, AppOpsActivityManagerQueueError> {
        self.ensure_owner_thread()?;
        let looper = self
            ._test_looper
            .as_ref()
            .ok_or(AppOpsActivityManagerQueueError::LooperUnavailable)?;
        let before = lock_unpoisoned(&self.shared.queue).dispatched_events;
        while let PollResult::Dispatched = looper.poll_once(0).map_err(map_looper_error)? {}
        let after = lock_unpoisoned(&self.shared.queue).dispatched_events;
        Ok(after.saturating_sub(before) as usize)
    }

    /// Polls the attached libutils Looper and dispatches at most one due AppOps event.
    #[cfg(test)]
    pub fn poll_once(
        &self,
        maximum_wait_millis: i32,
    ) -> Result<AppOpsActivityManagerPollResult, AppOpsActivityManagerQueueError> {
        self.ensure_owner_thread()?;
        let (before, quit) = {
            let queue = lock_unpoisoned(&self.shared.queue);
            (
                queue.dispatched_events,
                queue.quitting && queue.pending_events == 0,
            )
        };
        if quit {
            return Ok(AppOpsActivityManagerPollResult::Quit);
        }
        let looper = self
            ._test_looper
            .as_ref()
            .ok_or(AppOpsActivityManagerQueueError::LooperUnavailable)?;
        match looper
            .poll_once(maximum_wait_millis)
            .map_err(map_looper_error)?
        {
            PollResult::Quit => Ok(AppOpsActivityManagerPollResult::Quit),
            PollResult::Woken => Ok(AppOpsActivityManagerPollResult::Woken),
            PollResult::Dispatched => {
                let after = lock_unpoisoned(&self.shared.queue).dispatched_events;
                if after > before {
                    Ok(AppOpsActivityManagerPollResult::Dispatched)
                } else {
                    Ok(AppOpsActivityManagerPollResult::Woken)
                }
            }
        }
    }

    /// Rejects new events and drains only writes due now when `safely` is true.
    pub fn quit(&self, safely: bool) {
        self.handle().quit(safely);
    }

    /// Cancels both owner callbacks for shutdown and reports which authorities need sync flushes.
    pub fn take_pending_writes_for_shutdown(
        &self,
    ) -> Result<AppOpsPendingWrites, AppOpsActivityManagerQueueError> {
        self.handle().take_pending_writes_for_shutdown()
    }

    #[cfg(test)]
    fn ensure_owner_thread(&self) -> Result<(), AppOpsActivityManagerQueueError> {
        if self.handler.handler().is_current_thread() {
            Ok(())
        } else {
            Err(AppOpsActivityManagerQueueError::WrongThread)
        }
    }
}

impl Drop for AppOpsActivityManagerQueue {
    fn drop(&mut self) {
        self.quit(false);
        *lock_unpoisoned(&self.shared.async_write_submitter) = None;
        *lock_unpoisoned(&self.shared.recent_access_write_submitter) = None;
        *lock_unpoisoned(&self.shared.uid_state_sink) = None;
        *lock_unpoisoned(&self.shared.mode_watcher_sink) = None;
        *lock_unpoisoned(&self.shared.operation_watcher_sink) = None;
        *lock_unpoisoned(&self.shared.operation_owner_sink) = None;
        *lock_unpoisoned(&self.shared.runtime_sampling_sink) = None;
        *lock_unpoisoned(&self.shared.history_sink) = None;
        *lock_unpoisoned(&self.shared.historical_query_sink) = None;
    }
}

struct ActivityManagerEventDispatcher {
    shared: Weak<ActivityManagerQueueShared>,
}

impl TypedEventDispatcher<ActivityManagerEvent> for ActivityManagerEventDispatcher {
    fn dispatch(&self, event: ActivityManagerEvent) {
        self.try_dispatch(event).expect("AppOps Handler callback failed");
    }
    fn try_dispatch(&self, event: ActivityManagerEvent) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if let Some(shared) = self.shared.upgrade() {
            dispatch_activity_manager_event(&shared, event)?;
        }
        Ok(())
    }
}

fn event_what(event: ActivityManagerEvent) -> i32 {
    match event {
        ActivityManagerEvent::ModeWriteDue => WHAT_MODE_WRITE,
        ActivityManagerEvent::RecentAccessWriteDue => WHAT_RECENT_ACCESS_WRITE,
        ActivityManagerEvent::UidStateCommitDue { .. } => WHAT_UID_STATE_COMMIT,
        ActivityManagerEvent::UidStateChanged(_) => WHAT_UID_STATE_CHANGED,
        ActivityManagerEvent::ModeWatcherNotify { .. } => WHAT_MODE_WATCHER,
        ActivityManagerEvent::OperationWatcherNotify { .. } => WHAT_OPERATION_WATCHER,
        ActivityManagerEvent::StartedOpModeForUser { .. } => WHAT_STARTED_OP_MODE,
        ActivityManagerEvent::RuntimeSamplingInitialize => WHAT_RUNTIME_SAMPLING_INITIALIZE,
        ActivityManagerEvent::RuntimeSamplingResample => WHAT_RUNTIME_SAMPLING_RESAMPLE,
        ActivityManagerEvent::HistoryClear { .. } => WHAT_HISTORY_CLEAR,
        ActivityManagerEvent::HistoricalQuery { .. } => WHAT_HISTORICAL_QUERY,
    }
}

fn dispatch_activity_manager_event(
    shared: &Arc<ActivityManagerQueueShared>,
    event: ActivityManagerEvent,
) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    let dispatch = {
        let mut queue = lock_unpoisoned(&shared.queue);
        queue.pending_events = queue.pending_events.saturating_sub(1);
        queue.dispatched_events = queue.dispatched_events.wrapping_add(1);
        match event {
            ActivityManagerEvent::ModeWriteDue => {
                queue.mode_write_scheduled = false;
                queue.mode_fast_write_scheduled = false;
            }
            ActivityManagerEvent::RecentAccessWriteDue => {
                queue.recent_access_write_scheduled = false;
                queue.recent_access_fast_write_scheduled = false;
            }
            ActivityManagerEvent::UidStateCommitDue { uid, generation } => {
                queue.uid_state_commits.remove(&(uid, generation));
            }
            ActivityManagerEvent::HistoricalQuery { request_id } => {
                queue.historical_queries.remove(&request_id);
            }
            _ => {}
        }
        !queue.quitting
    };
    if !dispatch {
        if let ActivityManagerEvent::HistoricalQuery { request_id } = event {
            cancel_historical_queries(shared, vec![request_id]);
        }
        return Ok(());
    }

    match event {
        ActivityManagerEvent::ModeWriteDue => {
            let submitter = lock_unpoisoned(&shared.async_write_submitter).clone();
            let result = submitter
                .ok_or_else(|| "AppOps async write submitter was released".to_owned())
                .and_then(|submitter| submitter.submit_appops_async_write());
            record_dispatch_result(shared, result, |error| {
                AppOpsActivityManagerDiagnostic::WriteSubmissionFailed(error)
            });
        }
        ActivityManagerEvent::RecentAccessWriteDue => {
            let submitter = lock_unpoisoned(&shared.recent_access_write_submitter).clone();
            let result = submitter
                .ok_or_else(|| "AppOps recent-access async write submitter was released".to_owned())
                .and_then(|submitter| submitter.submit_appops_recent_access_async_write());
            record_dispatch_result(shared, result, |error| {
                AppOpsActivityManagerDiagnostic::RecentAccessWriteSubmissionFailed(error)
            });
        }
        ActivityManagerEvent::UidStateCommitDue { uid, generation } => {
            let sink = lock_unpoisoned(&shared.uid_state_sink)
                .as_ref()
                .and_then(Weak::upgrade);
            let result = sink
                .ok_or_else(|| "AppOps UID-state sink was released".to_owned())
                .and_then(|sink| sink.commit_uid_state_if_due(uid, generation));
            record_dispatch_result(shared, result, |error| {
                AppOpsActivityManagerDiagnostic::UidStateDispatchFailed(error)
            });
        }
        ActivityManagerEvent::UidStateChanged(transition) => {
            let sink = lock_unpoisoned(&shared.uid_state_sink)
                .as_ref()
                .and_then(Weak::upgrade);
            let result = sink
                .ok_or_else(|| "AppOps UID-state sink was released".to_owned())
                .and_then(|sink| sink.notify_uid_state_changed(transition));
            record_dispatch_result(shared, result, |error| {
                AppOpsActivityManagerDiagnostic::UidStateDispatchFailed(error)
            });
        }
        ActivityManagerEvent::ModeWatcherNotify { notification_id } => {
            let sink = lock_unpoisoned(&shared.mode_watcher_sink)
                .as_ref()
                .and_then(Weak::upgrade);
            sink.ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::NotFound, "AppOps mode-watcher sink was released")))?
                .dispatch_mode_watcher_notification(notification_id)?;
        }
        ActivityManagerEvent::OperationWatcherNotify { notification_id } => {
            let sink = lock_unpoisoned(&shared.operation_watcher_sink)
                .as_ref()
                .and_then(Weak::upgrade);
            sink.ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, "AppOps operation-watcher sink was released")))?
                .dispatch_operation_watcher_notification(notification_id)?;
        }
        ActivityManagerEvent::StartedOpModeForUser {
            code,
            restricted,
            user_id,
        } => {
            let sink = lock_unpoisoned(&shared.operation_owner_sink)
                .as_ref()
                .and_then(Weak::upgrade);
            let result = sink
                .ok_or_else(|| "AppOps started-operation sink was released".to_owned())
                .and_then(|sink| sink.update_started_op_mode_for_user(code, restricted, user_id));
            record_dispatch_result(shared, result, |error| {
                AppOpsActivityManagerDiagnostic::StartedOperationDispatchFailed(error)
            });
        }
        ActivityManagerEvent::RuntimeSamplingInitialize
        | ActivityManagerEvent::RuntimeSamplingResample => {
            let initialize = event == ActivityManagerEvent::RuntimeSamplingInitialize;
            let sink = lock_unpoisoned(&shared.runtime_sampling_sink)
                .as_ref()
                .and_then(Weak::upgrade);
            let result = sink
                .ok_or_else(|| "AppOps runtime-sampling sink was released".to_owned())
                .and_then(|sink| {
                    if initialize {
                        sink.initialize_runtime_sampling()
                    } else {
                        sink.resample_runtime_sampling()
                    }
                });
            record_dispatch_result(shared, result, |error| {
                AppOpsActivityManagerDiagnostic::RuntimeSamplingDispatchFailed(error)
            });
        }
        ActivityManagerEvent::HistoryClear { request_id } => {
            let sink = lock_unpoisoned(&shared.history_sink)
                .as_ref()
                .and_then(Weak::upgrade);
            let result = sink
                .ok_or_else(|| "AppOps history sink was released".to_owned())
                .and_then(|sink| sink.clear_history(request_id));
            record_dispatch_result(shared, result, |error| {
                AppOpsActivityManagerDiagnostic::HistoryDispatchFailed(error)
            });
        }
        ActivityManagerEvent::HistoricalQuery { request_id } => {
            let sink = lock_unpoisoned(&shared.historical_query_sink)
                .as_ref()
                .and_then(Weak::upgrade);
            // HistoricalRegistry runs in this Handler Runnable. Do not turn an exception
            // escaping the registry or a direct RemoteCallback listener into successful
            // dispatch; Looper must see the original producer's failure.
            sink.ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::NotFound,
                    "AppOps historical-query sink was released")))?
                .dispatch_historical_query(request_id)?;
        }
    }
    Ok(())
}

fn record_dispatch_result(
    shared: &ActivityManagerQueueShared,
    result: Result<(), String>,
    diagnostic: impl FnOnce(String) -> AppOpsActivityManagerDiagnostic,
) {
    if let Err(error) = result {
        lock_unpoisoned(&shared.queue)
            .diagnostics
            .push(diagnostic(error));
    }
}

fn cancel_historical_queries(shared: &ActivityManagerQueueShared, request_ids: Vec<u64>) {
    if request_ids.is_empty() {
        return;
    }
    let sink = lock_unpoisoned(&shared.historical_query_sink)
        .as_ref()
        .and_then(Weak::upgrade);
    if let Some(sink) = sink {
        for request_id in request_ids {
            sink.cancel_historical_query(request_id);
        }
    }
}

fn map_handler_error(_: HandlerError) -> AppOpsActivityManagerQueueError {
    AppOpsActivityManagerQueueError::QueueClosed
}

#[cfg(test)]
fn map_looper_error(error: LooperError) -> AppOpsActivityManagerQueueError {
    match error {
        LooperError::WrongThread => AppOpsActivityManagerQueueError::WrongThread,
        _ => AppOpsActivityManagerQueueError::PollFailed,
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

type ClearedCallingIdentity = BinderCallingIdentity;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::Duration;

    #[test]
    fn due_dispatch_clears_flags_before_reentrant_submission() {
        let handle_slot = Arc::new(Mutex::new(None::<AppOpsActivityManagerQueueHandle>));
        let submissions = Arc::new(AtomicUsize::new(0));
        let sink_slot = Arc::clone(&handle_slot);
        let sink_submissions = Arc::clone(&submissions);
        let queue = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(move || {
            sink_submissions.fetch_add(1, Ordering::SeqCst);
            lock_unpoisoned(&sink_slot)
                .as_ref()
                .unwrap()
                .schedule_write()
                .map_err(|error| error.to_string())
        }))
        .unwrap();
        let handle = queue.handle();
        *lock_unpoisoned(&handle_slot) = Some(handle.clone());
        handle.schedule_write_after_for_test(0, false).unwrap();

        assert_eq!(queue.dispatch_ready().unwrap(), 1);
        assert_eq!(submissions.load(Ordering::SeqCst), 1);
        assert!(handle.is_write_scheduled());
        assert!(!handle.is_fast_write_scheduled());
        handle.cancel_write();
    }

    #[test]
    fn shutdown_returns_pending_write_and_write_flags_survive_post_rejection() {
        let queue = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let handle = queue.handle();
        handle.schedule_fast_write().unwrap();
        handle.schedule_recent_access_write().unwrap();
        assert_eq!(
            queue.take_pending_writes_for_shutdown().unwrap(),
            AppOpsPendingWrites {
                modes: true,
                recent_accesses: true,
            }
        );
        assert!(!handle.is_write_scheduled());
        assert!(!handle.is_recent_access_write_scheduled());
        handle.schedule_write().unwrap();
        handle.schedule_fast_recent_access_write().unwrap();
        assert!(handle.is_write_scheduled());
        assert!(handle.is_fast_recent_access_write_scheduled());
        assert_eq!(
            queue.poll_once(0).unwrap(),
            AppOpsActivityManagerPollResult::Quit
        );
    }

    #[test]
    fn submit_failure_is_diagnostic_and_callback_runs_without_queue_lock() {
        let queue = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| {
            Err("shared AsyncTask executor rejected submission".to_owned())
        }))
        .unwrap();
        let handle = queue.handle();
        handle.schedule_write_after_for_test(0, true).unwrap();
        assert_eq!(queue.dispatch_ready().unwrap(), 1);
        assert_eq!(
            handle.drain_diagnostics(),
            vec![AppOpsActivityManagerDiagnostic::WriteSubmissionFailed(
                "shared AsyncTask executor rejected submission".to_owned()
            )]
        );
    }

    #[test]
    fn due_recent_write_uses_its_shared_executor_submission_boundary() {
        let submissions = Arc::new(AtomicUsize::new(0));
        let queue = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let sink_submissions = submissions.clone();
        queue
            .handle()
            .bind_recent_access_write_submitter(Arc::new(move || {
                sink_submissions.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }))
            .unwrap();
        queue
            .handle()
            .schedule_recent_access_write_after_for_test(0, false)
            .unwrap();
        assert_eq!(queue.dispatch_ready().unwrap(), 1);
        assert_eq!(submissions.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn cross_thread_fast_write_wakes_a_poll_blocked_on_the_normal_deadline() {
        let submissions = Arc::new(AtomicUsize::new(0));
        let sink_submissions = Arc::clone(&submissions);
        let queue = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(move || {
            sink_submissions.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }))
        .unwrap();
        let handle = queue.handle();
        handle.schedule_write_after_for_test(2_000, false).unwrap();
        let producer = handle;
        let thread = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            producer.schedule_write_after_for_test(0, true).unwrap();
        });

        assert_eq!(
            queue.poll_once(2_000).unwrap(),
            AppOpsActivityManagerPollResult::Dispatched
        );
        thread.join().unwrap();
        assert_eq!(submissions.load(Ordering::SeqCst), 1);
    }
}
