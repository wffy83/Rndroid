// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOps `HistoricalRegistry` and its adapter to AOSP's process-shared `android.bg` Looper.
//!
//! The queue attaches to the `BackgroundThread` constructed by ActivityManagerService. It owns no
//! thread and carries only AppOps' immediate `MSG_WRITE_PENDING_HISTORY` typed event.

use super::{lock_unpoisoned, AppOpsHistoricalRegistry, AppOpsOperationClock};
use crate::native_appops_state::{
    AppOpsAggregateHistoryFiles, AppOpsDiscreteHistory, AppOpsDiscreteHistoryConfig,
    AppOpsDiscreteHistoryFiles, AppOpsHistoricalDiscreteAccess, AppOpsHistoricalFilter,
    AppOpsHistoricalOps, OP_FLAGS_ALL,
};
use native_framework::native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, Looper, MessageOptions, ObjectToken, TypedEventDispatcher, TypedHandler,
};
#[cfg(test)]
use native_handler_runtime::{LooperError, PollResult};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, Weak};
#[cfg(test)]
use std::thread::{self, ThreadId};
use std::time::Duration;

/// `AppOpsManager.HISTORICAL_MODE_DISABLED`.
pub const HISTORICAL_MODE_DISABLED: i32 = 0;
/// `AppOpsManager.HISTORICAL_MODE_ENABLED_ACTIVE`.
pub const HISTORICAL_MODE_ENABLED_ACTIVE: i32 = 1;
/// `AppOpsManager.HISTORICAL_MODE_ENABLED_PASSIVE`.
pub const HISTORICAL_MODE_ENABLED_PASSIVE: i32 = 2;
/// Android 14's 15-minute base aggregate interval.
pub const DEFAULT_SNAPSHOT_INTERVAL_MILLIS: i64 = 15 * 60 * 1_000;
/// Android 14's logarithmic aggregate interval multiplier.
pub const DEFAULT_COMPRESSION_STEP: i64 = 10;
/// `AppOpsManager.HISTORY_FLAG_AGGREGATE`.
pub const HISTORY_FLAG_AGGREGATE: u32 = 0x1;
/// `AppOpsManager.HISTORY_FLAG_DISCRETE`.
pub const HISTORY_FLAG_DISCRETE: u32 = 0x2;
/// `AppOpsManager.HISTORY_FLAG_GET_ATTRIBUTION_CHAINS`.
pub const HISTORY_FLAG_GET_ATTRIBUTION_CHAINS: u32 = 0x4;

/// Validated owner-local projection of `HistoricalOpsRequest`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsHistoricalQuery {
    /// Requested wall-clock or raw-relative beginning.
    pub begin_time_millis: i64,
    /// Requested wall-clock or raw-relative end; normal queries may use `i64::MAX`.
    pub end_time_millis: i64,
    /// Aggregate/discrete/attribution-chain selection bits.
    pub history_flags: u32,
    /// UID/package/nullable-attribution/op/operation-flag filters.
    pub filter: AppOpsHistoricalFilter,
    /// Indicator-exempt packages used only while choosing a visible chain proxy.
    pub attribution_exempt_packages: BTreeSet<String>,
}

/// One completed HistoricalRegistry query before owner-specific Binder parcel projection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsHistoricalQueryResult {
    /// Aggregate tree with the exact requested result interval.
    pub aggregate: AppOpsHistoricalOps,
    /// Timestamp-coalesced discrete accesses.
    pub discrete_accesses: Vec<AppOpsHistoricalDiscreteAccess>,
}

/// Failure that AOSP maps to argument rejection or an empty callback payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppOpsHistoricalQueryError {
    /// Request times or operation flags violate `HistoricalOpsRequest`.
    InvalidRequest,
    /// Aggregate persistence has not reached `systemReady`.
    PersistenceNotInitialized,
}

impl fmt::Display for AppOpsHistoricalQueryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRequest => formatter.write_str("invalid AppOps historical query"),
            Self::PersistenceNotInitialized => {
                formatter.write_str("AppOps historical persistence is not initialized")
            }
        }
    }
}

impl std::error::Error for AppOpsHistoricalQueryError {}

trait AppOpsBackgroundHistoryEventSink: Send + Sync {
    fn persist_pending_history(&self) -> Result<(), String>;
}

/// Runtime parameters normally sourced from Settings.Global and privacy DeviceConfig.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsHistoricalRegistryConfig {
    /// Aggregate collection mode.
    pub mode: i32,
    /// Youngest aggregate snapshot duration.
    pub base_snapshot_interval_millis: i64,
    /// Logarithmic persistence multiplier.
    pub interval_compression_multiplier: i64,
    /// Discrete timeline parameters.
    pub discrete: AppOpsDiscreteHistoryConfig,
}

impl Default for AppOpsHistoricalRegistryConfig {
    fn default() -> Self {
        Self {
            mode: HISTORICAL_MODE_ENABLED_ACTIVE,
            base_snapshot_interval_millis: DEFAULT_SNAPSHOT_INTERVAL_MILLIS,
            interval_compression_multiplier: DEFAULT_COMPRESSION_STEP,
            discrete: AppOpsDiscreteHistoryConfig::default(),
        }
    }
}

/// Non-fatal owner diagnostics retained for dumps.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsHistoricalRegistryDiagnostic {
    /// Discrete directory construction failed at owner construction.
    DiscreteInitializationFailed(String),
    /// Aggregate persistence initialization or recovery failed at system-ready.
    AggregateInitializationFailed(String),
    /// `android.bg` rejected an immediate persist message.
    BackgroundScheduleFailed(String),
    /// Aggregate history read/rewrite failed.
    AggregatePersistenceFailed(String),
    /// Discrete timeline read/rewrite failed.
    DiscretePersistenceFailed(String),
    /// A live Settings or DeviceConfig read failed after its observer was registered.
    LiveConfigurationUpdateFailed(String),
    /// `APPOP_HISTORY_PARAMETERS` did not contain one complete parseable parameter set.
    BadHistoryParameters(String),
    /// An unrecognized history parameter was ignored as in API 34.
    UnknownHistoryParameter(String),
    /// A discrete operation list was malformed and fell back to API-34 defaults.
    BadDiscreteOpsList(String),
}

/// Diagnostics specific to the shared `android.bg` adapter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsBackgroundThreadDiagnostic {
    /// HistoricalRegistry was released before its queued message ran.
    HistoryOwnerReleased,
    /// HistoricalRegistry reported a dispatch failure.
    HistoryDispatchFailed(String),
    /// libutils Looper returned `POLL_ERROR`.
    PollFailed,
}

/// Error returned by the owner-specific adapter on the shared `android.bg` thread.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppOpsBackgroundThreadQueueError {
    /// Shared adapter shutdown has begun.
    QueueClosed,
    /// The shared `android.bg` Looper was released.
    LooperUnavailable,
    /// Dispatch was attempted off the attached `android.bg` thread.
    WrongThread,
    /// libutils Looper returned `POLL_ERROR`.
    PollFailed,
}

impl fmt::Display for AppOpsBackgroundThreadQueueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QueueClosed => formatter.write_str("AppOps android.bg adapter has quit"),
            Self::LooperUnavailable => formatter.write_str("shared android.bg Looper unavailable"),
            Self::WrongThread => formatter.write_str("AppOps history dispatched off android.bg"),
            Self::PollFailed => formatter.write_str("shared android.bg Looper poll failed"),
        }
    }
}

impl std::error::Error for AppOpsBackgroundThreadQueueError {}

/// Result of one `android.bg` adapter poll.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppOpsBackgroundThreadPollResult {
    /// One pending-history message ran.
    Dispatched,
    /// The process-shared Looper woke without an AppOps event.
    Woken,
    /// Only this adapter has stopped; AMS still owns the shared thread.
    Quit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BackgroundEvent {
    PersistPendingHistory,
}

#[derive(Default)]
struct BackgroundQueueState {
    pending_events: usize,
    dispatched_events: u64,
    quitting: bool,
    diagnostics: Vec<AppOpsBackgroundThreadDiagnostic>,
}

struct BackgroundShared {
    queue: Mutex<BackgroundQueueState>,
    history_sink: Mutex<Option<Weak<dyn AppOpsBackgroundHistoryEventSink>>>,
}

const WHAT_PERSIST_PENDING_HISTORY: i32 = 1;

/// Cross-thread producer for AppOps messages on the process-shared `android.bg` Looper.
#[derive(Clone)]
pub struct AppOpsBackgroundThreadQueueHandle {
    shared: Arc<BackgroundShared>,
    handler: TypedHandler<BackgroundEvent>,
    owner_token: ObjectToken,
}

impl AppOpsBackgroundThreadQueueHandle {
    fn schedule_persist_pending_history(&self) -> Result<(), AppOpsBackgroundThreadQueueError> {
        let mut queue = lock_unpoisoned(&self.shared.queue);
        if queue.quitting {
            return Err(AppOpsBackgroundThreadQueueError::QueueClosed);
        }
        self.handler
            .send(
                BackgroundEvent::PersistPendingHistory,
                MessageOptions {
                    what: WHAT_PERSIST_PENDING_HISTORY,
                    object_token: Some(self.owner_token),
                    ..MessageOptions::default()
                },
            )
            .map_err(map_background_handler_error)?;
        queue.pending_events = queue.pending_events.saturating_add(1);
        Ok(())
    }

    fn cancel_persist_pending_history(&self) -> usize {
        let mut queue = lock_unpoisoned(&self.shared.queue);
        let removed = self
            .handler
            .handler()
            .remove_messages_with_token(WHAT_PERSIST_PENDING_HISTORY, Some(self.owner_token))
            .unwrap_or(0);
        queue.pending_events = queue.pending_events.saturating_sub(removed);
        removed
    }

    fn bind_history_sink(
        &self,
        sink: Weak<dyn AppOpsBackgroundHistoryEventSink>,
    ) -> Result<(), &'static str> {
        let mut slot = lock_unpoisoned(&self.shared.history_sink);
        if slot.as_ref().and_then(Weak::upgrade).is_some() {
            return Err("AppOps android.bg history sink is already bound");
        }
        *slot = Some(sink);
        Ok(())
    }

    /// Number of pending AppOps history messages, exposed for topology/conformance checks.
    pub fn pending_history_messages(&self) -> usize {
        lock_unpoisoned(&self.shared.queue).pending_events
    }

    /// Drains asynchronous adapter diagnostics.
    pub fn drain_diagnostics(&self) -> Vec<AppOpsBackgroundThreadDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.shared.queue).diagnostics)
    }

    /// Stops only this AppOps attachment and leaves the process-shared `android.bg` Looper alive.
    pub fn quit(&self, safely: bool) {
        let mut queue = lock_unpoisoned(&self.shared.queue);
        if !queue.quitting {
            queue.quitting = true;
            let _ = safely;
            let removed = self
                .handler
                .handler()
                .remove_callbacks_and_messages(Some(self.owner_token))
                .unwrap_or(0);
            queue.pending_events = queue.pending_events.saturating_sub(removed);
        }
    }
}

/// AppOps adapter attached to AMS' already-created, background-priority `android.bg` Looper.
pub struct AppOpsBackgroundThreadQueue {
    handle: AppOpsBackgroundThreadQueueHandle,
    _test_looper: Option<Looper>,
}

impl AppOpsBackgroundThreadQueue {
    /// Attaches AppOps history to the real shared Handler returned by BackgroundThread.
    pub fn attach_handler(handler: Handler) -> Self {
        Self::attach_handler_with_test_looper(handler, None)
    }

    /// Creates an isolated owner Looper for conformance tests.
    #[cfg(test)]
    #[doc(hidden)]
    pub fn attach_current_thread() -> io::Result<Self> {
        let looper = Looper::prepare_current_thread()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let handler = Handler::with_options(&looper, false, true);
        Ok(Self::attach_handler_with_test_looper(handler, Some(looper)))
    }

    fn attach_handler_with_test_looper(handler: Handler, test_looper: Option<Looper>) -> Self {
        let shared = Arc::new(BackgroundShared {
            queue: Mutex::new(BackgroundQueueState::default()),
            history_sink: Mutex::new(None),
        });
        let dispatcher: Arc<dyn TypedEventDispatcher<BackgroundEvent>> =
            Arc::new(BackgroundEventDispatcher {
                shared: Arc::downgrade(&shared),
            });
        let typed_handler = handler.typed(dispatcher);
        Self {
            handle: AppOpsBackgroundThreadQueueHandle {
                shared,
                handler: typed_handler,
                owner_token: ObjectToken::new(),
            },
            _test_looper: test_looper,
        }
    }

    /// Returns the typed cross-thread producer.
    pub fn handle(&self) -> AppOpsBackgroundThreadQueueHandle {
        self.handle.clone()
    }

    /// Dispatches every currently queued AppOps history message without polling.
    #[cfg(test)]
    pub fn dispatch_ready(&self) -> Result<usize, AppOpsBackgroundThreadQueueError> {
        self.ensure_owner_thread()?;
        let looper = self
            ._test_looper
            .as_ref()
            .ok_or(AppOpsBackgroundThreadQueueError::LooperUnavailable)?;
        let before = lock_unpoisoned(&self.handle.shared.queue).dispatched_events;
        while let PollResult::Dispatched =
            looper.poll_once(0).map_err(map_background_looper_error)?
        {}
        let after = lock_unpoisoned(&self.handle.shared.queue).dispatched_events;
        Ok(after.saturating_sub(before) as usize)
    }

    /// Polls the shared libutils Looper once and dispatches at most one AppOps message.
    #[cfg(test)]
    pub fn poll_once(
        &self,
        maximum_wait_millis: i32,
    ) -> Result<AppOpsBackgroundThreadPollResult, AppOpsBackgroundThreadQueueError> {
        self.ensure_owner_thread()?;
        let (before, quit) = {
            let queue = lock_unpoisoned(&self.handle.shared.queue);
            (
                queue.dispatched_events,
                queue.quitting && queue.pending_events == 0,
            )
        };
        if quit {
            return Ok(AppOpsBackgroundThreadPollResult::Quit);
        }
        let looper = self
            ._test_looper
            .as_ref()
            .ok_or(AppOpsBackgroundThreadQueueError::LooperUnavailable)?;
        match looper
            .poll_once(maximum_wait_millis)
            .map_err(map_background_looper_error)?
        {
            PollResult::Quit => Ok(AppOpsBackgroundThreadPollResult::Quit),
            PollResult::Woken => Ok(AppOpsBackgroundThreadPollResult::Woken),
            PollResult::Dispatched => {
                let after = lock_unpoisoned(&self.handle.shared.queue).dispatched_events;
                if after > before {
                    Ok(AppOpsBackgroundThreadPollResult::Dispatched)
                } else {
                    Ok(AppOpsBackgroundThreadPollResult::Woken)
                }
            }
        }
    }

    /// Stops only this adapter and never quits or joins AMS' shared background thread.
    pub fn quit(&self, safely: bool) {
        self.handle.quit(safely);
    }

    #[cfg(test)]
    fn ensure_owner_thread(&self) -> Result<(), AppOpsBackgroundThreadQueueError> {
        if self.handle.handler.handler().is_current_thread() {
            Ok(())
        } else {
            Err(AppOpsBackgroundThreadQueueError::WrongThread)
        }
    }
}

impl Drop for AppOpsBackgroundThreadQueue {
    fn drop(&mut self) {
        self.quit(false);
        *lock_unpoisoned(&self.handle.shared.history_sink) = None;
    }
}

struct BackgroundEventDispatcher {
    shared: Weak<BackgroundShared>,
}

impl TypedEventDispatcher<BackgroundEvent> for BackgroundEventDispatcher {
    fn dispatch(&self, event: BackgroundEvent) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let dispatch = {
            let mut queue = lock_unpoisoned(&shared.queue);
            queue.pending_events = queue.pending_events.saturating_sub(1);
            queue.dispatched_events = queue.dispatched_events.wrapping_add(1);
            !queue.quitting
        };
        if !dispatch {
            return;
        }
        match event {
            BackgroundEvent::PersistPendingHistory => {
                let sink = lock_unpoisoned(&shared.history_sink)
                    .as_ref()
                    .and_then(Weak::upgrade);
                let result = sink
                    .ok_or_else(|| "AppOps HistoricalRegistry was released".to_owned())
                    .and_then(|sink| sink.persist_pending_history());
                if let Err(error) = result {
                    let diagnostic = if error == "AppOps HistoricalRegistry was released" {
                        AppOpsBackgroundThreadDiagnostic::HistoryOwnerReleased
                    } else {
                        AppOpsBackgroundThreadDiagnostic::HistoryDispatchFailed(error)
                    };
                    lock_unpoisoned(&shared.queue).diagnostics.push(diagnostic);
                }
            }
        }
    }
}

fn map_background_handler_error(_: HandlerError) -> AppOpsBackgroundThreadQueueError {
    AppOpsBackgroundThreadQueueError::QueueClosed
}

#[cfg(test)]
fn map_background_looper_error(error: LooperError) -> AppOpsBackgroundThreadQueueError {
    match error {
        LooperError::WrongThread => AppOpsBackgroundThreadQueueError::WrongThread,
        _ => AppOpsBackgroundThreadQueueError::PollFailed,
    }
}

/// HistoricalRegistry's RemoteCallback result sink. Direct listeners run synchronously on the
/// original query Handler; only a parceled RemoteCallback catches RemoteException. A listener
/// exception must escape this Handler, retaining its producer, rather than becoming a log entry.
pub trait AppOpsHistoricalQueryCallback: Send + Sync {
    /// Delivers one result, or `None` for AOSP's empty callback Bundle paths.
    fn on_historical_ops(&self, result: Option<AppOpsHistoricalQueryResult>) -> Result<(), CallbackFailure>;
}

impl<F> AppOpsHistoricalQueryCallback for F
where
    F: Fn(Option<AppOpsHistoricalQueryResult>) -> Result<(), CallbackFailure> + Send + Sync,
{
    fn on_historical_ops(&self, result: Option<AppOpsHistoricalQueryResult>) -> Result<(), CallbackFailure> {
        self(result)
    }
}

enum PendingHistoricalQueryKind {
    Normal(AppOpsHistoricalQuery),
    RawDisk(AppOpsHistoricalQuery),
    Empty,
}

struct PendingHistoricalQuery {
    kind: PendingHistoricalQueryKind,
    callback: Arc<dyn AppOpsHistoricalQueryCallback>,
}

#[derive(Default)]
struct HistoricalQueryDispatcherState {
    next_request_id: u64,
    pending: BTreeMap<u64, PendingHistoricalQuery>,
}

/// Owner-local adapter that posts Binder history queries to the AMS foreground Handler position.
///
/// It owns no thread. Requests and strong callback references live only until their typed owner
/// event is dispatched, rejected, cancelled during queue shutdown, or this adapter is dropped.
pub struct AppOpsHistoricalQueryDispatcher {
    authority: Arc<AppOpsHistoricalRegistryAuthority>,
    activity_manager: super::AppOpsActivityManagerQueueHandle,
    state: Mutex<HistoricalQueryDispatcherState>,
}

impl AppOpsHistoricalQueryDispatcher {
    /// Binds one HistoricalRegistry query consumer to the existing AMS owner queue.
    pub fn attach(
        authority: Arc<AppOpsHistoricalRegistryAuthority>,
        activity_manager: super::AppOpsActivityManagerQueueHandle,
    ) -> Result<Arc<Self>, &'static str> {
        let dispatcher = Arc::new(Self {
            authority,
            activity_manager: activity_manager.clone(),
            state: Mutex::new(HistoricalQueryDispatcherState::default()),
        });
        let sink: Arc<dyn super::AppOpsHistoricalQueryEventSink> = dispatcher.clone();
        activity_manager.bind_historical_query_sink(Arc::downgrade(&sink))?;
        Ok(dispatcher)
    }

    /// Posts a normal wall-clock query and returns after queue publication.
    pub fn enqueue(
        &self,
        query: AppOpsHistoricalQuery,
        callback: Arc<dyn AppOpsHistoricalQueryCallback>,
    ) -> Result<(), super::AppOpsActivityManagerQueueError> {
        self.enqueue_kind(PendingHistoricalQueryKind::Normal(query), callback)
    }

    /// Posts a raw-disk TestApi query and returns after queue publication.
    pub fn enqueue_raw_disk(
        &self,
        query: AppOpsHistoricalQuery,
        callback: Arc<dyn AppOpsHistoricalQueryCallback>,
    ) -> Result<(), super::AppOpsActivityManagerQueueError> {
        self.enqueue_kind(PendingHistoricalQueryKind::RawDisk(query), callback)
    }

    /// Posts AOSP's permission-denied empty callback on the same AMS owner queue.
    pub fn enqueue_empty(
        &self,
        callback: Arc<dyn AppOpsHistoricalQueryCallback>,
    ) -> Result<(), super::AppOpsActivityManagerQueueError> {
        self.enqueue_kind(PendingHistoricalQueryKind::Empty, callback)
    }

    /// Number of callbacks retained until AMS owner dispatch, exposed for lifecycle conformance.
    pub fn pending_count(&self) -> usize {
        lock_unpoisoned(&self.state).pending.len()
    }

    fn enqueue_kind(
        &self,
        kind: PendingHistoricalQueryKind,
        callback: Arc<dyn AppOpsHistoricalQueryCallback>,
    ) -> Result<(), super::AppOpsActivityManagerQueueError> {
        let request_id = {
            let mut state = lock_unpoisoned(&self.state);
            state.next_request_id = state.next_request_id.wrapping_add(1).max(1);
            let request_id = state.next_request_id;
            state
                .pending
                .insert(request_id, PendingHistoricalQuery { kind, callback });
            request_id
        };
        if let Err(error) = self.activity_manager.enqueue_historical_query(request_id) {
            let rejected = lock_unpoisoned(&self.state).pending.remove(&request_id);
            // Original Handler.post ignores false and releases its Runnable. Do not retain
            // the query, synthesize an empty result, or destroy callbacks under our data lock.
            drop(rejected);
            return match error {
                super::AppOpsActivityManagerQueueError::QueueClosed => Ok(()),
                error => Err(error),
            };
        }
        Ok(())
    }
}

impl super::AppOpsHistoricalQueryEventSink for AppOpsHistoricalQueryDispatcher {
    fn dispatch_historical_query(&self, request_id: u64) -> Result<(), CallbackFailure> {
        let pending = lock_unpoisoned(&self.state)
            .pending
            .remove(&request_id)
            .ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::NotFound,
                format!("unknown AppOps historical query {request_id}"))))?;
        let result = match pending.kind {
            PendingHistoricalQueryKind::Normal(query) => {
                match self.authority.query_historical_ops(&query) {
                    Ok(result) => Some(result),
                    Err(AppOpsHistoricalQueryError::PersistenceNotInitialized) => None,
                    Err(error) => return Err(CallbackFailure::new(error)),
                }
            }
            PendingHistoricalQueryKind::RawDisk(query) => {
                match self.authority.query_historical_ops_from_disk_raw(&query) {
                    Ok(result) => Some(result),
                    Err(AppOpsHistoricalQueryError::PersistenceNotInitialized) => None,
                    Err(error) => return Err(CallbackFailure::new(error)),
                }
            }
            PendingHistoricalQueryKind::Empty => None,
        };
        pending.callback.on_historical_ops(result)
    }

    fn cancel_historical_query(&self, request_id: u64) {
        let cancelled = lock_unpoisoned(&self.state).pending.remove(&request_id);
        drop(cancelled);
    }
}

struct HistoricalMemoryState {
    mode: i32,
    base_snapshot_interval_millis: i64,
    current: Option<AppOpsHistoricalOps>,
    next_persist_due_time_millis: i64,
    pending_history_offset_millis: i64,
    pending_writes: Vec<AppOpsHistoricalOps>,
    persistence_initialized: bool,
    // DiscreteRegistry.setDebugMode is sticky across ordinary mode changes. Android only clears
    // it from resetHistoryParameters, not when leaving passive mode.
    discrete_debug_mode: bool,
    discrete_config: AppOpsDiscreteHistoryConfig,
    discrete: AppOpsDiscreteHistory,
}

struct HistoricalDiskState {
    aggregate: AppOpsAggregateHistoryFiles,
    discrete_files: AppOpsDiscreteHistoryFiles,
    cached_discrete: Option<AppOpsDiscreteHistory>,
}

/// Native AppOps HistoricalRegistry authority. It owns state and files, never an execution context.
pub struct AppOpsHistoricalRegistryAuthority {
    memory: Mutex<HistoricalMemoryState>,
    disk: Mutex<HistoricalDiskState>,
    background: AppOpsBackgroundThreadQueueHandle,
    clock: Arc<dyn AppOpsOperationClock>,
    diagnostics: Mutex<Vec<AppOpsHistoricalRegistryDiagnostic>>,
}

impl AppOpsHistoricalRegistryAuthority {
    /// Constructs and binds the owner to an already-attached shared `android.bg` adapter.
    pub fn attach(
        data_root: impl AsRef<Path>,
        background: AppOpsBackgroundThreadQueueHandle,
        clock: Arc<dyn AppOpsOperationClock>,
        config: AppOpsHistoricalRegistryConfig,
    ) -> Result<Arc<Self>, &'static str> {
        let discrete_files = AppOpsDiscreteHistoryFiles::for_data_root(data_root.as_ref());
        let mut diagnostics = Vec::new();
        if let Err(error) = discrete_files.initialize() {
            diagnostics.push(
                AppOpsHistoricalRegistryDiagnostic::DiscreteInitializationFailed(error.to_string()),
            );
        }
        let chain_id_offset = discrete_files.largest_chain_id();
        let aggregate = AppOpsAggregateHistoryFiles::for_data_root(
            data_root,
            config.base_snapshot_interval_millis,
            config.interval_compression_multiplier,
        );
        let authority = Arc::new(Self {
            memory: Mutex::new(HistoricalMemoryState {
                mode: config.mode,
                base_snapshot_interval_millis: config.base_snapshot_interval_millis,
                current: None,
                next_persist_due_time_millis: 0,
                pending_history_offset_millis: 0,
                pending_writes: Vec::new(),
                persistence_initialized: false,
                discrete_debug_mode: false,
                discrete_config: config.discrete,
                discrete: AppOpsDiscreteHistory::new(chain_id_offset),
            }),
            disk: Mutex::new(HistoricalDiskState {
                aggregate,
                discrete_files,
                cached_discrete: None,
            }),
            background: background.clone(),
            clock,
            diagnostics: Mutex::new(diagnostics),
        });
        let sink: Arc<dyn AppOpsBackgroundHistoryEventSink> = authority.clone();
        background.bind_history_sink(Arc::downgrade(&sink))?;
        Ok(authority)
    }

    /// Initializes Settings/DeviceConfig-backed persistence at AppOps `systemReady`.
    pub fn system_ready(&self) -> Result<(), String> {
        let disk = lock_unpoisoned(&self.disk);
        let mut memory = lock_unpoisoned(&self.memory);
        if memory.mode == HISTORICAL_MODE_DISABLED {
            return Ok(());
        }
        match disk.aggregate.last_persist_time_millis() {
            Ok(last_persist) if last_persist > 0 => {
                memory.pending_history_offset_millis =
                    self.clock.wall_time_millis().wrapping_sub(last_persist);
            }
            Ok(_) => {}
            Err(error) => {
                let error = error.to_string();
                lock_unpoisoned(&self.diagnostics).push(
                    AppOpsHistoricalRegistryDiagnostic::AggregateInitializationFailed(
                        error.clone(),
                    ),
                );
                return Err(error);
            }
        }
        memory.persistence_initialized = true;
        Ok(())
    }

    /// Returns the configured aggregate mode.
    pub fn mode(&self) -> i32 {
        lock_unpoisoned(&self.memory).mode
    }

    /// Drains owner diagnostics.
    pub fn drain_diagnostics(&self) -> Vec<AppOpsHistoricalRegistryDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.diagnostics))
    }

    /// Snapshots current and queued aggregate state for owner queries/tests.
    pub fn in_memory_history(&self) -> Vec<AppOpsHistoricalOps> {
        let now = self.clock.wall_time_millis();
        let mut memory = lock_unpoisoned(&self.memory);
        if !memory.persistence_initialized {
            return Vec::new();
        }
        self.update_current_locked(&mut memory, now);
        let mut result = Vec::new();
        if let Some(current) = &memory.current {
            result.push(current.clone());
        }
        result.extend(memory.pending_writes.iter().cloned());
        result
    }

    /// Applies the TestApi/Settings history parameters with the same disk-before-memory lock
    /// order as Android 14. Changing the interval authority resamples aggregate files and clears
    /// the current batch; disabling aggregate history removes its on-disk generations.
    pub fn set_history_parameters(
        &self,
        mode: i32,
        base_snapshot_interval_millis: i64,
        interval_compression_multiplier: i64,
    ) {
        let mut disk = lock_unpoisoned(&self.disk);
        let mut memory = lock_unpoisoned(&self.memory);
        if memory.mode != mode {
            memory.mode = mode;
            if mode == HISTORICAL_MODE_DISABLED {
                self.background.cancel_persist_pending_history();
                memory.current = None;
                memory.next_persist_due_time_millis = self.clock.wall_time_millis();
                memory.pending_history_offset_millis = 0;
                memory.pending_writes.clear();
                disk.aggregate.clear();
            }
            if mode == HISTORICAL_MODE_ENABLED_PASSIVE {
                memory.discrete_debug_mode = true;
            }
        }

        let resample = memory.base_snapshot_interval_millis != base_snapshot_interval_millis
            || disk.aggregate
                != AppOpsAggregateHistoryFiles::new(
                    disk.aggregate.directory().to_path_buf(),
                    base_snapshot_interval_millis,
                    interval_compression_multiplier,
                );
        if !resample {
            return;
        }
        memory.base_snapshot_interval_millis = base_snapshot_interval_millis;
        let files = AppOpsAggregateHistoryFiles::new(
            disk.aggregate.directory().to_path_buf(),
            base_snapshot_interval_millis,
            interval_compression_multiplier,
        );
        disk.aggregate = files;
        self.background.cancel_persist_pending_history();
        memory.current = None;
        memory.next_persist_due_time_millis = 0;
        memory.pending_history_offset_millis = 0;
        memory.pending_writes.clear();
        if let Err(error) =
            resample_aggregate_history(&disk.aggregate, 0, base_snapshot_interval_millis)
        {
            lock_unpoisoned(&self.diagnostics).push(
                AppOpsHistoricalRegistryDiagnostic::AggregatePersistenceFailed(error.to_string()),
            );
        }
    }

    /// Replaces DeviceConfig's discrete-history parameters. The production listener runs on the
    /// process-shared AsyncTask executor and calls this owner synchronously; AppOps creates no
    /// executor or listener thread.
    pub fn set_discrete_history_config(&self, config: AppOpsDiscreteHistoryConfig) {
        lock_unpoisoned(&self.memory).discrete_config = config;
    }

    /// Retains one visible failure from a live Settings/DeviceConfig observer callback.
    pub fn record_live_configuration_failure(&self, error: impl Into<String>) {
        lock_unpoisoned(&self.diagnostics)
            .push(AppOpsHistoricalRegistryDiagnostic::LiveConfigurationUpdateFailed(error.into()));
    }

    /// Retains API-34's diagnostic for an incomplete or unparseable aggregate setting.
    pub fn record_bad_history_parameters(&self, value: impl Into<String>) {
        lock_unpoisoned(&self.diagnostics).push(
            AppOpsHistoricalRegistryDiagnostic::BadHistoryParameters(value.into()),
        );
    }

    /// Retains API-34's warning for an unknown aggregate setting parameter.
    pub fn record_unknown_history_parameter(&self, parameter: impl Into<String>) {
        lock_unpoisoned(&self.diagnostics).push(
            AppOpsHistoricalRegistryDiagnostic::UnknownHistoryParameter(parameter.into()),
        );
    }

    /// Retains API-34's fallback diagnostic for an invalid discrete operation list.
    pub fn record_bad_discrete_ops_list(&self, value: impl Into<String>) {
        lock_unpoisoned(&self.diagnostics).push(
            AppOpsHistoricalRegistryDiagnostic::BadDiscreteOpsList(value.into()),
        );
    }

    /// Returns DiscreteRegistry's sticky debug-mode input for the DeviceConfig projection.
    ///
    /// On non-debuggable products the injected listener uses this to decide whether cutoff and
    /// quantization values are clamped, exactly like `DiscreteRegistry.setDebugMode`.
    pub fn discrete_debug_mode(&self) -> bool {
        lock_unpoisoned(&self.memory).discrete_debug_mode
    }

    /// Offsets aggregate and discrete history, pruning aggregate samples moved into the future.
    pub fn offset_history(&self, offset_millis: i64) {
        let mut disk = lock_unpoisoned(&self.disk);
        let mut memory = lock_unpoisoned(&self.memory);
        if memory.persistence_initialized {
            self.background.cancel_persist_pending_history();
            memory.current = None;
            memory.next_persist_due_time_millis = 0;
            memory.pending_history_offset_millis = 0;
            memory.pending_writes.clear();
            if let Err(error) = resample_aggregate_history(
                &disk.aggregate,
                offset_millis,
                memory.base_snapshot_interval_millis,
            ) {
                lock_unpoisoned(&self.diagnostics).push(
                    AppOpsHistoricalRegistryDiagnostic::AggregatePersistenceFailed(
                        error.to_string(),
                    ),
                );
            }
        }

        // AppOpsService calls DiscreteRegistry.offsetHistory independently even when aggregate
        // persistence has not reached systemReady.
        let now = self.clock.wall_time_millis();
        let config = memory.discrete_config.clone();
        let mut all = memory.discrete.clone();
        if let Some(cached) = &disk.cached_discrete {
            all.merge(cached);
        } else {
            all.merge(&disk.discrete_files.read_all(now, &config));
        }
        all.offset_history(offset_millis);
        memory.discrete = AppOpsDiscreteHistory::new(all.chain_id_offset());
        disk.cached_discrete = None;
        let result = disk.discrete_files.clear().and_then(|()| {
            if all.is_empty() {
                Ok(())
            } else {
                disk.discrete_files.persist(now, &all).map(|_| ())
            }
        });
        if let Err(error) = result {
            lock_unpoisoned(&self.diagnostics).push(
                AppOpsHistoricalRegistryDiagnostic::DiscretePersistenceFailed(error.to_string()),
            );
        }
    }

    /// Adds one aggregate TestApi payload and immediately folds all pending samples to disk.
    pub fn add_historical_ops(&self, mut operations: AppOpsHistoricalOps) {
        let disk = lock_unpoisoned(&self.disk);
        let pending = {
            let mut memory = lock_unpoisoned(&self.memory);
            if !memory.persistence_initialized {
                return;
            }
            operations.offset_begin_and_end_time(memory.base_snapshot_interval_millis);
            memory.pending_writes.insert(0, operations);
            std::mem::take(&mut memory.pending_writes)
        };
        self.persist_pending_aggregate_locked(&disk, pending);
    }

    /// Restores Android 14's default aggregate history parameters.
    pub fn reset_history_parameters(&self) {
        if !lock_unpoisoned(&self.memory).persistence_initialized {
            return;
        }
        self.set_history_parameters(
            HISTORICAL_MODE_ENABLED_ACTIVE,
            DEFAULT_SNAPSHOT_INTERVAL_MILLIS,
            DEFAULT_COMPRESSION_STEP,
        );
        lock_unpoisoned(&self.memory).discrete_debug_mode = false;
    }

    /// Clears every aggregate and discrete history generation and their in-memory batches.
    pub fn clear_all_history(&self) {
        let mut disk = lock_unpoisoned(&self.disk);
        let mut memory = lock_unpoisoned(&self.memory);
        if memory.persistence_initialized {
            self.background.cancel_persist_pending_history();
            memory.current = None;
            memory.next_persist_due_time_millis = 0;
            memory.pending_history_offset_millis = 0;
            memory.pending_writes.clear();
            disk.aggregate.clear();
        }
        // DiscreteRegistry.clearHistory is independent of aggregate initialization/mode.
        memory.discrete = AppOpsDiscreteHistory::new(0);
        disk.cached_discrete = None;
        if let Err(error) = disk.discrete_files.clear() {
            lock_unpoisoned(&self.diagnostics).push(
                AppOpsHistoricalRegistryDiagnostic::DiscretePersistenceFailed(error.to_string()),
            );
        }
    }

    /// Implements the MANAGE_APPOPS reboot-history TestApi on its Binder thread. The deliberate
    /// sleep is part of the API-34 call and creates no AppOps worker or replacement Looper.
    pub fn reboot_history(&self, offline_duration_millis: u64) {
        self.persist_pending_history_internal();
        if offline_duration_millis != 0 {
            std::thread::sleep(Duration::from_millis(offline_duration_millis));
        }
        {
            let mut memory = lock_unpoisoned(&self.memory);
            memory.current = None;
            memory.next_persist_due_time_millis = 0;
            memory.pending_history_offset_millis = 0;
            memory.pending_writes.clear();
            memory.persistence_initialized = false;
        }
        if let Err(error) = self.system_ready() {
            self.record_live_configuration_failure(format!(
                "reboot-history reinitialization failed: {error}"
            ));
        }
        self.persist_pending_history_internal();
    }

    /// Executes the normal wall-clock query on the ActivityManager owner thread.
    ///
    /// The Binder boundary is responsible for posting this call to the AMS foreground-priority
    /// owner queue and for its permission/API-enable callback behavior. This method preserves the
    /// HistoricalRegistry disk-before-memory lock order and performs no thread creation.
    pub fn query_historical_ops(
        &self,
        query: &AppOpsHistoricalQuery,
    ) -> Result<AppOpsHistoricalQueryResult, AppOpsHistoricalQueryError> {
        validate_historical_query(query)?;
        let now = self.clock.wall_time_millis();
        let end_time_millis = if query.end_time_millis == i64::MAX {
            now
        } else {
            query.end_time_millis
        };
        let adjusted_begin = now.wrapping_sub(end_time_millis).max(0);
        let adjusted_end = now.wrapping_sub(query.begin_time_millis).max(0);
        let mut aggregate = AppOpsHistoricalOps::new(adjusted_begin, adjusted_end);

        // Android collects discrete state before taking HistoricalRegistry's aggregate disk lock.
        let discrete_accesses = if query.history_flags & HISTORY_FLAG_DISCRETE != 0 {
            self.query_discrete_history(
                now,
                query.begin_time_millis,
                end_time_millis,
                &query.filter,
                &query.attribution_exempt_packages,
            )
        } else {
            Vec::new()
        };

        if query.history_flags & HISTORY_FLAG_AGGREGATE != 0 {
            let disk = lock_unpoisoned(&self.disk);
            let (pending, collect_from_disk, on_disk_offset) = {
                let mut memory = lock_unpoisoned(&self.memory);
                if !memory.persistence_initialized {
                    return Err(AppOpsHistoricalQueryError::PersistenceNotInitialized);
                }
                let current = self.update_current_locked(&mut memory, now).clone();
                if adjusted_begin < current.end_time_millis()
                    && adjusted_end > current.begin_time_millis()
                {
                    if let Some(filtered) = current.filtered_for_current_query(
                        &query.filter,
                        adjusted_begin,
                        adjusted_end,
                    ) {
                        aggregate.merge(filtered);
                    }
                }
                let pending = std::mem::take(&mut memory.pending_writes);
                let collect_from_disk = adjusted_end > current.end_time_millis();
                let on_disk_offset = now
                    .wrapping_sub(memory.next_persist_due_time_millis)
                    .wrapping_add(memory.base_snapshot_interval_millis);
                (pending, collect_from_disk, on_disk_offset)
            };

            if collect_from_disk {
                self.persist_pending_aggregate_locked(&disk, pending);
                let disk_begin = adjusted_begin.wrapping_sub(on_disk_offset).max(0);
                let disk_end = adjusted_end.wrapping_sub(on_disk_offset).max(0);
                match disk.aggregate.read_history() {
                    Ok(history) => merge_filtered_aggregate_history(
                        &mut aggregate,
                        history,
                        &query.filter,
                        disk_begin,
                        disk_end,
                    ),
                    Err(error) => lock_unpoisoned(&self.diagnostics).push(
                        AppOpsHistoricalRegistryDiagnostic::AggregatePersistenceFailed(
                            error.to_string(),
                        ),
                    ),
                }
            }
        }

        aggregate.set_begin_and_end_time(query.begin_time_millis, end_time_millis);
        Ok(AppOpsHistoricalQueryResult {
            aggregate,
            discrete_accesses,
        })
    }

    /// Executes the TestApi raw-disk query on the ActivityManager owner thread.
    ///
    /// Aggregate times stay relative to the history start. As in AOSP, a discrete request still
    /// merges current memory and retained timeline files and filters those events in wall time.
    pub fn query_historical_ops_from_disk_raw(
        &self,
        query: &AppOpsHistoricalQuery,
    ) -> Result<AppOpsHistoricalQueryResult, AppOpsHistoricalQueryError> {
        validate_historical_query(query)?;
        let mut aggregate =
            AppOpsHistoricalOps::new(query.begin_time_millis, query.end_time_millis);
        if query.history_flags & HISTORY_FLAG_AGGREGATE != 0 {
            let disk = lock_unpoisoned(&self.disk);
            {
                let memory = lock_unpoisoned(&self.memory);
                if !memory.persistence_initialized {
                    return Err(AppOpsHistoricalQueryError::PersistenceNotInitialized);
                }
            }
            match disk.aggregate.read_history_raw() {
                Ok(history) => merge_filtered_aggregate_history(
                    &mut aggregate,
                    history,
                    &query.filter,
                    query.begin_time_millis,
                    query.end_time_millis,
                ),
                Err(error) => lock_unpoisoned(&self.diagnostics).push(
                    AppOpsHistoricalRegistryDiagnostic::AggregatePersistenceFailed(
                        error.to_string(),
                    ),
                ),
            }
        }
        let discrete_accesses = if query.history_flags & HISTORY_FLAG_DISCRETE != 0 {
            self.query_discrete_history(
                self.clock.wall_time_millis(),
                query.begin_time_millis,
                query.end_time_millis,
                &query.filter,
                &query.attribution_exempt_packages,
            )
        } else {
            Vec::new()
        };
        Ok(AppOpsHistoricalQueryResult {
            aggregate,
            discrete_accesses,
        })
    }

    fn query_discrete_history(
        &self,
        now_millis: i64,
        begin_time_millis: i64,
        end_time_millis: i64,
        filter: &AppOpsHistoricalFilter,
        attribution_exempt_packages: &BTreeSet<String>,
    ) -> Vec<AppOpsHistoricalDiscreteAccess> {
        let (history, config) = {
            let mut disk = lock_unpoisoned(&self.disk);
            let (mut history, config) = {
                let memory = lock_unpoisoned(&self.memory);
                (memory.discrete.clone(), memory.discrete_config.clone())
            };
            if disk.cached_discrete.is_none() {
                disk.cached_discrete = Some(disk.discrete_files.read_all(now_millis, &config));
            }
            if let Some(cached) = &disk.cached_discrete {
                history.merge(cached);
            }
            (history, config)
        };
        // HistoricalRegistry always wraps the nullable array in a non-null ArraySet, so complete
        // trusted chains are assembled even when GET_ATTRIBUTION_CHAINS was not requested.
        history.query_accesses(
            &config,
            now_millis,
            begin_time_millis,
            end_time_millis,
            filter,
            Some(attribution_exempt_packages),
        )
    }

    fn update_current_locked<'a>(
        &self,
        memory: &'a mut HistoricalMemoryState,
        now_millis: i64,
    ) -> &'a mut AppOpsHistoricalOps {
        if let Some(mut current) = memory.current.take() {
            let remaining = memory.next_persist_due_time_millis.wrapping_sub(now_millis);
            if remaining > memory.base_snapshot_interval_millis {
                memory.pending_history_offset_millis =
                    remaining - memory.base_snapshot_interval_millis;
            }
            current.set_end_time(memory.base_snapshot_interval_millis - remaining);
            if remaining > 0 {
                memory.current = Some(current);
                return memory.current.as_mut().unwrap();
            }
            if current.is_empty() {
                current.set_begin_and_end_time(0, 0);
                memory.next_persist_due_time_millis =
                    now_millis.wrapping_add(memory.base_snapshot_interval_millis);
                memory.current = Some(current);
                return memory.current.as_mut().unwrap();
            }
            current.offset_begin_and_end_time(memory.base_snapshot_interval_millis);
            current.set_begin_time(
                current
                    .end_time_millis()
                    .wrapping_sub(memory.base_snapshot_interval_millis),
            );
            current.offset_begin_and_end_time(remaining.wrapping_neg());
            if let Err(error) = self.background.schedule_persist_pending_history() {
                lock_unpoisoned(&self.diagnostics).push(
                    AppOpsHistoricalRegistryDiagnostic::BackgroundScheduleFailed(error.to_string()),
                );
            }
            memory.pending_writes.insert(0, current);
        }
        memory.current = Some(AppOpsHistoricalOps::new(0, 0));
        memory.next_persist_due_time_millis =
            now_millis.wrapping_add(memory.base_snapshot_interval_millis);
        memory.current.as_mut().unwrap()
    }

    #[allow(clippy::too_many_arguments)]
    fn record_access(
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
    ) {
        let mut memory = lock_unpoisoned(&self.memory);
        if memory.mode != HISTORICAL_MODE_ENABLED_ACTIVE || !memory.persistence_initialized {
            return;
        }
        self.update_current_locked(&mut memory, self.clock.wall_time_millis())
            .increase_access_count(
                op_code,
                uid,
                package_name,
                attribution_tag,
                uid_state,
                flags,
                1,
            );
        let config = memory.discrete_config.clone();
        memory.discrete.record(
            &config,
            uid,
            package_name,
            op_code,
            attribution_tag,
            flags,
            uid_state,
            access_time_millis,
            -1,
            attribution_flags,
            attribution_chain_id,
        );
    }

    fn record_reject(
        &self,
        op_code: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        uid_state: i32,
        flags: u32,
    ) {
        let mut memory = lock_unpoisoned(&self.memory);
        if memory.mode != HISTORICAL_MODE_ENABLED_ACTIVE || !memory.persistence_initialized {
            return;
        }
        self.update_current_locked(&mut memory, self.clock.wall_time_millis())
            .increase_reject_count(
                op_code,
                uid,
                package_name,
                attribution_tag,
                uid_state,
                flags,
                1,
            );
    }

    #[allow(clippy::too_many_arguments)]
    fn record_duration(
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
    ) {
        let mut memory = lock_unpoisoned(&self.memory);
        if memory.mode != HISTORICAL_MODE_ENABLED_ACTIVE || !memory.persistence_initialized {
            return;
        }
        self.update_current_locked(&mut memory, self.clock.wall_time_millis())
            .increase_access_duration(
                op_code,
                uid,
                package_name,
                attribution_tag,
                uid_state,
                flags,
                increment_millis,
            );
        let config = memory.discrete_config.clone();
        memory.discrete.record(
            &config,
            uid,
            package_name,
            op_code,
            attribution_tag,
            flags,
            uid_state,
            event_start_time_millis,
            increment_millis,
            attribution_flags,
            attribution_chain_id,
        );
    }

    fn persist_pending_history_internal(&self) {
        let disk = lock_unpoisoned(&self.disk);
        let pending = {
            let mut memory = lock_unpoisoned(&self.memory);
            if !memory.persistence_initialized {
                return;
            }
            if memory.pending_history_offset_millis != 0 {
                let offset = memory.pending_history_offset_millis;
                let result = resample_aggregate_history(
                    &disk.aggregate,
                    offset,
                    memory.base_snapshot_interval_millis,
                );
                if let Err(error) = result {
                    lock_unpoisoned(&self.diagnostics).push(
                        AppOpsHistoricalRegistryDiagnostic::AggregatePersistenceFailed(
                            error.to_string(),
                        ),
                    );
                }
                memory.pending_history_offset_millis = 0;
            }
            std::mem::take(&mut memory.pending_writes)
        };
        self.persist_pending_aggregate_locked(&disk, pending);
        drop(disk);
        self.write_and_clear_discrete_history_internal();
    }

    fn persist_pending_aggregate_locked(
        &self,
        disk: &HistoricalDiskState,
        mut pending: Vec<AppOpsHistoricalOps>,
    ) {
        self.background.cancel_persist_pending_history();
        if pending.is_empty() {
            return;
        }
        for index in 1..pending.len() {
            let previous_begin = pending[index - 1].begin_time_millis();
            pending[index].offset_begin_and_end_time(previous_begin);
        }
        if let Err(error) = disk.aggregate.persist(pending) {
            lock_unpoisoned(&self.diagnostics).push(
                AppOpsHistoricalRegistryDiagnostic::AggregatePersistenceFailed(error.to_string()),
            );
        }
    }

    fn write_and_clear_discrete_history_internal(&self) {
        let mut disk = lock_unpoisoned(&self.disk);
        let (history, config) = {
            let mut memory = lock_unpoisoned(&self.memory);
            let chain_id_offset = memory.discrete.chain_id_offset();
            let history = std::mem::replace(
                &mut memory.discrete,
                AppOpsDiscreteHistory::new(chain_id_offset),
            );
            disk.cached_discrete = None;
            (history, memory.discrete_config.clone())
        };
        let now = self.clock.wall_time_millis();
        disk.discrete_files.delete_old_files(now, &config);
        if !history.is_empty() {
            if let Err(error) = disk.discrete_files.persist(now, &history) {
                lock_unpoisoned(&self.diagnostics).push(
                    AppOpsHistoricalRegistryDiagnostic::DiscretePersistenceFailed(
                        error.to_string(),
                    ),
                );
            }
        }
    }

    fn clear_package_internal(&self, uid: u32, package_name: &str) {
        {
            let disk = lock_unpoisoned(&self.disk);
            let mut memory = lock_unpoisoned(&self.memory);
            if !memory.persistence_initialized || memory.mode != HISTORICAL_MODE_ENABLED_ACTIVE {
                return;
            }
            for pending in &mut memory.pending_writes {
                pending.clear_history(uid, package_name);
            }
            self.update_current_locked(&mut memory, self.clock.wall_time_millis())
                .clear_history(uid, package_name);
            if let Err(error) = disk.aggregate.clear_package(uid, package_name) {
                lock_unpoisoned(&self.diagnostics).push(
                    AppOpsHistoricalRegistryDiagnostic::AggregatePersistenceFailed(
                        error.to_string(),
                    ),
                );
            }
        }

        let mut disk = lock_unpoisoned(&self.disk);
        let now = self.clock.wall_time_millis();
        let mut all = {
            let mut memory = lock_unpoisoned(&self.memory);
            let config = memory.discrete_config.clone();
            let mut all = memory.discrete.clone();
            if let Some(cached) = &disk.cached_discrete {
                all.merge(cached);
            } else {
                let cached = disk.discrete_files.read_all(now, &config);
                all.merge(&cached);
                disk.cached_discrete = Some(cached);
            }
            memory.discrete = AppOpsDiscreteHistory::new(0);
            all
        };
        all.clear_package(uid, package_name);
        disk.cached_discrete = None;
        let result = disk
            .discrete_files
            .clear()
            .and_then(|()| disk.discrete_files.persist(now, &all).map(|_| ()));
        if let Err(error) = result {
            lock_unpoisoned(&self.diagnostics).push(
                AppOpsHistoricalRegistryDiagnostic::DiscretePersistenceFailed(error.to_string()),
            );
        }
    }
}

impl AppOpsHistoricalRegistry for AppOpsHistoricalRegistryAuthority {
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
    ) {
        self.record_access(
            op_code,
            uid,
            package_name,
            attribution_tag,
            uid_state,
            flags,
            access_time_millis,
            attribution_flags,
            attribution_chain_id,
        );
    }

    fn increment_op_rejected(
        &self,
        op_code: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        uid_state: i32,
        flags: u32,
    ) {
        self.record_reject(
            op_code,
            uid,
            package_name,
            attribution_tag,
            uid_state,
            flags,
        );
    }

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
    ) {
        self.record_duration(
            op_code,
            uid,
            package_name,
            attribution_tag,
            uid_state,
            flags,
            event_start_time_millis,
            increment_millis,
            attribution_flags,
            attribution_chain_id,
        );
    }

    fn clear_history(&self, uid: u32, package_name: &str) {
        self.clear_package_internal(uid, package_name);
    }

    fn write_and_clear_discrete_history(&self) {
        self.write_and_clear_discrete_history_internal();
    }

    fn shutdown(&self) {
        if self.mode() != HISTORICAL_MODE_DISABLED {
            self.persist_pending_history_internal();
        }
    }
}

impl AppOpsBackgroundHistoryEventSink for AppOpsHistoricalRegistryAuthority {
    fn persist_pending_history(&self) -> Result<(), String> {
        self.persist_pending_history_internal();
        Ok(())
    }
}

fn validate_historical_query(
    query: &AppOpsHistoricalQuery,
) -> Result<(), AppOpsHistoricalQueryError> {
    if query.begin_time_millis < 0
        || query.end_time_millis <= query.begin_time_millis
        || query.filter.flags & !OP_FLAGS_ALL != 0
    {
        Err(AppOpsHistoricalQueryError::InvalidRequest)
    } else {
        Ok(())
    }
}

fn merge_filtered_aggregate_history(
    result: &mut AppOpsHistoricalOps,
    history: Vec<AppOpsHistoricalOps>,
    filter: &AppOpsHistoricalFilter,
    begin_time_millis: i64,
    end_time_millis: i64,
) {
    for ops in history {
        if let Some(filtered) =
            ops.filtered_for_disk_query(filter, begin_time_millis, end_time_millis)
        {
            result.merge(filtered);
        }
    }
}

fn resample_aggregate_history(
    files: &AppOpsAggregateHistoryFiles,
    offset_millis: i64,
    base_snapshot_interval_millis: i64,
) -> io::Result<()> {
    let mut history = files.read_history()?;
    files.clear();
    for ops in &mut history {
        ops.offset_begin_and_end_time(offset_millis);
    }
    if offset_millis < 0 {
        let mut index = history.len();
        while index > 0 {
            index -= 1;
            if history[index].end_time_millis() <= base_snapshot_interval_millis {
                history.remove(index);
            } else if history[index].begin_time_millis() < base_snapshot_interval_millis {
                let scale = (history[index].end_time_millis() - base_snapshot_interval_millis)
                    as f64
                    / history[index].duration_millis() as f64;
                let _ = history[index].splice_from_beginning(scale);
            }
        }
    }
    files.persist(history)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    struct Clock {
        wall: AtomicI64,
    }

    impl Clock {
        fn new(now: i64) -> Self {
            Self {
                wall: AtomicI64::new(now),
            }
        }

        fn set(&self, now: i64) {
            self.wall.store(now, Ordering::SeqCst);
        }
    }

    impl AppOpsOperationClock for Clock {
        fn wall_time_millis(&self) -> i64 {
            self.wall.load(Ordering::SeqCst)
        }

        fn elapsed_realtime_millis(&self) -> u64 {
            0
        }
    }

    fn temporary_directory(name: &str) -> std::path::PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "native-appops-history-runtime-{name}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn authority(
        root: &Path,
        queue: &AppOpsBackgroundThreadQueue,
        clock: Arc<Clock>,
    ) -> Arc<AppOpsHistoricalRegistryAuthority> {
        let config = AppOpsHistoricalRegistryConfig {
            base_snapshot_interval_millis: 100,
            interval_compression_multiplier: 10,
            ..AppOpsHistoricalRegistryConfig::default()
        };
        let authority =
            AppOpsHistoricalRegistryAuthority::attach(root, queue.handle(), clock, config).unwrap();
        authority.system_ready().unwrap();
        authority
    }

    fn historical_query(begin: i64, end: i64, history_flags: u32) -> AppOpsHistoricalQuery {
        AppOpsHistoricalQuery {
            begin_time_millis: begin,
            end_time_millis: end,
            history_flags,
            filter: AppOpsHistoricalFilter::default(),
            attribution_exempt_packages: BTreeSet::new(),
        }
    }

    #[test]
    fn completed_interval_posts_to_shared_android_bg_and_persists_v2() {
        thread::Builder::new()
            .name("android.bg".to_owned())
            .spawn(|| {
                assert_eq!(thread::current().name(), Some("android.bg"));
                let root = temporary_directory("persist");
                let queue = AppOpsBackgroundThreadQueue::attach_current_thread().unwrap();
                let clock = Arc::new(Clock::new(1_000));
                let history = authority(&root, &queue, clock.clone());
                history
                    .increment_op_accessed_count(26, 10_123, "pkg", None, 200, 0x1, 1_000, 0, -1);
                clock.set(1_101);
                history.increment_op_rejected(26, 10_123, "pkg", None, 200, 0x1);
                assert_eq!(queue.handle().pending_history_messages(), 1);
                assert_eq!(queue.dispatch_ready().unwrap(), 1);
                assert_eq!(queue.handle().pending_history_messages(), 0);
                assert!(root.join("system/appops/history/100.xml").exists());
                fs::remove_dir_all(root).unwrap();
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn note_and_duration_write_configured_discrete_timeline_on_recent_write_boundary() {
        let root = temporary_directory("discrete");
        let queue = AppOpsBackgroundThreadQueue::attach_current_thread().unwrap();
        let clock = Arc::new(Clock::new(120_001));
        let history = authority(&root, &queue, clock);
        history.increment_op_accessed_count(
            26,
            10_123,
            "pkg",
            Some("camera"),
            200,
            0x1,
            120_001,
            0,
            -1,
        );
        history.increase_op_access_duration(
            26,
            10_123,
            "pkg",
            Some("camera"),
            200,
            0x1,
            120_001,
            25,
            0,
            -1,
        );
        history.write_and_clear_discrete_history();
        assert_eq!(
            fs::read_dir(root.join("system/appops/discrete"))
                .unwrap()
                .count(),
            1
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn interactions_before_system_ready_are_not_collected() {
        let root = temporary_directory("pre-ready");
        let queue = AppOpsBackgroundThreadQueue::attach_current_thread().unwrap();
        let clock = Arc::new(Clock::new(1_000));
        let history = AppOpsHistoricalRegistryAuthority::attach(
            &root,
            queue.handle(),
            clock,
            AppOpsHistoricalRegistryConfig::default(),
        )
        .unwrap();
        history.increment_op_accessed_count(26, 10_123, "pkg", None, 200, 0x1, 1_000, 0, -1);
        assert!(history.in_memory_history().is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn normal_query_rebases_wall_time_and_preserves_current_api34_flag_behavior() {
        let root = temporary_directory("normal-query");
        let queue = AppOpsBackgroundThreadQueue::attach_current_thread().unwrap();
        let clock = Arc::new(Clock::new(1_000));
        let history = authority(&root, &queue, clock.clone());
        history.increment_op_accessed_count(26, 10_123, "pkg", None, 200, 0x9, 1_000, 0, -1);
        clock.set(1_050);
        let mut query = historical_query(900, i64::MAX, HISTORY_FLAG_AGGREGATE);
        query.filter.flags = 0x1;
        let result = history.query_historical_ops(&query).unwrap();
        assert_eq!(
            (
                result.aggregate.begin_time_millis(),
                result.aggregate.end_time_millis()
            ),
            (900, 1_050)
        );
        assert_eq!(result.aggregate.entries().len(), 2);
        assert!(result
            .aggregate
            .entries()
            .values()
            .all(|metrics| metrics.access_count == 1));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn normal_query_forces_pending_aggregate_to_disk_and_cancels_android_bg_message() {
        let root = temporary_directory("query-forces-pending");
        let queue = AppOpsBackgroundThreadQueue::attach_current_thread().unwrap();
        let clock = Arc::new(Clock::new(1_000));
        let history = authority(&root, &queue, clock.clone());
        history.increment_op_accessed_count(26, 10_123, "pkg", None, 200, 0x1, 1_000, 0, -1);
        clock.set(1_101);
        history.increment_op_rejected(26, 10_123, "pkg", None, 200, 0x1);
        assert_eq!(queue.handle().pending_history_messages(), 1);
        clock.set(1_150);
        let result = history
            .query_historical_ops(&historical_query(800, 1_150, HISTORY_FLAG_AGGREGATE))
            .unwrap();
        assert_eq!(queue.handle().pending_history_messages(), 0);
        assert!(root.join("system/appops/history/100.xml").exists());
        let metrics = result.aggregate.entries().first_key_value().unwrap().1;
        assert_eq!(metrics.access_count, 1);
        assert_eq!(metrics.reject_count, 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn raw_disk_query_does_not_flush_pending_aggregate() {
        let root = temporary_directory("raw-query-pending");
        let queue = AppOpsBackgroundThreadQueue::attach_current_thread().unwrap();
        let clock = Arc::new(Clock::new(1_000));
        let history = authority(&root, &queue, clock.clone());
        history.increment_op_accessed_count(26, 10_123, "pkg", None, 200, 0x1, 1_000, 0, -1);
        clock.set(1_101);
        history.increment_op_rejected(26, 10_123, "pkg", None, 200, 0x1);
        let result = history
            .query_historical_ops_from_disk_raw(&historical_query(
                0,
                i64::MAX,
                HISTORY_FLAG_AGGREGATE,
            ))
            .unwrap();
        assert!(result.aggregate.entries().is_empty());
        assert_eq!(queue.handle().pending_history_messages(), 1);
        assert!(!root.join("system/appops/history/100.xml").exists());
        assert_eq!(queue.dispatch_ready().unwrap(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn discrete_query_assembles_complete_chain_across_disk_and_memory() {
        let root = temporary_directory("query-chain");
        let queue = AppOpsBackgroundThreadQueue::attach_current_thread().unwrap();
        let clock = Arc::new(Clock::new(2_000));
        let config = AppOpsHistoricalRegistryConfig {
            base_snapshot_interval_millis: 100,
            interval_compression_multiplier: 10,
            discrete: AppOpsDiscreteHistoryConfig {
                cutoff_millis: 10_000,
                quantization_millis: 100,
                ..AppOpsDiscreteHistoryConfig::default()
            },
            ..AppOpsHistoricalRegistryConfig::default()
        };
        let history =
            AppOpsHistoricalRegistryAuthority::attach(&root, queue.handle(), clock, config)
                .unwrap();
        history.system_ready().unwrap();
        history.increment_op_accessed_count(
            26,
            100,
            "receiver",
            Some("start"),
            200,
            0x1,
            1_000,
            crate::native_appops_state::ATTRIBUTION_FLAG_TRUSTED
                | crate::native_appops_state::ATTRIBUTION_FLAG_RECEIVER,
            7,
        );
        history.write_and_clear_discrete_history();
        history.increment_op_accessed_count(
            26,
            200,
            "visible.proxy",
            Some("middle"),
            200,
            0x1,
            1_100,
            crate::native_appops_state::ATTRIBUTION_FLAG_TRUSTED,
            7,
        );
        history.increment_op_accessed_count(
            26,
            300,
            "role.exempt",
            Some("end"),
            200,
            0x1,
            1_200,
            crate::native_appops_state::ATTRIBUTION_FLAG_TRUSTED
                | crate::native_appops_state::ATTRIBUTION_FLAG_ACCESSOR,
            7,
        );
        let mut query = historical_query(
            0,
            2_000,
            HISTORY_FLAG_DISCRETE | HISTORY_FLAG_GET_ATTRIBUTION_CHAINS,
        );
        query
            .attribution_exempt_packages
            .insert("role.exempt".to_owned());
        let result = history.query_historical_ops(&query).unwrap();
        assert_eq!(result.discrete_accesses.len(), 1);
        let access = &result.discrete_accesses[0];
        assert_eq!(access.package_name, "receiver");
        let proxy = access
            .states
            .first_key_value()
            .unwrap()
            .1
            .proxy
            .as_ref()
            .unwrap();
        assert_eq!(proxy.uid, 200);
        assert_eq!(proxy.package_name, "visible.proxy");

        // API 34's HistoricalRegistry still passes a non-null empty ArraySet when the chain bit
        // is absent, so complete chains remain collapsed and the accessor becomes visible.
        let without_chain_flag = history
            .query_historical_ops(&historical_query(0, 2_000, HISTORY_FLAG_DISCRETE))
            .unwrap();
        assert_eq!(without_chain_flag.discrete_accesses.len(), 1);
        assert_eq!(
            without_chain_flag.discrete_accesses[0]
                .states
                .first_key_value()
                .unwrap()
                .1
                .proxy
                .as_ref()
                .unwrap()
                .package_name,
            "role.exempt"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn aggregate_query_before_system_ready_returns_empty_payload_signal() {
        let root = temporary_directory("query-pre-ready");
        let queue = AppOpsBackgroundThreadQueue::attach_current_thread().unwrap();
        let history = AppOpsHistoricalRegistryAuthority::attach(
            &root,
            queue.handle(),
            Arc::new(Clock::new(1_000)),
            AppOpsHistoricalRegistryConfig::default(),
        )
        .unwrap();
        assert_eq!(
            history.query_historical_ops(&historical_query(0, 1_000, HISTORY_FLAG_AGGREGATE)),
            Err(AppOpsHistoricalQueryError::PersistenceNotInitialized)
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn dispatcher_runs_callbacks_fifo_on_ams_owner_and_releases_cancelled_requests() {
        let root = temporary_directory("query-dispatcher");
        let background = AppOpsBackgroundThreadQueue::attach_current_thread().unwrap();
        let clock = Arc::new(Clock::new(1_000));
        let history = authority(&root, &background, clock);
        let activity_manager_thread = native_handler_runtime::HandlerThread::start(
            "ActivityManager",
            native_handler_runtime::THREAD_PRIORITY_FOREGROUND,
        )
        .unwrap();
        let queue = activity_manager_thread.queue();
        let first_barrier = queue.post_sync_barrier().unwrap();
        let activity_manager = super::super::AppOpsActivityManagerQueue::attach_handler(
            activity_manager_thread.create_handler(false, false),
            Arc::new(|| Ok(())),
        );
        let dispatcher =
            AppOpsHistoricalQueryDispatcher::attach(history, activity_manager.handle()).unwrap();
        let deliveries: Arc<Mutex<Vec<(u8, ThreadId, bool)>>> = Arc::new(Mutex::new(Vec::new()));

        for sequence in 1_u8..=2 {
            let deliveries = deliveries.clone();
            let callback: Arc<dyn AppOpsHistoricalQueryCallback> =
                Arc::new(move |result: Option<AppOpsHistoricalQueryResult>| {
                    lock_unpoisoned(&deliveries).push((
                        sequence,
                        thread::current().id(),
                        result.is_some(),
                    ));
                    Ok(())
                });
            if sequence == 1 {
                dispatcher
                    .enqueue(historical_query(0, 1_000, HISTORY_FLAG_AGGREGATE), callback)
                    .unwrap();
            } else {
                dispatcher.enqueue_empty(callback).unwrap();
            }
        }
        assert_eq!(dispatcher.pending_count(), 2);
        assert!(lock_unpoisoned(&deliveries).is_empty());
        queue.remove_sync_barrier(first_barrier).unwrap();
        let deadline = Instant::now() + Duration::from_secs(1);
        while dispatcher.pending_count() != 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(dispatcher.pending_count(), 0);
        let deliveries = lock_unpoisoned(&deliveries);
        assert_eq!(deliveries.len(), 2);
        assert_eq!((deliveries[0].0, deliveries[0].2), (1, true));
        assert_eq!((deliveries[1].0, deliveries[1].2), (2, false));
        assert_eq!(deliveries[0].1, deliveries[1].1);
        assert_ne!(deliveries[0].1, thread::current().id());
        drop(deliveries);

        let second_barrier = queue.post_sync_barrier().unwrap();
        // Exercise the same event boundary while its real Handler is blocked: the original
        // producer must escape dispatch, remain alive with the returned failure, and never
        // become an AppOps diagnostic followed by successful dispatch.
        #[derive(Debug)]
        struct ListenerFailure(Arc<()>);
        impl fmt::Display for ListenerFailure {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                let _keep_original = &self.0;
                f.write_str("original historical listener failure")
            }
        }
        impl std::error::Error for ListenerFailure {}
        let producer = Arc::new(());
        let producer_lifetime = Arc::downgrade(&producer);
        let failure = CallbackFailure::new(ListenerFailure(producer));
        dispatcher.enqueue_empty(Arc::new(move |_| Err(failure.clone()))).unwrap();
        let request_id = *lock_unpoisoned(&dispatcher.state).pending.keys().next().unwrap();
        let escaped = super::super::dispatch_activity_manager_event(&activity_manager.shared,
            super::super::ActivityManagerEvent::HistoricalQuery { request_id }).unwrap_err();
        assert_eq!(escaped.to_string(), "original historical listener failure");
        assert_eq!(dispatcher.pending_count(), 0);
        assert!(lock_unpoisoned(&activity_manager.shared.queue).diagnostics.is_empty());
        assert!(producer_lifetime.upgrade().is_some());
        drop(escaped);
        assert!(producer_lifetime.upgrade().is_none());
        let callback: Arc<dyn AppOpsHistoricalQueryCallback> = Arc::new(|_| Ok(()));
        dispatcher.enqueue_empty(callback).unwrap();
        assert_eq!(dispatcher.pending_count(), 1);
        activity_manager.quit(false);
        assert_eq!(dispatcher.pending_count(), 0);
        let callback: Arc<dyn AppOpsHistoricalQueryCallback> = Arc::new(|_| {
            panic!("rejected historical callback must not receive a fabricated result")
        });
        let rejected = Arc::downgrade(&callback);
        dispatcher.enqueue_empty(callback).unwrap();
        assert_eq!(dispatcher.pending_count(), 0);
        assert!(rejected.upgrade().is_none());
        queue.remove_sync_barrier(second_barrier).unwrap();
        activity_manager_thread.quit(true).unwrap();
        assert_eq!(activity_manager_thread.join().unwrap(), Ok(()));
        fs::remove_dir_all(root).unwrap();
    }
}
