// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 AppOps note/start/finish runtime state.
//!
//! Inputs enter here only after the Binder facade has verified UID/package/attribution identity.
//! The owner keeps exact requested-op attribution state, evaluates controlling switch modes,
//! tracks nested client starts and Binder-death cleanup, and routes active/started/noted callbacks
//! through the existing ActivityManager owner typed Looper queue.

use super::owner::AppOpsKnownPackageOps;
use super::{
    lock_unpoisoned, AppOpsActivityManagerQueueError, AppOpsActivityManagerQueueHandle,
    AppOpsAsyncNotedOps, AppOpsHistoricalRegistry, AppOpsHistoryEventSink, AppOpsModeOwner,
    AppOpsOperationEventSink, AppOpsOperationWatcherError, AppOpsOperationWatchers,
    AppOpsOwnerError, AppOpsPendingWrites, AppOpsRecentAccessWriteSubmitter,
    AppOpsResetEnvironment, AppOpsResetRequest, AppOpsResetResult, AppOpsRestrictionAuthority,
    AppOpsRestrictionBypass, AppOpsRestrictionError, AppOpsUidStateCallbackError,
    AppOpsUidStateTracker,
};
use crate::native_appops_state::{
    AppOpsRecentAccessAttribution, AppOpsRecentAccessEvent, AppOpsRecentAccessFiles,
    AppOpsRecentAccessLoadSource, AppOpsRecentAccessOperation, AppOpsRecentAccessPackage,
    AppOpsRecentAccessProxy, AppOpsRecentAccessState, MODE_ALLOWED, MODE_DEFAULT, MODE_FOREGROUND,
    MODE_IGNORED, PER_USER_RANGE,
};
use native_framework::native_async_task_executor::AsyncTaskExecutor;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Operation was directly attributed to the target UID.
pub const OP_FLAG_SELF: u32 = 0x1;
/// Operation was performed by a trusted proxy.
pub const OP_FLAG_TRUSTED_PROXY: u32 = 0x2;
/// Operation was performed by an untrusted proxy.
pub const OP_FLAG_UNTRUSTED_PROXY: u32 = 0x4;
/// Target was blamed by a trusted proxy.
pub const OP_FLAG_TRUSTED_PROXIED: u32 = 0x8;
/// Target was blamed by an untrusted proxy.
pub const OP_FLAG_UNTRUSTED_PROXIED: u32 = 0x10;

/// No attribution-chain role flags.
pub const ATTRIBUTION_FLAGS_NONE: u32 = 0;
/// Attribution chain is trusted end-to-end.
pub const ATTRIBUTION_FLAG_TRUSTED: u32 = 0x8;
/// No attribution chain.
pub const ATTRIBUTION_CHAIN_ID_NONE: i32 = -1;

/// A start was rejected or retained only as paused.
pub const START_TYPE_FAILED: i32 = 0;
/// A new operation became started.
pub const START_TYPE_STARTED: i32 = 1;
/// A restriction or mode change resumed a paused operation.
pub const START_TYPE_RESUMED: i32 = 2;

/// Wall and monotonic time source used by AppOps access accounting.
pub trait AppOpsOperationClock: Send + Sync {
    /// Current Unix wall-clock milliseconds.
    fn wall_time_millis(&self) -> i64;
    /// Current monotonic elapsed milliseconds for duration accounting.
    fn elapsed_realtime_millis(&self) -> u64;
}

/// Production clock using `SystemTime` for event timestamps and `Instant` for durations.
pub struct SystemAppOpsOperationClock {
    elapsed_origin: Instant,
}

impl SystemAppOpsOperationClock {
    /// Creates a process-local monotonic origin.
    pub fn new() -> Self {
        Self {
            elapsed_origin: Instant::now(),
        }
    }
}

impl Default for SystemAppOpsOperationClock {
    fn default() -> Self {
        Self::new()
    }
}

impl AppOpsOperationClock for SystemAppOpsOperationClock {
    fn wall_time_millis(&self) -> i64 {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        i64::try_from(millis).unwrap_or(i64::MAX)
    }

    fn elapsed_realtime_millis(&self) -> u64 {
        u64::try_from(self.elapsed_origin.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// Proxy identity retained with a successful access or in-progress start.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct AppOpsProxyInfo {
    /// Full Android UID of the proxy.
    pub uid: u32,
    /// Nullable proxy package name, matching `OpEventProxyInfo` and legacy persistence.
    pub package_name: Option<String>,
    /// Canonical proxy attribution tag.
    pub attribution_tag: Option<String>,
}

/// Key used by Android's last-access and last-rejection maps.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct AppOpsEventKey {
    /// AppOps UID state at the time of the event.
    pub uid_state: i32,
    /// Exact self/proxy/proxied flags.
    pub flags: u32,
}

/// Last access or rejection event for one UID-state/flag combination.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsAccessEvent {
    /// Wall-clock note/start time in milliseconds.
    pub note_time_millis: i64,
    /// Duration in milliseconds, or `-1` for a note/rejection.
    pub duration_millis: i64,
    /// Optional proxy identity; rejection events omit it.
    pub proxy: Option<AppOpsProxyInfo>,
}

/// Package-verified inputs to `noteOperationUnchecked`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsVerifiedNote<'a> {
    /// Full Android UID already verified against the package.
    pub uid: u32,
    /// Resolved package name.
    pub package_name: &'a str,
    /// Canonical attribution tag; an invalid tag has already been normalized to `None`.
    pub attribution_tag: Option<&'a str>,
    /// Exact requested API-34 operation before switch conversion.
    pub code: u32,
    /// Verified package restriction-bypass properties.
    pub app_bypass: Option<AppOpsRestrictionBypass>,
    /// Optional proxy identity and attribution.
    pub proxy: Option<AppOpsProxyInfo>,
    /// Exact AppOps self/proxy/proxied flags.
    pub flags: u32,
    /// Whether this allowed note must enter the async-noted callback path.
    pub should_collect_async_noted_op: bool,
    /// Nullable direct-note message; required only when async collection is actually reached.
    pub message: Option<&'a str>,
    /// Whether this access is eligible for runtime message sampling.
    pub should_collect_message: bool,
    /// Binder calling UID captured before identity is cleared for callback delivery.
    pub noting_uid: u32,
}

/// Package-verified inputs to `startOperationUnchecked`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsStartRequest<'a> {
    /// Full Android UID already verified against the package.
    pub uid: u32,
    /// Resolved package name.
    pub package_name: &'a str,
    /// Canonical attribution tag; an invalid tag has already been normalized to `None`.
    pub attribution_tag: Option<&'a str>,
    /// Exact requested API-34 operation before switch conversion.
    pub code: u32,
    /// Stable Binder client-token identity whose death finishes this start.
    pub client_id: u64,
    /// Verified package restriction-bypass properties.
    pub app_bypass: Option<AppOpsRestrictionBypass>,
    /// Optional proxy identity and attribution.
    pub proxy: Option<AppOpsProxyInfo>,
    /// Exact AppOps self/proxy/proxied flags.
    pub flags: u32,
    /// Whether `MODE_DEFAULT` is accepted as a start and returned as allowed.
    pub start_if_mode_default: bool,
    /// Whether to evaluate without recording state or callbacks.
    pub dry_run: bool,
    /// Attribution-chain role flags.
    pub attribution_flags: u32,
    /// Attribution-chain identity, or `ATTRIBUTION_CHAIN_ID_NONE`.
    pub attribution_chain_id: i32,
    /// Whether this successful, non-dry, unrestricted start enters async-noted delivery.
    pub should_collect_async_noted_op: bool,
    /// Nullable start message; required only upon actual async-note collection.
    pub message: Option<&'a str>,
    /// Whether this access is eligible for runtime message sampling.
    pub should_collect_message: bool,
    /// Binder calling UID captured before identity is cleared for callback delivery.
    pub noting_uid: u32,
}

/// Package-verified inputs to `finishOperationUnchecked`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppOpsFinishRequest<'a> {
    /// Full Android UID already verified against the package.
    pub uid: u32,
    /// Resolved package name.
    pub package_name: &'a str,
    /// Canonical attribution tag.
    pub attribution_tag: Option<&'a str>,
    /// Exact requested API-34 operation.
    pub code: u32,
    /// Stable Binder client-token identity.
    pub client_id: u64,
}

/// One package-verified party in a two-hop proxy operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppOpsVerifiedProxyParty<'a> {
    /// Full Android UID verified against `package_name`.
    pub uid: u32,
    /// Resolved package name.
    pub package_name: &'a str,
    /// Canonical attribution tag.
    pub attribution_tag: Option<&'a str>,
    /// Verified package restriction-bypass properties.
    pub app_bypass: Option<AppOpsRestrictionBypass>,
}

/// Verified inputs to Android 14 `noteProxyOperation` two-hop ordering.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppOpsProxyNoteRequest<'a> {
    /// Exact requested API-34 operation.
    pub code: u32,
    /// Proxy attribution source.
    pub proxy: AppOpsVerifiedProxyParty<'a>,
    /// Proxied attribution source.
    pub proxied: AppOpsVerifiedProxyParty<'a>,
    /// Whether the caller requested omission of the proxy leg.
    pub requested_skip_proxy: bool,
    /// Result of Android's caller/attribution trust check.
    pub caller_and_attribution_trusted: bool,
    /// Whether the proxy UID holds `UPDATE_APP_OPS_STATS`.
    pub proxy_has_update_app_ops_stats: bool,
    /// Binder calling UID used by Android's self-blame trust rule.
    pub calling_uid: u32,
    /// Whether the allowed proxied leg enters async-noted delivery.
    pub should_collect_async_noted_op: bool,
    /// Original non-null client message; the proxy leg receives `"proxy " + message`.
    pub message: Option<&'a str>,
    /// Whether eligible self/trusted-proxied messages enter runtime sampling.
    pub should_collect_message: bool,
}

/// Verified inputs to Android 14 `startProxyOperation` two-hop ordering.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppOpsProxyStartRequest<'a> {
    /// Exact requested API-34 operation.
    pub code: u32,
    /// Stable Binder client-token identity shared by both legs.
    pub client_id: u64,
    /// Proxy attribution source.
    pub proxy: AppOpsVerifiedProxyParty<'a>,
    /// Original proxy attribution tag stored on the proxied access.
    ///
    /// `startOperationUnchecked` canonicalizes the proxy leg's own attribution tag, but passes
    /// the source tag unchanged as `OpEventProxyInfo` on the proxied leg.
    pub proxied_proxy_attribution_tag: Option<&'a str>,
    /// Proxied attribution source.
    pub proxied: AppOpsVerifiedProxyParty<'a>,
    /// Whether the caller requested omission of the proxy leg.
    pub requested_skip_proxy: bool,
    /// Result of Android's caller/attribution trust check.
    pub caller_and_attribution_trusted: bool,
    /// Whether the proxy UID holds `UPDATE_APP_OPS_STATS`.
    pub proxy_has_update_app_ops_stats: bool,
    /// Binder calling UID used by Android's self-blame trust rule.
    pub calling_uid: u32,
    /// Whether `MODE_DEFAULT` is accepted as a start.
    pub start_if_mode_default: bool,
    /// Proxy attribution-chain flags.
    pub proxy_attribution_flags: u32,
    /// Proxied attribution-chain flags.
    pub proxied_attribution_flags: u32,
    /// Attribution-chain identity.
    pub attribution_chain_id: i32,
    /// Whether the successful proxied leg enters async-noted delivery.
    pub should_collect_async_noted_op: bool,
    /// Original non-null client message; the proxy leg receives `"proxy " + message`.
    pub message: Option<&'a str>,
    /// Whether eligible self/trusted-proxied messages enter runtime sampling.
    pub should_collect_message: bool,
}

/// Verified inputs to Android 14 `finishProxyOperation` two-hop ordering.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppOpsProxyFinishRequest<'a> {
    /// Exact requested API-34 operation.
    pub code: u32,
    /// Stable Binder client-token identity shared by both legs.
    pub client_id: u64,
    /// Proxy attribution source.
    pub proxy: AppOpsVerifiedProxyParty<'a>,
    /// Proxied attribution source.
    pub proxied: AppOpsVerifiedProxyParty<'a>,
    /// Whether the caller requested omission of the proxy leg.
    pub requested_skip_proxy: bool,
    /// Result of Android's caller/attribution trust check.
    pub caller_and_attribution_trusted: bool,
}

/// Synchronous AppOps result returned by note/start.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsOperationResult {
    /// Evaluated AppOps mode.
    pub mode: i32,
    /// Exact requested operation code.
    pub code: u32,
    /// Canonical attribution tag used for state and callbacks.
    pub attribution_tag: Option<String>,
    /// Resolved package name.
    pub package_name: String,
}

/// Read-only snapshot of one exact attributed operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsOperationSnapshot {
    /// Full Android UID.
    pub uid: u32,
    /// Resolved package name.
    pub package_name: String,
    /// Exact requested operation code.
    pub code: u32,
    /// Canonical attribution tag.
    pub attribution_tag: Option<String>,
    /// Last successful accesses ordered by UID state and flags.
    pub access_events: Vec<(AppOpsEventKey, AppOpsAccessEvent)>,
    /// Last rejections ordered by UID state and flags.
    pub reject_events: Vec<(AppOpsEventKey, AppOpsAccessEvent)>,
    /// Number of distinct running Binder client tokens.
    pub running_clients: usize,
    /// Number of distinct paused Binder client tokens.
    pub paused_clients: usize,
    /// Total nested unfinished starts across running and paused tokens.
    pub unfinished_starts: u32,
}

/// One API-34 `OpEntry` query projection with exact attributed runtime state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsQueryOpEntry {
    /// Exact operation code.
    pub code: u32,
    /// Raw package/default mode; UID overrides are returned only by `getUidOps`.
    pub mode: i32,
    /// Attributed entries in their AOSP insertion order.
    pub attributed_operations: Vec<AppOpsOperationSnapshot>,
}

/// One API-34 `PackageOps` query projection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsPackageOpsSnapshot {
    /// Resolved package name, or `None` for a UID-mode query.
    pub package_name: Option<String>,
    /// Full Android UID.
    pub uid: u32,
    /// Requested entries in API-34 query order.
    pub operations: Vec<AppOpsQueryOpEntry>,
}

/// Rejected operation lookup or owner composition.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsOperationError {
    /// Actual Android exception from the reached owner operation, not a formatted surrogate.
    Thrown(Arc<binder::Status>),
    /// Mode catalog/state evaluation failed.
    Mode(AppOpsOwnerError),
    /// Global/user restriction evaluation failed.
    Restriction(AppOpsRestrictionError),
    /// UID-state callback registration failed.
    UidStateCallback(AppOpsUidStateCallbackError),
    /// Owner-local runtime binding failed.
    Binding(String),
    /// The ActivityManager owner queue rejected recent-access persistence scheduling.
    Queue(AppOpsActivityManagerQueueError),
}

impl fmt::Display for AppOpsOperationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Thrown(error) => fmt::Display::fmt(error, formatter),
            Self::Mode(error) => error.fmt(formatter),
            Self::Restriction(error) => error.fmt(formatter),
            Self::UidStateCallback(error) => error.fmt(formatter),
            Self::Binding(error) => formatter.write_str(error),
            Self::Queue(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for AppOpsOperationError {}

/// Independent authority failures retained after AppOps shutdown attempts every required flush.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsShutdownFlushError {
    /// Recent `appops_accesses.xml` error, if any.
    pub recent_accesses: Option<String>,
    /// Mode `appops.xml` error, if any.
    pub modes: Option<String>,
}

impl fmt::Display for AppOpsShutdownFlushError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "AppOps shutdown flush failed: recent={:?}, modes={:?}",
            self.recent_accesses, self.modes
        )
    }
}

impl std::error::Error for AppOpsShutdownFlushError {}

/// Retained non-fatal operation diagnostic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsOperationDiagnostic {
    /// A finish named an operation not present in runtime state.
    FinishMissingOperation(AppOpsOperationSnapshotKey),
    /// A finish named a known operation but unknown Binder client token.
    FinishUnknownClient {
        /// Exact attributed operation.
        operation: AppOpsOperationSnapshotKey,
        /// Stable Binder client identity.
        client_id: u64,
    },
    /// Callback selection or API-34 catalog validation failed after state publication.
    Watcher(AppOpsOperationWatcherError),
    /// Non-fatal recent-access boot read/parse failure; runtime state started empty.
    RecentAccessLoadFailed(String),
    /// An asynchronous `appops_accesses.xml` AtomicFile write failed after submission.
    RecentAccessWriteFailed(String),
    /// A package-mode edit was already committed when shutdown rejected recent-write scheduling.
    RecentAccessScheduleFailed(AppOpsActivityManagerQueueError),
    /// Package removal completed but the AMS owner queue rejected HistoricalRegistry cleanup.
    HistoryScheduleFailed(AppOpsActivityManagerQueueError),
}

/// Compact public identity used in operation diagnostics.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct AppOpsOperationSnapshotKey {
    /// Full Android UID.
    pub uid: u32,
    /// Resolved package name.
    pub package_name: String,
    /// Exact requested operation code.
    pub code: u32,
    /// Canonical attribution tag.
    pub attribution_tag: Option<String>,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct OperationKey {
    uid: u32,
    package_name: String,
    code: u32,
    attribution_tag: Option<String>,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct ParentOperationKey {
    uid: u32,
    package_name: String,
    code: u32,
}

impl OperationKey {
    fn parent(&self) -> ParentOperationKey {
        ParentOperationKey {
            uid: self.uid,
            package_name: self.package_name.clone(),
            code: self.code,
        }
    }
}

impl OperationKey {
    fn public(&self) -> AppOpsOperationSnapshotKey {
        AppOpsOperationSnapshotKey {
            uid: self.uid,
            package_name: self.package_name.clone(),
            code: self.code,
            attribution_tag: self.attribution_tag.clone(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct InProgressEvent {
    start_time_millis: i64,
    start_elapsed_millis: u64,
    proxy: Option<AppOpsProxyInfo>,
    uid_state: i32,
    flags: u32,
    unfinished_starts: u32,
    attribution_flags: u32,
    attribution_chain_id: i32,
}

#[derive(Default)]
struct AttributedOperation {
    access_events: BTreeMap<AppOpsEventKey, AppOpsAccessEvent>,
    reject_events: BTreeMap<AppOpsEventKey, AppOpsAccessEvent>,
    running: BTreeMap<u64, InProgressEvent>,
    paused: BTreeMap<u64, InProgressEvent>,
}

struct OperationState {
    known_uids: BTreeSet<u32>,
    initialized_packages: BTreeSet<(u32, String)>,
    operations: BTreeMap<OperationKey, AttributedOperation>,
    known_package_ops: BTreeSet<ParentOperationKey>,
    package_order: Vec<(u32, String)>,
    attribution_order: BTreeMap<ParentOperationKey, Vec<Option<String>>>,
    diagnostics: Vec<AppOpsOperationDiagnostic>,
    pending_history_clears: BTreeMap<u64, (u32, String)>,
    next_history_clear_id: u64,
    recent_access_load_source: AppOpsRecentAccessLoadSource,
}

impl Default for OperationState {
    fn default() -> Self {
        Self {
            known_uids: BTreeSet::new(),
            initialized_packages: BTreeSet::new(),
            operations: BTreeMap::new(),
            known_package_ops: BTreeSet::new(),
            package_order: Vec::new(),
            attribution_order: BTreeMap::new(),
            diagnostics: Vec::new(),
            pending_history_clears: BTreeMap::new(),
            next_history_clear_id: 1,
            recent_access_load_source: AppOpsRecentAccessLoadSource::Absent,
        }
    }
}

enum WatcherEmission {
    Active {
        key: OperationKey,
        active: bool,
        attribution_flags: u32,
        attribution_chain_id: i32,
    },
    Started {
        key: OperationKey,
        flags: u32,
        result: i32,
        started_type: i32,
        attribution_flags: u32,
        attribution_chain_id: i32,
    },
    Noted {
        key: OperationKey,
        flags: u32,
        result: i32,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum HistoricalMutation {
    Access {
        key: OperationKey,
        uid_state: i32,
        flags: u32,
        access_time_millis: i64,
        attribution_flags: u32,
        attribution_chain_id: i32,
    },
    Reject {
        key: OperationKey,
        uid_state: i32,
        flags: u32,
    },
    Duration {
        key: OperationKey,
        uid_state: i32,
        flags: u32,
        event_start_time_millis: i64,
        duration_millis: i64,
        attribution_flags: u32,
        attribution_chain_id: i32,
    },
}

/// Composite AppOps operation owner for note/start/finish and in-progress lifecycle state.
pub struct AppOpsOperationOwner {
    state: Mutex<OperationState>,
    mode_owner: AppOpsModeOwner,
    restrictions: Arc<AppOpsRestrictionAuthority>,
    uid_state_tracker: Arc<AppOpsUidStateTracker>,
    watchers: Arc<AppOpsOperationWatchers>,
    async_noted: Arc<AppOpsAsyncNotedOps>,
    clock: Arc<dyn AppOpsOperationClock>,
    transaction_gate: Arc<native_monitor_client::Monitor>,
    activity_manager_queue: AppOpsActivityManagerQueueHandle,
    recent_access_files: Option<AppOpsRecentAccessFiles>,
    recent_access_persistence_lock: Mutex<()>,
    historical_registry: Mutex<Option<Arc<dyn AppOpsHistoricalRegistry>>>,
    uid_state_callback_id: Mutex<Option<u64>>,
}

struct AppOpsRecentAccessAsyncTaskSubmitter {
    owner: Weak<AppOpsOperationOwner>,
    executor: Arc<AsyncTaskExecutor>,
}

impl AppOpsRecentAccessWriteSubmitter for AppOpsRecentAccessAsyncTaskSubmitter {
    fn submit_appops_recent_access_async_write(&self) -> Result<(), String> {
        let owner = self
            .owner
            .upgrade()
            .ok_or_else(|| "AppOps operation owner was released".to_owned())?;
        self.executor
            .execute_async_task(move || {
                if let Err(error) = owner.write_recent_accesses() {
                    lock_unpoisoned(&owner.state).diagnostics.push(
                        AppOpsOperationDiagnostic::RecentAccessWriteFailed(error.to_string()),
                    );
                }
            })
            .map_err(|error| error.to_string())
    }
}

impl AppOpsOperationOwner {
    pub(crate) fn operation_watchers(&self) -> Arc<AppOpsOperationWatchers> {
        self.watchers.clone()
    }

    pub(crate) fn async_noted_ops(&self) -> Arc<AppOpsAsyncNotedOps> {
        self.async_noted.clone()
    }

    /// Attaches operation lifecycle, restriction pause/resume, UID-state splitting, and watcher
    /// delivery to one existing AppOps ActivityManager owner queue. No thread is created.
    pub fn attach(
        activity_manager_queue: AppOpsActivityManagerQueueHandle,
        mode_owner: AppOpsModeOwner,
        restrictions: Arc<AppOpsRestrictionAuthority>,
        uid_state_tracker: Arc<AppOpsUidStateTracker>,
        watchers: Arc<AppOpsOperationWatchers>,
        async_noted: Arc<AppOpsAsyncNotedOps>,
        clock: Arc<dyn AppOpsOperationClock>,
    ) -> Result<Arc<Self>, AppOpsOperationError> {
        Self::attach_internal(
            activity_manager_queue,
            mode_owner,
            restrictions,
            uid_state_tracker,
            watchers,
            async_noted,
            clock,
            None,
        )
    }

    /// Loads Android 14 recent accesses before attaching the same owner lifecycle. Read/parse
    /// failures retain a diagnostic and start empty, matching `AppOpsService.readRecentAccesses`.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub fn attach_with_recent_accesses(
        activity_manager_queue: AppOpsActivityManagerQueueHandle,
        mode_owner: AppOpsModeOwner,
        restrictions: Arc<AppOpsRestrictionAuthority>,
        uid_state_tracker: Arc<AppOpsUidStateTracker>,
        watchers: Arc<AppOpsOperationWatchers>,
        async_noted: Arc<AppOpsAsyncNotedOps>,
        clock: Arc<dyn AppOpsOperationClock>,
        recent_access_files: AppOpsRecentAccessFiles,
    ) -> Result<Arc<Self>, AppOpsOperationError> {
        let load = recent_access_files.load()
            .map_err(|error| AppOpsOperationError::Binding(error.to_string()))?;
        Self::attach_internal(
            activity_manager_queue,
            mode_owner,
            restrictions,
            uid_state_tracker,
            watchers,
            async_noted,
            clock,
            Some((recent_access_files, load)),
        )
    }

    /// Attaches production operation state from the recent-access snapshot read before
    /// `appops.xml`, preserving the API-34 constructor's migration ordering.
    #[allow(clippy::too_many_arguments)]
    pub fn attach_with_preloaded_recent_accesses(
        activity_manager_queue: AppOpsActivityManagerQueueHandle,
        mode_owner: AppOpsModeOwner,
        restrictions: Arc<AppOpsRestrictionAuthority>,
        uid_state_tracker: Arc<AppOpsUidStateTracker>,
        watchers: Arc<AppOpsOperationWatchers>,
        async_noted: Arc<AppOpsAsyncNotedOps>,
        clock: Arc<dyn AppOpsOperationClock>,
        recent_access_files: AppOpsRecentAccessFiles,
        recent_access_load: crate::native_appops_state::AppOpsRecentAccessLoad,
    ) -> Result<Arc<Self>, AppOpsOperationError> {
        Self::attach_internal(
            activity_manager_queue,
            mode_owner,
            restrictions,
            uid_state_tracker,
            watchers,
            async_noted,
            clock,
            Some((recent_access_files, recent_access_load)),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn attach_internal(
        activity_manager_queue: AppOpsActivityManagerQueueHandle,
        mode_owner: AppOpsModeOwner,
        restrictions: Arc<AppOpsRestrictionAuthority>,
        uid_state_tracker: Arc<AppOpsUidStateTracker>,
        watchers: Arc<AppOpsOperationWatchers>,
        async_noted: Arc<AppOpsAsyncNotedOps>,
        clock: Arc<dyn AppOpsOperationClock>,
        recent_access: Option<(
            AppOpsRecentAccessFiles,
            crate::native_appops_state::AppOpsRecentAccessLoad,
        )>,
    ) -> Result<Arc<Self>, AppOpsOperationError> {
        let transaction_gate = mode_owner.transaction_gate();
        let mut state = OperationState::default();
        // AppOpsCheckingService.readState restores checking modes, not AppOpsService.mUidStates.
        // Only recent-access hydration and the original runtime/edit/initializeUidStates paths
        // create those objects. A persisted UID mode alone must not synthesize a UidState.
        let recent_access_files = recent_access.map(|(files, load)| {
            state.recent_access_load_source = load.source;
            hydrate_recent_access_state(&mut state, load.state);
            if let Some(diagnostic) = load.diagnostic {
                state
                    .diagnostics
                    .push(AppOpsOperationDiagnostic::RecentAccessLoadFailed(
                        diagnostic,
                    ));
            }
            files
        });
        let owner = Arc::new(Self {
            state: Mutex::new(state),
            mode_owner,
            restrictions,
            uid_state_tracker,
            watchers,
            async_noted,
            clock,
            transaction_gate: transaction_gate.clone(),
            activity_manager_queue: activity_manager_queue.clone(),
            recent_access_files,
            recent_access_persistence_lock: Mutex::new(()),
            historical_registry: Mutex::new(None),
            uid_state_callback_id: Mutex::new(None),
        });
        let sink: Arc<dyn AppOpsOperationEventSink> = owner.clone();
        let weak_sink = Arc::downgrade(&sink);
        activity_manager_queue
            .bind_operation_owner_sink(weak_sink.clone())
            .map_err(|error| AppOpsOperationError::Binding(error.to_owned()))?;
        let history_sink: Arc<dyn AppOpsHistoryEventSink> = owner.clone();
        activity_manager_queue
            .bind_history_sink(Arc::downgrade(&history_sink))
            .map_err(|error| AppOpsOperationError::Binding(error.to_owned()))?;
        owner
            .mode_owner
            .bind_operation_owner_sink(weak_sink)
            .map_err(|error| AppOpsOperationError::Binding(error.to_owned()))?;
        owner
            .restrictions
            .bind_transaction_gate(transaction_gate)
            .map_err(|error| AppOpsOperationError::Binding(error.to_owned()))?;
        owner
            .restrictions
            .bind_started_operation_queue(activity_manager_queue)
            .map_err(|error| AppOpsOperationError::Binding(error.to_owned()))?;

        let weak_owner = Arc::downgrade(&owner);
        let callback_id = owner
            .uid_state_tracker
            .add_uid_state_changed_callback(Arc::new(move |uid, _state, foreground| {
                if let Some(owner) = weak_owner.upgrade() {
                    lock_unpoisoned(&owner.state).known_uids.insert(uid);
                    owner.mode_owner.on_uid_state_changed(uid, foreground);
                }
            }))
            .map_err(AppOpsOperationError::UidStateCallback)?;
        *lock_unpoisoned(&owner.uid_state_callback_id) = Some(callback_id);
        Ok(owner)
    }

    /// Binds `appops_accesses.xml` writes to the one process-shared AsyncTask pool.
    ///
    /// The queue retains only a weak owner reference, avoiding a queue/owner cycle; each accepted
    /// task upgrades and retains the operation owner through its complete AtomicFile write.
    pub fn bind_async_task_recent_access_writer(
        self: &Arc<Self>,
        executor: Arc<AsyncTaskExecutor>,
    ) -> Result<(), &'static str> {
        if self.recent_access_files.is_none() {
            return Err("AppOps recent-access files are not configured");
        }
        self.activity_manager_queue
            .bind_recent_access_write_submitter(Arc::new(AppOpsRecentAccessAsyncTaskSubmitter {
                owner: Arc::downgrade(self),
                executor,
            }))
    }

    /// Injects the existing AppOps HistoricalRegistry authority without creating a thread.
    pub fn bind_historical_registry(
        &self,
        historical_registry: Arc<dyn AppOpsHistoricalRegistry>,
    ) -> Result<(), &'static str> {
        let mut slot = lock_unpoisoned(&self.historical_registry);
        if slot.is_some() {
            return Err("AppOps HistoricalRegistry is already bound");
        }
        *slot = Some(historical_registry);
        Ok(())
    }

    /// Implements `noteOperationUnchecked` after package and attribution verification.
    pub fn note_verified(
        &self,
        request: AppOpsVerifiedNote<'_>,
    ) -> Result<AppOpsOperationResult, AppOpsOperationError> {
        let _transaction = self.transaction_gate.enter();
        let should_collect_async_noted_op = request.should_collect_async_noted_op;
        let message = request.message;
        let should_collect_message = request.should_collect_message;
        let noting_uid = request.noting_uid;
        let restricted = self
            .restrictions
            .is_restricted_ungated(
                request.uid,
                request.code,
                request.package_name,
                request.attribution_tag,
                request.app_bypass,
                false,
            )
            .map_err(AppOpsOperationError::Restriction)?;
        let mode = if restricted {
            MODE_IGNORED
        } else {
            self.evaluated_mode(request.uid, request.package_name, request.code)?
        };
        let uid_state = self.uid_state_tracker.get_uid_state(request.uid);
        let key = operation_key(
            request.uid,
            request.package_name,
            request.code,
            request.attribution_tag,
        );
        self.activity_manager_queue
            .schedule_recent_access_write()
            .map_err(AppOpsOperationError::Queue)?;
        let now = self.clock.wall_time_millis();
        {
            let mut state = lock_unpoisoned(&self.state);
            ensure_operation_known(&mut state, &key);
            let operation = state.operations.entry(key.clone()).or_default();
            if mode == MODE_ALLOWED {
                operation.access_events.insert(
                    AppOpsEventKey {
                        uid_state,
                        flags: request.flags,
                    },
                    AppOpsAccessEvent {
                        note_time_millis: now,
                        duration_millis: -1,
                        proxy: request.proxy,
                    },
                );
            } else {
                record_rejection(operation, uid_state, request.flags, now);
            }
        }
        self.dispatch_historical_mutations(vec![if mode == MODE_ALLOWED {
            HistoricalMutation::Access {
                key: key.clone(),
                uid_state,
                flags: request.flags,
                access_time_millis: now,
                attribution_flags: ATTRIBUTION_FLAGS_NONE,
                attribution_chain_id: ATTRIBUTION_CHAIN_ID_NONE,
            }
        } else {
            HistoricalMutation::Reject {
                key: key.clone(),
                uid_state,
                flags: request.flags,
            }
        }]);
        self.dispatch_emissions(vec![WatcherEmission::Noted {
            key: key.clone(),
            flags: request.flags,
            result: mode,
        }]);
        if mode == MODE_ALLOWED && should_collect_async_noted_op {
            // collectAsyncNotedOp requires the message only after note side effects/callbacks.
            let message = message.ok_or_else(|| AppOpsOperationError::Thrown(
                Arc::new(super::exceptions::null_pointer())))?;
            self.async_noted.collect(
                key.uid,
                &key.package_name,
                key.code,
                key.attribution_tag.as_deref(),
                request.flags,
                message,
                should_collect_message,
                noting_uid,
                self.clock.wall_time_millis(),
            );
        }
        Ok(operation_result(&key, mode))
    }

    /// Implements Android 14's proxy-first note ordering after both parties were verified.
    pub fn note_proxy_verified(
        &self,
        request: AppOpsProxyNoteRequest<'_>,
    ) -> Result<AppOpsOperationResult, AppOpsOperationError> {
        let skip_proxy = request.requested_skip_proxy && request.caller_and_attribution_trusted;
        let proxy_trusted =
            request.proxy_has_update_app_ops_stats || request.calling_uid == request.proxied.uid;
        let proxy_message = format!("proxy {}", request.message.unwrap_or("null"));
        if !skip_proxy {
            let proxy_result = self.note_verified(AppOpsVerifiedNote {
                uid: request.proxy.uid,
                package_name: request.proxy.package_name,
                attribution_tag: request.proxy.attribution_tag,
                code: request.code,
                app_bypass: request.proxy.app_bypass,
                proxy: None,
                flags: if proxy_trusted {
                    OP_FLAG_TRUSTED_PROXY
                } else {
                    OP_FLAG_UNTRUSTED_PROXY
                },
                should_collect_async_noted_op: !proxy_trusted,
                message: Some(&proxy_message),
                should_collect_message: request.should_collect_message,
                noting_uid: request.calling_uid,
            })?;
            if proxy_result.mode != MODE_ALLOWED {
                return Ok(proxy_result_for_proxied(
                    request.proxied,
                    request.code,
                    proxy_result.mode,
                ));
            }
        }

        self.note_verified(AppOpsVerifiedNote {
            uid: request.proxied.uid,
            package_name: request.proxied.package_name,
            attribution_tag: request.proxied.attribution_tag,
            code: request.code,
            app_bypass: request.proxied.app_bypass,
            proxy: Some(proxy_info(request.proxy)),
            flags: if proxy_trusted {
                OP_FLAG_TRUSTED_PROXIED
            } else {
                OP_FLAG_UNTRUSTED_PROXIED
            },
            should_collect_async_noted_op: request.should_collect_async_noted_op,
            message: request.message,
            should_collect_message: request.should_collect_message,
            noting_uid: request.calling_uid,
        })
    }

    /// Implements `startOperationUnchecked` after package and attribution verification.
    pub fn start_verified(
        &self,
        request: AppOpsStartRequest<'_>,
    ) -> Result<AppOpsOperationResult, AppOpsOperationError> {
        let client_id = request.client_id;
        let mut resolve_client = || Ok(client_id);
        self.start_verified_with_client_resolver(request, &mut resolve_client)
    }

    /// Starts after invoking the Binder transport's death-link registration at AOSP's exact
    /// `InProgressStartOpEvent` creation boundary.
    ///
    /// Argument, package, restriction and mode rejection paths run before this callback. A link
    /// failure therefore cannot publish a running/paused event or its callbacks, while nested
    /// starts reuse the stable identity returned by the transport.
    pub fn start_verified_with_client_registration<F>(
        &self,
        request: AppOpsStartRequest<'_>,
        register_client: F,
    ) -> Result<AppOpsOperationResult, AppOpsOperationError>
    where
        F: FnOnce() -> Result<u64, String>,
    {
        let mut registration = Some(register_client);
        let mut resolve_client = || {
            registration.take().ok_or_else(|| {
                AppOpsOperationError::Binding(
                    "Binder client registration invoked more than once".to_owned(),
                )
            })?()
            .map_err(AppOpsOperationError::Binding)
        };
        self.start_verified_with_client_resolver(request, &mut resolve_client)
    }

    fn start_verified_with_client_resolver(
        &self,
        request: AppOpsStartRequest<'_>,
        resolve_client: &mut dyn FnMut() -> Result<u64, AppOpsOperationError>,
    ) -> Result<AppOpsOperationResult, AppOpsOperationError> {
        let _transaction = self.transaction_gate.enter();
        let should_collect_async_noted_op = request.should_collect_async_noted_op;
        let message = request.message;
        let should_collect_message = request.should_collect_message;
        let noting_uid = request.noting_uid;
        let restricted = self
            .restrictions
            .is_restricted_ungated(
                request.uid,
                request.code,
                request.package_name,
                request.attribution_tag,
                request.app_bypass,
                false,
            )
            .map_err(AppOpsOperationError::Restriction)?;
        let evaluated_mode =
            self.evaluated_mode(request.uid, request.package_name, request.code)?;
        let may_start = evaluated_mode == MODE_ALLOWED
            || (evaluated_mode == MODE_DEFAULT && request.start_if_mode_default);
        let key = operation_key(
            request.uid,
            request.package_name,
            request.code,
            request.attribution_tag,
        );
        self.activity_manager_queue
            .schedule_recent_access_write()
            .map_err(AppOpsOperationError::Queue)?;
        {
            let mut state = lock_unpoisoned(&self.state);
            ensure_operation_known(&mut state, &key);
            state.operations.entry(key.clone()).or_default();
        }
        if !may_start {
            if !request.dry_run {
                let uid_state = self.uid_state_tracker.get_uid_state(request.uid);
                let now = self.clock.wall_time_millis();
                let mut state = lock_unpoisoned(&self.state);
                record_rejection(
                    state.operations.entry(key.clone()).or_default(),
                    uid_state,
                    request.flags,
                    now,
                );
                drop(state);
                self.dispatch_historical_mutations(vec![HistoricalMutation::Reject {
                    key: key.clone(),
                    uid_state,
                    flags: request.flags,
                }]);
                self.dispatch_emissions(vec![WatcherEmission::Started {
                    key: key.clone(),
                    flags: request.flags,
                    result: evaluated_mode,
                    started_type: START_TYPE_FAILED,
                    attribution_flags: request.attribution_flags,
                    attribution_chain_id: request.attribution_chain_id,
                }]);
            }
            return Ok(operation_result(&key, evaluated_mode));
        }

        let result_mode = if restricted {
            MODE_IGNORED
        } else {
            MODE_ALLOWED
        };
        if request.dry_run {
            return Ok(operation_result(&key, result_mode));
        }

        let client_id = resolve_client()?;

        let uid_state = self.uid_state_tracker.get_uid_state(request.uid);
        let wall_now = self.clock.wall_time_millis();
        let elapsed_now = self.clock.elapsed_realtime_millis();
        let mut emissions = Vec::new();
        let mut history = Vec::new();
        {
            let mut state = lock_unpoisoned(&self.state);
            ensure_operation_known(&mut state, &key);
            let parent_was_running = parent_is_running(&state, &key);
            let operation = state.operations.entry(key.clone()).or_default();
            let existing_event = if restricted {
                operation.paused.get(&client_id)
            } else {
                operation.running.get(&client_id)
            };
            if existing_event.map_or(false, |event| event.uid_state != uid_state) {
                split_uid_state(
                    operation,
                    &key,
                    uid_state,
                    wall_now,
                    elapsed_now,
                    &mut history,
                );
            }
            let events = if restricted {
                &mut operation.paused
            } else {
                &mut operation.running
            };
            let event = events.entry(client_id).or_insert_with(|| InProgressEvent {
                start_time_millis: wall_now,
                start_elapsed_millis: elapsed_now,
                proxy: request.proxy,
                uid_state,
                flags: request.flags,
                unfinished_starts: 0,
                attribution_flags: request.attribution_flags,
                attribution_chain_id: request.attribution_chain_id,
            });
            event.unfinished_starts = event.unfinished_starts.wrapping_add(1);
            if !restricted && !parent_was_running {
                emissions.push(WatcherEmission::Active {
                    key: key.clone(),
                    active: true,
                    attribution_flags: request.attribution_flags,
                    attribution_chain_id: request.attribution_chain_id,
                });
            }
        }
        if !restricted {
            history.push(HistoricalMutation::Access {
                key: key.clone(),
                uid_state,
                flags: request.flags,
                access_time_millis: wall_now,
                attribution_flags: request.attribution_flags,
                attribution_chain_id: request.attribution_chain_id,
            });
        }
        self.dispatch_historical_mutations(history);
        emissions.push(WatcherEmission::Started {
            key: key.clone(),
            flags: request.flags,
            result: result_mode,
            started_type: if restricted {
                START_TYPE_FAILED
            } else {
                START_TYPE_STARTED
            },
            attribution_flags: request.attribution_flags,
            attribution_chain_id: request.attribution_chain_id,
        });
        self.dispatch_emissions(emissions);
        if !restricted && should_collect_async_noted_op {
            // Original collectAsyncNotedOp begins with Objects.requireNonNull(message),
            // AFTER publishing the started event/callbacks and BEFORE identity clear/clock.
            let message = message.ok_or_else(|| AppOpsOperationError::Thrown(
                Arc::new(super::exceptions::null_pointer())))?;
            // API 34 deliberately records direct and proxy-start async notes as `OP_FLAG_SELF`.
            self.async_noted.collect(
                key.uid,
                &key.package_name,
                key.code,
                key.attribution_tag.as_deref(),
                OP_FLAG_SELF,
                message,
                should_collect_message,
                noting_uid,
                self.clock.wall_time_millis(),
            );
        }
        Ok(operation_result(&key, result_mode))
    }

    /// Implements Android 14's proxied dry-run, proxy start, then proxied start ordering.
    pub fn start_proxy_verified(
        &self,
        request: AppOpsProxyStartRequest<'_>,
    ) -> Result<AppOpsOperationResult, AppOpsOperationError> {
        let client_id = request.client_id;
        let mut resolve_client = || Ok(client_id);
        self.start_proxy_verified_with_client_resolver(request, &mut resolve_client)
    }

    /// Proxy start with one transport-owned death registration shared by both recorded legs.
    pub fn start_proxy_verified_with_client_registration<F>(
        &self,
        request: AppOpsProxyStartRequest<'_>,
        register_client: F,
    ) -> Result<AppOpsOperationResult, AppOpsOperationError>
    where
        F: FnOnce() -> Result<u64, String>,
    {
        let mut registration = Some(register_client);
        let mut resolve_client = || {
            registration.take().ok_or_else(|| {
                AppOpsOperationError::Binding(
                    "Binder client registration invoked more than once".to_owned(),
                )
            })?()
            .map_err(AppOpsOperationError::Binding)
        };
        self.start_proxy_verified_with_client_resolver(request, &mut resolve_client)
    }

    fn start_proxy_verified_with_client_resolver(
        &self,
        request: AppOpsProxyStartRequest<'_>,
        resolve_client: &mut dyn FnMut() -> Result<u64, AppOpsOperationError>,
    ) -> Result<AppOpsOperationResult, AppOpsOperationError> {
        let skip_proxy = request.requested_skip_proxy && request.caller_and_attribution_trusted;
        let chain_trusted = request.caller_and_attribution_trusted
            && request.attribution_chain_id != ATTRIBUTION_CHAIN_ID_NONE
            && ((request.proxy_attribution_flags | request.proxied_attribution_flags)
                & ATTRIBUTION_FLAG_TRUSTED
                != 0);
        let proxy_trusted = request.proxy_has_update_app_ops_stats
            || request.calling_uid == request.proxied.uid
            || chain_trusted;
        let proxied_flags = if proxy_trusted {
            OP_FLAG_TRUSTED_PROXIED
        } else {
            OP_FLAG_UNTRUSTED_PROXIED
        };
        let proxy_message = format!("proxy {}", request.message.unwrap_or("null"));
        let mut resolved_client_id = None;
        let mut resolve_client_once = || {
            if let Some(client_id) = resolved_client_id {
                return Ok(client_id);
            }
            let client_id = resolve_client()?;
            resolved_client_id = Some(client_id);
            Ok(client_id)
        };

        if !skip_proxy {
            let dry_run = self.start_verified_with_client_resolver(
                AppOpsStartRequest {
                    uid: request.proxied.uid,
                    package_name: request.proxied.package_name,
                    attribution_tag: request.proxied.attribution_tag,
                    code: request.code,
                    client_id: request.client_id,
                    app_bypass: request.proxied.app_bypass,
                    proxy: Some(proxy_info(request.proxy)),
                    flags: proxied_flags,
                    start_if_mode_default: request.start_if_mode_default,
                    dry_run: true,
                    attribution_flags: request.proxied_attribution_flags,
                    attribution_chain_id: request.attribution_chain_id,
                    should_collect_async_noted_op: request.should_collect_async_noted_op,
                    message: request.message,
                    should_collect_message: request.should_collect_message,
                    noting_uid: request.calling_uid,
                },
                &mut resolve_client_once,
            )?;
            if !should_start_for_mode(dry_run.mode, request.start_if_mode_default) {
                return Ok(dry_run);
            }

            let proxy_result = self.start_verified_with_client_resolver(
                AppOpsStartRequest {
                    uid: request.proxy.uid,
                    package_name: request.proxy.package_name,
                    attribution_tag: request.proxy.attribution_tag,
                    code: request.code,
                    client_id: request.client_id,
                    app_bypass: request.proxy.app_bypass,
                    proxy: None,
                    flags: if proxy_trusted {
                        OP_FLAG_TRUSTED_PROXY
                    } else {
                        OP_FLAG_UNTRUSTED_PROXY
                    },
                    start_if_mode_default: request.start_if_mode_default,
                    dry_run: false,
                    attribution_flags: request.proxy_attribution_flags,
                    attribution_chain_id: request.attribution_chain_id,
                    should_collect_async_noted_op: !proxy_trusted,
                    message: Some(&proxy_message),
                    should_collect_message: request.should_collect_message,
                    noting_uid: request.calling_uid,
                },
                &mut resolve_client_once,
            )?;
            if !should_start_for_mode(proxy_result.mode, request.start_if_mode_default) {
                // Unlike noteProxyOperation, startProxyOperation returns the proxy leg's
                // SyncNotedAppOp unchanged when that leg rejects.
                return Ok(proxy_result);
            }
        }

        self.start_verified_with_client_resolver(
            AppOpsStartRequest {
                uid: request.proxied.uid,
                package_name: request.proxied.package_name,
                attribution_tag: request.proxied.attribution_tag,
                code: request.code,
                client_id: request.client_id,
                app_bypass: request.proxied.app_bypass,
                proxy: Some(AppOpsProxyInfo {
                    uid: request.proxy.uid,
                    package_name: Some(request.proxy.package_name.to_owned()),
                    attribution_tag: request.proxied_proxy_attribution_tag.map(str::to_owned),
                }),
                flags: proxied_flags,
                start_if_mode_default: request.start_if_mode_default,
                dry_run: false,
                attribution_flags: request.proxied_attribution_flags,
                attribution_chain_id: request.attribution_chain_id,
                should_collect_async_noted_op: request.should_collect_async_noted_op,
                message: request.message,
                should_collect_message: request.should_collect_message,
                noting_uid: request.calling_uid,
            },
            &mut resolve_client_once,
        )
    }

    /// Finishes one nested start. Missing operations and clients are diagnosed and ignored.
    pub fn finish_verified(
        &self,
        request: AppOpsFinishRequest<'_>,
    ) -> Result<bool, AppOpsOperationError> {
        let _transaction = self.transaction_gate.enter();
        // Package verification precedes this owner call; this lookup preserves API-34 code/UID
        // validation without changing mode state.
        self.mode_owner
            .operation_mode_decision_ungated(request.uid, request.package_name, request.code)
            .map_err(AppOpsOperationError::Mode)?;
        let key = operation_key(
            request.uid,
            request.package_name,
            request.code,
            request.attribution_tag,
        );
        self.activity_manager_queue
            .schedule_recent_access_write()
            .map_err(AppOpsOperationError::Queue)?;
        {
            let mut state = lock_unpoisoned(&self.state);
            ensure_parent_known(&mut state, &key.parent());
        }
        let wall_now = self.clock.wall_time_millis();
        let elapsed_now = self.clock.elapsed_realtime_millis();
        let (finished, emissions, history) = {
            let mut state = lock_unpoisoned(&self.state);
            finish_locked(
                &mut state,
                &key,
                request.client_id,
                wall_now,
                elapsed_now,
                true,
            )
        };
        self.dispatch_historical_mutations(history.into_iter().collect());
        self.dispatch_emissions(emissions);
        Ok(finished)
    }

    /// Finishes proxy then proxied legs, unless a trusted caller omitted the proxy leg at start.
    pub fn finish_proxy_verified(
        &self,
        request: AppOpsProxyFinishRequest<'_>,
    ) -> Result<usize, AppOpsOperationError> {
        let skip_proxy = request.requested_skip_proxy && request.caller_and_attribution_trusted;
        let mut finished = 0;
        if !skip_proxy {
            finished += usize::from(self.finish_verified(AppOpsFinishRequest {
                uid: request.proxy.uid,
                package_name: request.proxy.package_name,
                attribution_tag: request.proxy.attribution_tag,
                code: request.code,
                client_id: request.client_id,
            })?);
        }
        finished += usize::from(self.finish_verified(AppOpsFinishRequest {
            uid: request.proxied.uid,
            package_name: request.proxied.package_name,
            attribution_tag: request.proxied.attribution_tag,
            code: request.code,
            client_id: request.client_id,
        })?);
        Ok(finished)
    }

    /// Applies Binder client death to every running or paused event for that token.
    pub fn client_died(&self, client_id: u64) -> usize {
        let _transaction = self.transaction_gate.enter();
        let wall_now = self.clock.wall_time_millis();
        let elapsed_now = self.clock.elapsed_realtime_millis();
        let mut emissions = Vec::new();
        let mut history = Vec::new();
        let mut finished = 0;
        {
            let mut state = lock_unpoisoned(&self.state);
            let keys = state
                .operations
                .iter()
                .filter_map(|(key, operation)| {
                    (operation.running.contains_key(&client_id)
                        || operation.paused.contains_key(&client_id))
                    .then_some(key.clone())
                })
                .collect::<Vec<_>>();
            for key in keys {
                if let Some(operation) = state.operations.get_mut(&key) {
                    let event = if !operation.paused.is_empty() {
                        operation.paused.get_mut(&client_id)
                    } else {
                        operation.running.get_mut(&client_id)
                    };
                    if let Some(event) = event {
                        event.unfinished_starts = 1;
                    }
                }
                let (did_finish, mut callbacks, duration) =
                    finish_locked(&mut state, &key, client_id, wall_now, elapsed_now, false);
                finished += usize::from(did_finish);
                emissions.append(&mut callbacks);
                history.extend(duration);
            }
        }
        self.dispatch_historical_mutations(history);
        self.dispatch_emissions(emissions);
        finished
    }

    /// Whether this Binder identity still owns at least one running or paused start.
    ///
    /// The transport uses this only to decide when the single Native death registration for a
    /// token can be unlinked. The transaction gate keeps that decision ordered with starts,
    /// finishes, restriction transitions, and Binder death cleanup.
    pub fn has_client(&self, client_id: u64) -> bool {
        let _transaction = self.transaction_gate.enter();
        lock_unpoisoned(&self.state)
            .operations
            .values()
            .any(|operation| {
                operation.running.contains_key(&client_id)
                    || operation.paused.contains_key(&client_id)
            })
    }

    /// Runs one transport cleanup action only if the token is still inactive at this owner
    /// transaction boundary.
    pub fn with_inactive_client<T, F>(&self, client_id: u64, action: F) -> Option<T>
    where
        F: FnOnce() -> T,
    {
        let _transaction = self.transaction_gate.enter();
        let active = lock_unpoisoned(&self.state)
            .operations
            .values()
            .any(|operation| {
                operation.running.contains_key(&client_id)
                    || operation.paused.contains_key(&client_id)
            });
        (!active).then(action)
    }

    /// Whether any attribution for the exact UID/package/op is currently running.
    pub fn is_operation_active(&self, uid: u32, package_name: &str, code: u32) -> bool {
        let _transaction = self.transaction_gate.enter();
        let state = lock_unpoisoned(&self.state);
        state.operations.iter().any(|(key, operation)| {
            key.uid == uid
                && key.package_name == package_name
                && key.code == code
                && !operation.running.is_empty()
        })
    }

    /// Implements API-34 `isProxying` after Binder identity has been cleared and the proxied
    /// package name has been resolved. Running starts are projected into access events exactly as
    /// `AttributedOp.createAttributedOpEntryLocked`, then the newest proxied-flag event wins.
    pub fn is_proxying_after_caller_verification(
        &self,
        code: u32,
        proxied_uid: u32,
        proxied_package_name: &str,
        proxy_uid: u32,
        proxy_package_name: &str,
        proxy_attribution_tag: Option<&str>,
    ) -> Result<bool, AppOpsOperationError> {
        const UID_STATES: [i32; 7] = [100, 200, 300, 400, 500, 600, 700];
        const PROXIED_FLAGS: [u32; 2] = [OP_FLAG_TRUSTED_PROXIED, OP_FLAG_UNTRUSTED_PROXIED];

        let _transaction = self.transaction_gate.enter();
        let state = lock_unpoisoned(&self.state);
        let Some(operations) = self.collect_package_ops_locked(
            &state,
            proxied_uid,
            proxied_package_name,
            Some(&[code]),
        )? else {
            return Ok(false);
        };
        let Some(operation) = operations.first() else {
            return Ok(false);
        };
        if !operation
            .attributed_operations
            .iter()
            .any(|attribution| attribution.running_clients != 0)
        {
            return Ok(false);
        }

        let mut last_access: Option<&AppOpsAccessEvent> = None;
        for attribution in &operation.attributed_operations {
            let mut attribution_last: Option<&AppOpsAccessEvent> = None;
            for flag in PROXIED_FLAGS {
                for uid_state in UID_STATES {
                    let event_key = AppOpsEventKey {
                        uid_state,
                        flags: flag,
                    };
                    let Some((_, event)) = attribution
                        .access_events
                        .iter()
                        .find(|(key, _)| *key == event_key)
                    else {
                        continue;
                    };
                    if attribution_last
                        .map_or(true, |last| event.note_time_millis > last.note_time_millis)
                    {
                        attribution_last = Some(event);
                    }
                }
            }
            if let Some(event) = attribution_last {
                if last_access.map_or(true, |last| event.note_time_millis > last.note_time_millis) {
                    last_access = Some(event);
                }
            }
        }
        let Some(proxy) = last_access.and_then(|event| event.proxy.as_ref()) else {
            return Ok(false);
        };
        Ok(proxy.uid == proxy_uid
            && proxy.package_name.as_deref() == Some(proxy_package_name)
            && proxy.attribution_tag.as_deref() == proxy_attribution_tag)
    }

    /// Returns one exact attributed-operation snapshot.
    pub fn snapshot(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
        attribution_tag: Option<&str>,
    ) -> Option<AppOpsOperationSnapshot> {
        let _transaction = self.transaction_gate.enter();
        let key = operation_key(uid, package_name, code, attribution_tag);
        let state = lock_unpoisoned(&self.state);
        let operation = state.operations.get(&key)?;
        Some(AppOpsOperationSnapshot {
            uid,
            package_name: package_name.to_owned(),
            code,
            attribution_tag: attribution_tag.map(str::to_owned),
            access_events: operation
                .access_events
                .iter()
                .map(|(key, event)| (*key, event.clone()))
                .collect(),
            reject_events: operation
                .reject_events
                .iter()
                .map(|(key, event)| (*key, event.clone()))
                .collect(),
            running_clients: operation.running.len(),
            paused_clients: operation.paused.len(),
            unfinished_starts: operation
                .running
                .values()
                .chain(operation.paused.values())
                .map(|event| event.unfinished_starts)
                .fold(0, u32::wrapping_add),
        })
    }

    /// Implements `getPackagesForOps` after the Binder facade has captured caller identity and
    /// checked `GET_APP_OPS_STATS`. A caller without that permission sees only its own UID.
    pub fn get_packages_for_ops_after_caller_verification(
        &self,
        calling_uid: u32,
        has_get_app_ops_stats: bool,
        requested_ops: Option<&[u32]>,
    ) -> Result<Option<Vec<AppOpsPackageOpsSnapshot>>, AppOpsOperationError> {
        let _transaction = self.transaction_gate.enter();
        let state = lock_unpoisoned(&self.state);
        let uids = state
            .package_order
            .iter()
            .map(|(uid, _)| *uid)
            .collect::<BTreeSet<_>>();
        let mut result = Vec::new();
        let mut matched_any = false;
        for uid in uids {
            for (_, package_name) in state
                .package_order
                .iter()
                .filter(|(candidate_uid, _)| *candidate_uid == uid)
            {
                let Some(operations) = self.collect_package_ops_locked(
                    &state,
                    uid,
                    package_name,
                    requested_ops,
                )? else {
                    continue;
                };
                // Java allocates its result list before applying the caller-UID visibility gate.
                // Therefore foreign-only matches yield an empty list rather than null.
                matched_any = true;
                if has_get_app_ops_stats || calling_uid == uid {
                    result.push(AppOpsPackageOpsSnapshot {
                        package_name: Some(package_name.clone()),
                        uid,
                        operations,
                    });
                }
            }
        }
        Ok(matched_any.then_some(result))
    }

    /// Implements `getOpsForPackage` after own-package or `GET_APP_OPS_STATS` enforcement and
    /// `resolvePackageName`. A missing runtime/package-mode container returns Java null.
    pub fn get_ops_for_resolved_package_after_caller_verification(
        &self,
        uid: u32,
        resolved_package_name: &str,
        requested_ops: Option<&[u32]>,
    ) -> Result<Option<Vec<AppOpsPackageOpsSnapshot>>, AppOpsOperationError> {
        let _transaction = self.transaction_gate.enter();
        let state = lock_unpoisoned(&self.state);
        let Some(operations) = self.collect_package_ops_locked(
            &state,
            uid,
            resolved_package_name,
            requested_ops,
        )? else {
            return Ok(None);
        };
        Ok(Some(vec![AppOpsPackageOpsSnapshot {
            package_name: Some(resolved_package_name.to_owned()),
            uid,
            operations,
        }]))
    }

    /// Implements `getUidOps` after mandatory `GET_APP_OPS_STATS` enforcement. Only non-default
    /// UID modes are returned, in numeric order for null input or request order otherwise.
    pub fn get_uid_ops_after_caller_verification(
        &self,
        uid: u32,
        requested_ops: Option<&[u32]>,
    ) -> Option<Vec<AppOpsPackageOpsSnapshot>> {
        let _transaction = self.transaction_gate.enter();
        if !lock_unpoisoned(&self.state).known_uids.contains(&uid) {
            return None;
        }
        let state = self.mode_owner.snapshot();
        let modes = state.uid_modes().get(&uid)?;
        if modes.is_empty() {
            return None;
        }
        let codes = match requested_ops {
            None => modes.keys().copied().collect::<Vec<_>>(),
            Some(requested) => requested
                .iter()
                .copied()
                .filter(|code| modes.contains_key(code))
                .collect(),
        };
        if codes.is_empty() {
            return None;
        }
        let operations = codes
            .into_iter()
            .map(|code| AppOpsQueryOpEntry {
                code,
                mode: modes[&code],
                attributed_operations: Vec::new(),
            })
            .collect();
        Some(vec![AppOpsPackageOpsSnapshot {
            package_name: None,
            uid,
            operations,
        }])
    }

    /// Returns the file selected by readRecentAccesses during owner construction.
    pub fn recent_access_boot_source(&self) -> AppOpsRecentAccessLoadSource {
        lock_unpoisoned(&self.state).recent_access_load_source
    }

    /// Snapshots operation/mode state and atomically writes `appops_accesses.xml`. The process
    /// host invokes this from its shared AsyncTask-equivalent worker, never from the AMS Handler.
    pub fn write_recent_accesses(&self) -> io::Result<()> {
        let files = self.recent_access_files.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "AppOps recent-access files were not configured",
            )
        })?;
        let _file = lock_unpoisoned(&self.recent_access_persistence_lock);
        let _transaction = self.transaction_gate.enter();
        let snapshot = self
            .recent_access_snapshot_ungated()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error.to_string()))?;
        let result = files.write(&snapshot);
        if result.is_ok() {
            if let Some(history) = lock_unpoisoned(&self.historical_registry).clone() {
                history.write_and_clear_discrete_history();
            }
        }
        result
    }

    /// Flushes callbacks removed by `take_pending_writes_for_shutdown` in AOSP order, attempts
    /// both independent files even after one failure, then shuts down HistoricalRegistry.
    pub fn flush_pending_writes_for_shutdown(
        &self,
        pending: AppOpsPendingWrites,
    ) -> Result<(), AppOpsShutdownFlushError> {
        let recent_accesses = if pending.recent_accesses {
            self.write_recent_accesses()
                .err()
                .map(|error| error.to_string())
        } else {
            None
        };
        let modes = if pending.modes {
            self.mode_owner
                .write_current_state()
                .err()
                .map(|error| error.to_string())
        } else {
            None
        };
        if let Some(history) = lock_unpoisoned(&self.historical_registry).clone() {
            history.shutdown();
        }
        if recent_accesses.is_none() && modes.is_none() {
            Ok(())
        } else {
            Err(AppOpsShutdownFlushError {
                recent_accesses,
                modes,
            })
        }
    }

    /// Implements API-34 package-removal lifecycle after PackageManager supplied the full UID.
    /// Running/paused clients are finished before their removed state is released; history clear
    /// remains an immediate typed AMS-owner event.
    pub fn package_removed(
        &self,
        uid: u32,
        package_name: &str,
    ) -> Result<usize, AppOpsOperationError> {
        let _transaction = self.transaction_gate.enter();
        let uid_state_exists = {
            let state = lock_unpoisoned(&self.state);
            state.known_uids.contains(&uid)
                || state
                    .initialized_packages
                    .contains(&(uid, package_name.to_owned()))
        };
        if !uid_state_exists {
            return Ok(0);
        }
        let runtime_exists = {
            let state = lock_unpoisoned(&self.state);
            state
                .known_package_ops
                .iter()
                .any(|parent| parent.uid == uid && parent.package_name == package_name)
                || state
                    .initialized_packages
                    .contains(&(uid, package_name.to_owned()))
        };
        self.mode_owner
            .remove_package_state_ungated(uid / PER_USER_RANGE, package_name, runtime_exists)
            .map_err(AppOpsOperationError::Mode)?;

        let wall_now = self.clock.wall_time_millis();
        let elapsed_now = self.clock.elapsed_realtime_millis();
        let mut emissions = Vec::new();
        let mut history = Vec::new();
        let mut finished = 0;
        {
            let mut state = lock_unpoisoned(&self.state);
            let keys = state
                .operations
                .keys()
                .filter(|key| key.uid == uid && key.package_name == package_name)
                .cloned()
                .collect::<Vec<_>>();
            for key in &keys {
                let client_ids = state
                    .operations
                    .get(key)
                    .into_iter()
                    .flat_map(|operation| {
                        operation
                            .running
                            .keys()
                            .chain(operation.paused.keys())
                            .copied()
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>();
                for client_id in client_ids {
                    if let Some(operation) = state.operations.get_mut(key) {
                        if let Some(event) = operation
                            .running
                            .get_mut(&client_id)
                            .or_else(|| operation.paused.get_mut(&client_id))
                        {
                            event.unfinished_starts = 1;
                        }
                    }
                    let (did_finish, mut callbacks, duration) =
                        finish_locked(&mut state, key, client_id, wall_now, elapsed_now, false);
                    finished += usize::from(did_finish);
                    emissions.append(&mut callbacks);
                    history.extend(duration);
                }
            }
            state
                .operations
                .retain(|key, _| key.uid != uid || key.package_name != package_name);
            state
                .known_package_ops
                .retain(|parent| parent.uid != uid || parent.package_name != package_name);
            state
                .attribution_order
                .retain(|parent, _| parent.uid != uid || parent.package_name != package_name);
            state
                .initialized_packages
                .remove(&(uid, package_name.to_owned()));
            remove_package_order_if_empty(&mut state, uid, package_name);
        }
        self.dispatch_historical_mutations(history);
        self.dispatch_emissions(emissions);
        self.enqueue_history_clear(uid, package_name);
        Ok(finished)
    }

    /// Implements the ACTION_PACKAGE_REPLACED attribution migration. The null attribution is
    /// always retained by AppOps itself; removed named tags merge into their declared successor
    /// (or null), newest access/reject events win per state/flag key, and in-progress starts are
    /// detached without finish/history events.
    pub fn package_replaced(
        &self,
        uid: u32,
        package_name: &str,
        live_attribution_tags: &BTreeSet<Option<String>>,
        inherit_from: &BTreeMap<String, String>,
    ) -> Result<usize, AppOpsOperationError> {
        let _transaction = self.transaction_gate.enter();
        let removed_keys = {
            let state = lock_unpoisoned(&self.state);
            state.operations.keys().filter(|key| {
                key.uid == uid && key.package_name == package_name
                    && key.attribution_tag.is_some()
                    && !live_attribution_tags.contains(&key.attribution_tag)
            }).cloned().collect::<Vec<_>>()
        };
        for old_key in &removed_keys {
            {
                let mut state = lock_unpoisoned(&self.state);
                let Some(mut old) = state.operations.remove(old_key) else {
                    continue;
                };
                // Existing transport unlinking remains at the service boundary; this must not
                // emit finish/history events in place of AttributedOp.add's resource release.
                old.running.clear();
                old.paused.clear();
                let destination_tag = old_key.attribution_tag.as_deref()
                    .and_then(|tag| inherit_from.get(tag)).cloned();
                let destination_key = OperationKey {
                    uid, package_name: package_name.to_owned(), code: old_key.code,
                    attribution_tag: destination_tag.clone(),
                };
                merge_attributed_operation(state.operations.entry(destination_key).or_default(), old);
                let order = state.attribution_order.entry(old_key.parent()).or_default();
                order.retain(|tag| tag != &old_key.attribution_tag);
                if !order.contains(&destination_tag) { order.push(destination_tag); }
            }
            // Original receiver: add/remove FIRST, then scheduleFastWriteLocked for EACH
            // migrated attribution. Keep the AppOps monitor, but not its extra data mutex,
            // across Handler interaction. A failure retains this completed migration prefix.
            self.activity_manager_queue.schedule_fast_recent_access_write()
                .map_err(AppOpsOperationError::Queue)?;
        }
        Ok(removed_keys.len())
    }

    /// Holds the original AppOps monitor across User/Package queries and the complete boot pass.
    /// The callback may synchronously reenter this same monitor; it runs without the data mutex.
    pub fn initialize_package_uid_states(
        &self, inventory: impl FnOnce(&mut dyn FnMut(u32, &str)) -> Result<(), String>,
    ) -> Result<usize, String> {
        let _transaction = self.transaction_gate.enter();
        let mut initialized = 0;
        inventory(&mut |uid, package| {
            if self.initialize_package_uid_state(uid, package) { initialized += 1; }
        })?;
        Ok(initialized)
    }

    /// AppOpsService.systemReady's restored UID/package pass. Package lookup and task submission
    /// remain under the original AppOps monitor, without holding the additional data mutex.
    pub fn recover_package_uid_states(
        &self,
        mut packages_for_uid: impl FnMut(u32) -> Result<Vec<String>, String>,
        mut submit: impl FnMut(u32, String, bool) -> Result<(), String>,
    ) -> Result<(), String> {
        let _transaction = self.transaction_gate.enter();
        let uids: Vec<_> = lock_unpoisoned(&self.state).known_uids.iter().rev().copied().collect();
        for uid in uids {
            let installed = packages_for_uid(uid)?;
            if installed.is_empty() {
                self.uid_removed(uid).map_err(|error| error.to_string())?;
                continue;
            }
            let mut packages = {
                let state = lock_unpoisoned(&self.state);
                state.package_order.iter().filter(|(candidate, _)| *candidate == uid)
                    .map(|(_, package)| package.clone()).collect::<Vec<_>>()
            };
            // ArrayMap sorts by signed String.hashCode, with insertion order within collisions.
            // package_order retains insertion history; stable sorting preserves that tie order.
            native_framework::native_arrays::stable_sort_by(&mut packages, |left, right|
                package_array_hash(left).cmp(&package_array_hash(right)));
            for package in packages {
                let replaced = installed.contains(&package);
                submit(uid, package, replaced)?;
            }
        }
        Ok(())
    }

    /// Initializes PackageManager's per-user package container without clearing existing AppOps
    /// data. This is the folded `initializePackageUidStateLocked` system-ready/package-added body.
    pub fn initialize_package_uid_state(&self, uid: u32, package_name: &str) -> bool {
        let _transaction = self.transaction_gate.enter();
        let package_mode_codes = self
            .mode_owner
            .snapshot()
            .user_package_modes()
            .get(&(uid / PER_USER_RANGE))
            .and_then(|packages| packages.get(package_name))
            .map(|modes| modes.keys().copied().collect::<Vec<_>>())
            .unwrap_or_default();
        let mut state = lock_unpoisoned(&self.state);
        state.known_uids.insert(uid);
        let inserted = state
            .initialized_packages
            .insert((uid, package_name.to_owned()));
        if !state
            .package_order
            .iter()
            .any(|(candidate_uid, candidate_package)| {
                *candidate_uid == uid && candidate_package == package_name
            })
        {
            state.package_order.push((uid, package_name.to_owned()));
        }
        for code in package_mode_codes {
            state.known_package_ops.insert(ParentOperationKey {
                uid,
                package_name: package_name.to_owned(),
                code,
            });
        }
        inserted
    }

    /// Implements the TestApi `resetPackageOpsNoHistory` body after Package resolved the UID.
    /// Runtime access/start state and package modes are discarded without finish callbacks or a
    /// HistoricalRegistry clear, while both owner files receive the AOSP 10-second replacement.
    pub fn reset_package_ops_no_history(
        &self,
        uid: u32,
        package_name: &str,
    ) -> Result<bool, AppOpsOperationError> {
        let _transaction = self.transaction_gate.enter();
        let runtime_exists = {
            let state = lock_unpoisoned(&self.state);
            state
                .known_package_ops
                .iter()
                .any(|parent| parent.uid == uid && parent.package_name == package_name)
                || state
                    .operations
                    .keys()
                    .any(|key| key.uid == uid && key.package_name == package_name)
                || state
                    .initialized_packages
                    .contains(&(uid, package_name.to_owned()))
        };
        let mode_changed = self
            .mode_owner
            .remove_package_state_ungated(uid / PER_USER_RANGE, package_name, runtime_exists)
            .map_err(AppOpsOperationError::Mode)?;
        if runtime_exists {
            let mut state = lock_unpoisoned(&self.state);
            state
                .operations
                .retain(|key, _| key.uid != uid || key.package_name != package_name);
            state
                .known_package_ops
                .retain(|parent| parent.uid != uid || parent.package_name != package_name);
            state
                .attribution_order
                .retain(|parent, _| parent.uid != uid || parent.package_name != package_name);
            state
                .initialized_packages
                .remove(&(uid, package_name.to_owned()));
            remove_package_order_if_empty(&mut state, uid, package_name);
        }
        Ok(mode_changed || runtime_exists)
    }

    /// Implements API-34 UID removal: checking modes and all runtime package containers are
    /// released together and the independent recent-access callback is accelerated to 10 seconds.
    pub fn uid_removed(&self, uid: u32) -> Result<bool, AppOpsOperationError> {
        let _transaction = self.transaction_gate.enter();
        let mut package_names = {
            let state = lock_unpoisoned(&self.state);
            state
                .package_order
                .iter()
                .filter_map(|(candidate_uid, package_name)| {
                    (*candidate_uid == uid).then_some(package_name.clone())
                })
                .collect::<Vec<_>>()
        };
        let uid_state_exists = lock_unpoisoned(&self.state).known_uids.contains(&uid);
        if !uid_state_exists {
            return Ok(false);
        }
        native_framework::native_arrays::stable_sort_by(&mut package_names, |left, right|
            package_array_hash(left).cmp(&package_array_hash(right)));
        self.mode_owner
            .remove_uid_state_ungated(uid, &package_names, false)
            .map_err(AppOpsOperationError::Mode)?;
        {
            let mut state = lock_unpoisoned(&self.state);
            state.operations.retain(|key, _| key.uid != uid);
            state.known_uids.remove(&uid);
            state.known_package_ops.retain(|parent| parent.uid != uid);
            state
                .attribution_order
                .retain(|parent, _| parent.uid != uid);
            state
                .initialized_packages
                .retain(|(candidate_uid, _)| *candidate_uid != uid);
            state
                .package_order
                .retain(|(candidate_uid, _)| *candidate_uid != uid);
        }
        self.activity_manager_queue.schedule_fast_recent_access_write()
            .map_err(AppOpsOperationError::Queue)?;
        Ok(true)
    }

    /// Implements API-34 `removeUser`: all AppOps UID/package containers for the user are dropped
    /// under the shared owner transaction without synthesizing finish callbacks.
    pub fn user_removed(&self, user_id: u32) -> Result<bool, AppOpsOperationError> {
        let _transaction = self.transaction_gate.enter();
        let runtime_exists = {
            let state = lock_unpoisoned(&self.state);
            state
                .known_uids
                .iter()
                .any(|uid| *uid / PER_USER_RANGE == user_id)
                || state
                    .package_order
                    .iter()
                    .any(|(uid, _)| *uid / PER_USER_RANGE == user_id)
                || state
                    .operations
                    .keys()
                    .any(|key| key.uid / PER_USER_RANGE == user_id)
                || state
                    .initialized_packages
                    .iter()
                    .any(|(uid, _)| *uid / PER_USER_RANGE == user_id)
        };
        let mode_changed = self
            .mode_owner
            .remove_user_state_ungated(user_id, runtime_exists)
            .map_err(AppOpsOperationError::Mode)?;
        if runtime_exists {
            let mut state = lock_unpoisoned(&self.state);
            state
                .operations
                .retain(|key, _| key.uid / PER_USER_RANGE != user_id);
            state
                .known_uids
                .retain(|uid| *uid / PER_USER_RANGE != user_id);
            state
                .known_package_ops
                .retain(|parent| parent.uid / PER_USER_RANGE != user_id);
            state
                .attribution_order
                .retain(|parent, _| parent.uid / PER_USER_RANGE != user_id);
            state
                .initialized_packages
                .retain(|(uid, _)| *uid / PER_USER_RANGE != user_id);
            state
                .package_order
                .retain(|(uid, _)| *uid / PER_USER_RANGE != user_id);
        }
        Ok(mode_changed || runtime_exists)
    }

    /// Implements the locked body of API-34 `resetAllModes` after incoming-user, package lookup,
    /// and `MANAGE_APP_OPS_MODES` enforcement. Mode mutation and runtime-container pruning are one
    /// transaction; watcher and synchronous StorageManager notifications run after publication.
    pub fn reset_all_modes_after_caller_verification<E>(
        &self,
        request: AppOpsResetRequest<'_>,
        environment: &E,
    ) -> Result<AppOpsResetResult, AppOpsOperationError>
    where
        E: AppOpsResetEnvironment + ?Sized,
    {
        let transaction = self.transaction_gate.enter();
        let known_package_ops = {
            let state = lock_unpoisoned(&self.state);
            state
                .package_order
                .iter()
                .map(|(uid, package_name)| AppOpsKnownPackageOps {
                    uid: *uid,
                    package_name: package_name.clone(),
                    codes: state
                        .known_package_ops
                        .iter()
                        .filter_map(|key| {
                            (key.uid == *uid && key.package_name == *package_name)
                                .then_some(key.code)
                        })
                        .collect(),
                })
                .collect::<Vec<_>>()
        };
        let outcome = self
            .mode_owner
            .reset_all_modes_ungated(request, &known_package_ops, environment)
            .map_err(AppOpsOperationError::Mode)?;

        {
            let mut state = lock_unpoisoned(&self.state);
            for (code, uid, package_name, is_default) in &outcome.package_notifications {
                let parent = ParentOperationKey {
                    uid: *uid,
                    package_name: package_name.clone(),
                    code: *code,
                };
                if *is_default {
                    prune_parent_attributions_with_no_time(&mut state, &parent);
                } else {
                    ensure_parent_known(&mut state, &parent);
                }
            }
        }
        drop(transaction);
        self.mode_owner
            .dispatch_reset_outcome(outcome, environment)
            .map_err(AppOpsOperationError::Mode)
    }

    fn collect_package_ops_locked(
        &self,
        state: &OperationState,
        uid: u32,
        package_name: &str,
        requested_ops: Option<&[u32]>,
    ) -> Result<Option<Vec<AppOpsQueryOpEntry>>, AppOpsOperationError> {
        let available = state
            .known_package_ops
            .iter()
            .filter_map(|key| {
                (key.uid == uid && key.package_name == package_name).then_some(key.code)
            })
            .collect::<BTreeSet<_>>();
        if available.is_empty() {
            return Ok(None);
        }
        let codes = match requested_ops {
            None => available.iter().copied().collect::<Vec<_>>(),
            Some(requested) => requested
                .iter()
                .copied()
                .filter(|code| available.contains(code))
                .collect(),
        };
        if codes.is_empty() {
            return Ok(None);
        }
        let mut result = Vec::with_capacity(codes.len());
        for code in codes {
            let parent = ParentOperationKey {
                uid,
                package_name: package_name.to_owned(),
                code,
            };
            let attributed_operations = state
                .attribution_order
                .get(&parent)
                .into_iter()
                .flatten()
                .filter_map(|attribution_tag| {
                    let key = OperationKey {
                        uid,
                        package_name: package_name.to_owned(),
                        code,
                        attribution_tag: attribution_tag.clone(),
                    };
                    state.operations.get(&key).map(|operation| {
                        operation_query_snapshot_from_state(
                            &key,
                            operation,
                            self.clock.elapsed_realtime_millis(),
                        )
                    })
                })
                .collect();
            let mode = self
                .mode_owner
                .package_mode_for_operation_ungated(uid, package_name, code)
                .map_err(AppOpsOperationError::Mode)?;
            result.push(AppOpsQueryOpEntry {
                code,
                mode,
                attributed_operations,
            });
        }
        Ok(Some(result))
    }

    fn recent_access_snapshot_ungated(
        &self,
    ) -> Result<AppOpsRecentAccessState, AppOpsOperationError> {
        let state = lock_unpoisoned(&self.state);
        let uids = state
            .package_order
            .iter()
            .map(|(uid, _)| *uid)
            .collect::<BTreeSet<_>>();
        let mut packages = Vec::new();
        for uid in uids {
            for (_, package_name) in state
                .package_order
                .iter()
                .filter(|(candidate_uid, _)| *candidate_uid == uid)
            {
                let codes = state
                    .known_package_ops
                    .iter()
                    .filter_map(|parent| {
                        (parent.uid == uid && parent.package_name == *package_name)
                            .then_some(parent.code)
                    })
                    .collect::<Vec<_>>();
                if codes.is_empty() {
                    continue;
                }
                let mut operations = Vec::with_capacity(codes.len());
                for code in codes {
                    let parent = ParentOperationKey {
                        uid,
                        package_name: package_name.clone(),
                        code,
                    };
                    let (mode, default_mode) = self
                        .mode_owner
                        .package_mode_and_default_for_operation_ungated(uid, package_name, code)
                        .map_err(AppOpsOperationError::Mode)?;
                    let mut attributions = Vec::new();
                    for attribution_tag in
                        state.attribution_order.get(&parent).into_iter().flatten()
                    {
                        let key = OperationKey {
                            uid,
                            package_name: package_name.clone(),
                            code,
                            attribution_tag: attribution_tag.clone(),
                        };
                        let Some(operation) = state.operations.get(&key) else {
                            continue;
                        };
                        let event_keys = operation
                            .access_events
                            .keys()
                            .chain(operation.reject_events.keys())
                            .copied()
                            .collect::<BTreeSet<_>>();
                        let events = event_keys
                            .into_iter()
                            .map(|event_key| {
                                let access = operation.access_events.get(&event_key);
                                let reject = operation.reject_events.get(&event_key);
                                AppOpsRecentAccessEvent {
                                    uid_state: event_key.uid_state,
                                    flags: event_key.flags,
                                    access_time_millis: access
                                        .map_or(0, |event| event.note_time_millis),
                                    reject_time_millis: reject
                                        .map_or(0, |event| event.note_time_millis),
                                    duration_millis: access
                                        .map_or(-1, |event| event.duration_millis),
                                    proxy: access.and_then(|event| {
                                        event.proxy.as_ref().map(|proxy| AppOpsRecentAccessProxy {
                                            uid: proxy.uid,
                                            package_name: proxy.package_name.clone(),
                                            attribution_tag: proxy.attribution_tag.clone(),
                                        })
                                    }),
                                }
                            })
                            .collect();
                        attributions.push(AppOpsRecentAccessAttribution {
                            attribution_tag: attribution_tag.clone(),
                            events,
                        });
                    }
                    operations.push(AppOpsRecentAccessOperation {
                        code,
                        non_default_mode: (mode != default_mode).then_some(mode),
                        attributions,
                    });
                }
                packages.push(AppOpsRecentAccessPackage {
                    package_name: package_name.clone(),
                    uid,
                    operations,
                });
            }
        }
        Ok(AppOpsRecentAccessState {
            packages,
        })
    }

    /// Drains non-fatal finish and watcher diagnostics.
    pub fn drain_diagnostics(&self) -> Vec<AppOpsOperationDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.state).diagnostics)
    }

    /// Pauses or resumes eligible exact-code starts for one UID after a mode change.
    pub fn update_started_op_mode_for_uid(
        &self,
        code: u32,
        restricted: bool,
        uid: u32,
    ) -> Result<usize, AppOpsOperationError> {
        self.update_started_op_mode(code, restricted, Some(uid), None)
    }

    /// Pauses or resumes eligible exact-code starts for one user, or all users for `-1`.
    pub fn update_started_op_mode_for_user(
        &self,
        code: u32,
        restricted: bool,
        user_id: i32,
    ) -> Result<usize, AppOpsOperationError> {
        self.update_started_op_mode(code, restricted, None, Some(user_id))
    }

    fn update_started_op_mode(
        &self,
        code: u32,
        restricted: bool,
        only_uid: Option<u32>,
        user_id: Option<i32>,
    ) -> Result<usize, AppOpsOperationError> {
        let _transaction = self.transaction_gate.enter();
        self.update_started_op_mode_ungated(code, restricted, only_uid, user_id)
    }

    fn update_started_op_mode_ungated(
        &self,
        code: u32,
        restricted: bool,
        only_uid: Option<u32>,
        user_id: Option<i32>,
    ) -> Result<usize, AppOpsOperationError> {
        let candidates = {
            let state = lock_unpoisoned(&self.state);
            state
                .operations
                .keys()
                .filter(|key| {
                    key.code == code
                        && only_uid.map_or(true, |uid| key.uid == uid)
                        && user_id.map_or(true, |user_id| {
                            user_id < 0 || key.uid / PER_USER_RANGE == user_id as u32
                        })
                })
                .map(|key| (key.uid, key.package_name.clone()))
                .collect::<BTreeSet<_>>()
        };
        let mut eligible = BTreeSet::new();
        for (uid, package_name) in candidates {
            let package_mode = self
                .mode_owner
                .package_mode_for_operation_ungated(uid, &package_name, code)
                .map_err(AppOpsOperationError::Mode)?;
            if package_mode == MODE_ALLOWED || package_mode == MODE_FOREGROUND {
                eligible.insert((uid, package_name));
            }
        }

        let wall_now = self.clock.wall_time_millis();
        let elapsed_now = self.clock.elapsed_realtime_millis();
        let mut emissions = Vec::new();
        let mut history = Vec::new();
        {
            let mut state = lock_unpoisoned(&self.state);
            let keys = state
                .operations
                .keys()
                .filter(|key| {
                    key.code == code && eligible.contains(&(key.uid, key.package_name.clone()))
                })
                .cloned()
                .collect::<Vec<_>>();
            for key in keys {
                let Some(operation) = state.operations.get_mut(&key) else {
                    continue;
                };
                if restricted && !operation.running.is_empty() {
                    pause_operation(
                        operation,
                        &key,
                        wall_now,
                        elapsed_now,
                        &mut emissions,
                        &mut history,
                    );
                } else if !operation.paused.is_empty() {
                    resume_operation(
                        operation,
                        &key,
                        wall_now,
                        elapsed_now,
                        &mut emissions,
                        &mut history,
                    );
                }
            }
        }
        let count = emissions.len();
        self.dispatch_historical_mutations(history);
        self.dispatch_emissions(emissions);
        Ok(count)
    }

    fn on_uid_state_changed_ungated(&self, uid: u32) {
        let uid_state = self.uid_state_tracker.get_uid_state(uid);
        let wall_now = self.clock.wall_time_millis();
        let elapsed_now = self.clock.elapsed_realtime_millis();
        let mut history = Vec::new();
        {
            let mut state = lock_unpoisoned(&self.state);
            for (key, operation) in &mut state.operations {
                if key.uid == uid {
                    split_uid_state(
                        operation,
                        key,
                        uid_state,
                        wall_now,
                        elapsed_now,
                        &mut history,
                    );
                }
            }
        }
        self.dispatch_historical_mutations(history);
    }

    fn evaluated_mode(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
    ) -> Result<i32, AppOpsOperationError> {
        let decision = self
            .mode_owner
            .operation_mode_decision_ungated(uid, package_name, code)
            .map_err(AppOpsOperationError::Mode)?;
        let evaluation_code = if decision.uid_override {
            code
        } else {
            decision.switch_code
        };
        Ok(self
            .uid_state_tracker
            .eval_mode(uid, evaluation_code, decision.raw_mode))
    }

    fn dispatch_emissions(&self, emissions: Vec<WatcherEmission>) {
        for emission in emissions {
            let result = match emission {
                WatcherEmission::Active {
                    key,
                    active,
                    attribution_flags,
                    attribution_chain_id,
                } => self.watchers.notify_active_changed(
                    key.code,
                    key.uid,
                    &key.package_name,
                    key.attribution_tag.as_deref(),
                    active,
                    attribution_flags,
                    attribution_chain_id,
                ),
                WatcherEmission::Started {
                    key,
                    flags,
                    result,
                    started_type,
                    attribution_flags,
                    attribution_chain_id,
                } => self.watchers.notify_started(
                    key.code,
                    key.uid,
                    &key.package_name,
                    key.attribution_tag.as_deref(),
                    flags,
                    result,
                    started_type,
                    attribution_flags,
                    attribution_chain_id,
                ),
                WatcherEmission::Noted { key, flags, result } => self.watchers.notify_noted(
                    key.code,
                    key.uid,
                    &key.package_name,
                    key.attribution_tag.as_deref(),
                    flags,
                    result,
                ),
            };
            if let Err(error) = result {
                lock_unpoisoned(&self.state)
                    .diagnostics
                    .push(AppOpsOperationDiagnostic::Watcher(error));
            }
        }
    }

    fn dispatch_historical_mutations(&self, mutations: Vec<HistoricalMutation>) {
        if mutations.is_empty() {
            return;
        }
        let history = lock_unpoisoned(&self.historical_registry).clone();
        let Some(history) = history else {
            return;
        };
        for mutation in mutations {
            match mutation {
                HistoricalMutation::Access {
                    key,
                    uid_state,
                    flags,
                    access_time_millis,
                    attribution_flags,
                    attribution_chain_id,
                } => history.increment_op_accessed_count(
                    key.code,
                    key.uid,
                    &key.package_name,
                    key.attribution_tag.as_deref(),
                    uid_state,
                    flags,
                    access_time_millis,
                    attribution_flags,
                    attribution_chain_id,
                ),
                HistoricalMutation::Reject {
                    key,
                    uid_state,
                    flags,
                } => history.increment_op_rejected(
                    key.code,
                    key.uid,
                    &key.package_name,
                    key.attribution_tag.as_deref(),
                    uid_state,
                    flags,
                ),
                HistoricalMutation::Duration {
                    key,
                    uid_state,
                    flags,
                    event_start_time_millis,
                    duration_millis,
                    attribution_flags,
                    attribution_chain_id,
                } => history.increase_op_access_duration(
                    key.code,
                    key.uid,
                    &key.package_name,
                    key.attribution_tag.as_deref(),
                    uid_state,
                    flags,
                    event_start_time_millis,
                    duration_millis,
                    attribution_flags,
                    attribution_chain_id,
                ),
            }
        }
    }

    fn enqueue_history_clear(&self, uid: u32, package_name: &str) {
        let request_id = {
            let mut state = lock_unpoisoned(&self.state);
            let request_id = state.next_history_clear_id;
            state.next_history_clear_id = state.next_history_clear_id.wrapping_add(1).max(1);
            state
                .pending_history_clears
                .insert(request_id, (uid, package_name.to_owned()));
            request_id
        };
        if let Err(error) = self
            .activity_manager_queue
            .enqueue_history_clear(request_id)
        {
            let mut state = lock_unpoisoned(&self.state);
            state.pending_history_clears.remove(&request_id);
            state
                .diagnostics
                .push(AppOpsOperationDiagnostic::HistoryScheduleFailed(error));
        }
    }
}

impl AppOpsHistoryEventSink for AppOpsOperationOwner {
    fn clear_history(&self, request_id: u64) -> Result<(), String> {
        let (uid, package_name) = lock_unpoisoned(&self.state)
            .pending_history_clears
            .remove(&request_id)
            .ok_or_else(|| format!("unknown AppOps history-clear request {request_id}"))?;
        let history = lock_unpoisoned(&self.historical_registry)
            .clone()
            .ok_or_else(|| "AppOps HistoricalRegistry was not bound".to_owned())?;
        history.clear_history(uid, &package_name);
        Ok(())
    }
}

impl AppOpsOperationEventSink for AppOpsOperationOwner {
    fn on_uid_mode_edited(&self, uid: u32) -> Result<(), String> {
        lock_unpoisoned(&self.state).known_uids.insert(uid);
        Ok(())
    }

    fn update_started_op_mode_for_uid(
        &self,
        code: u32,
        restricted: bool,
        uid: u32,
    ) -> Result<(), String> {
        self.update_started_op_mode_ungated(code, restricted, Some(uid), None)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn update_started_op_mode_for_user(
        &self,
        code: u32,
        restricted: bool,
        user_id: i32,
    ) -> Result<(), String> {
        AppOpsOperationOwner::update_started_op_mode_for_user(self, code, restricted, user_id)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn on_uid_state_changed(&self, uid: u32) -> Result<(), String> {
        self.on_uid_state_changed_ungated(uid);
        Ok(())
    }

    fn on_package_mode_edited(
        &self,
        code: u32,
        uid: u32,
        package_name: &str,
        changed: bool,
        is_default: bool,
    ) -> Result<(), String> {
        // AppOpsService.setMode calls its own scheduleFastWriteLocked after the checking-service
        // mode edit. That runner writes appops_accesses.xml; it is independent from the normal
        // appops.xml callback scheduled by AppOpsCheckingServiceImpl.
        let schedule_result = if changed {
            self.activity_manager_queue
                .schedule_fast_recent_access_write()
        } else {
            self.activity_manager_queue.schedule_recent_access_write()
        };
        if let Err(error) = schedule_result {
            lock_unpoisoned(&self.state)
                .diagnostics
                .push(AppOpsOperationDiagnostic::RecentAccessScheduleFailed(error));
            return Err(error.to_string());
        }
        let parent = ParentOperationKey {
            uid,
            package_name: package_name.to_owned(),
            code,
        };
        let mut state = lock_unpoisoned(&self.state);
        if changed && is_default {
            prune_parent_attributions_with_no_time(&mut state, &parent);
        } else {
            ensure_parent_known(&mut state, &parent);
        }
        Ok(())
    }
}

impl Drop for AppOpsOperationOwner {
    fn drop(&mut self) {
        if let Some(callback_id) = lock_unpoisoned(&self.uid_state_callback_id).take() {
            let _ = self
                .uid_state_tracker
                .remove_uid_state_changed_callback(callback_id);
        }
    }
}

fn operation_key(
    uid: u32,
    package_name: &str,
    code: u32,
    attribution_tag: Option<&str>,
) -> OperationKey {
    OperationKey {
        uid,
        package_name: package_name.to_owned(),
        code,
        attribution_tag: attribution_tag.map(str::to_owned),
    }
}

fn hydrate_recent_access_state(state: &mut OperationState, recent: AppOpsRecentAccessState) {
    for package in recent.packages {
        // readUid creates the UidState before reading any <op>. An empty UID node does not
        // create a package Ops container, but must still make the runtime UID observable.
        state.known_uids.insert(package.uid);
        for operation in package.operations {
            let parent = ParentOperationKey {
                uid: package.uid,
                package_name: package.package_name.clone(),
                code: operation.code,
            };
            state.operations.retain(|key, _| key.parent() != parent);
            state.known_package_ops.remove(&parent);
            state.attribution_order.remove(&parent);
            ensure_parent_known(state, &parent);
            for attribution in operation.attributions {
                let key = OperationKey {
                    uid: package.uid,
                    package_name: package.package_name.clone(),
                    code: operation.code,
                    attribution_tag: attribution.attribution_tag,
                };
                ensure_operation_known(state, &key);
                let attributed = state.operations.entry(key).or_default();
                for event in attribution.events {
                    let event_key = AppOpsEventKey {
                        uid_state: event.uid_state,
                        flags: event.flags,
                    };
                    if event.access_time_millis > 0 {
                        attributed.access_events.insert(
                            event_key,
                            AppOpsAccessEvent {
                                note_time_millis: event.access_time_millis,
                                duration_millis: event.duration_millis,
                                proxy: event.proxy.map(|proxy| AppOpsProxyInfo {
                                    uid: proxy.uid,
                                    package_name: proxy.package_name,
                                    attribution_tag: proxy.attribution_tag,
                                }),
                            },
                        );
                    }
                    if event.reject_time_millis > 0 {
                        attributed.reject_events.insert(
                            event_key,
                            AppOpsAccessEvent {
                                note_time_millis: event.reject_time_millis,
                                duration_millis: -1,
                                proxy: None,
                            },
                        );
                    }
                }
            }
        }
    }
}

fn operation_result(key: &OperationKey, mode: i32) -> AppOpsOperationResult {
    AppOpsOperationResult {
        mode,
        code: key.code,
        attribution_tag: key.attribution_tag.clone(),
        package_name: key.package_name.clone(),
    }
}

fn operation_snapshot_from_state(
    key: &OperationKey,
    operation: &AttributedOperation,
) -> AppOpsOperationSnapshot {
    AppOpsOperationSnapshot {
        uid: key.uid,
        package_name: key.package_name.clone(),
        code: key.code,
        attribution_tag: key.attribution_tag.clone(),
        access_events: operation
            .access_events
            .iter()
            .map(|(event_key, event)| (*event_key, event.clone()))
            .collect(),
        reject_events: operation
            .reject_events
            .iter()
            .map(|(event_key, event)| (*event_key, event.clone()))
            .collect(),
        running_clients: operation.running.len(),
        paused_clients: operation.paused.len(),
        unfinished_starts: operation
            .running
            .values()
            .chain(operation.paused.values())
            .map(|event| event.unfinished_starts)
            .fold(0, u32::wrapping_add),
    }
}

fn operation_query_snapshot_from_state(
    key: &OperationKey,
    operation: &AttributedOperation,
    now_elapsed_millis: u64,
) -> AppOpsOperationSnapshot {
    let mut snapshot = operation_snapshot_from_state(key, operation);
    let mut access_events = snapshot
        .access_events
        .into_iter()
        .collect::<BTreeMap<_, _>>();
    for event in operation.running.values() {
        let duration_millis =
            i64::try_from(now_elapsed_millis.saturating_sub(event.start_elapsed_millis))
                .unwrap_or(i64::MAX);
        access_events.insert(
            AppOpsEventKey {
                uid_state: event.uid_state,
                flags: event.flags,
            },
            AppOpsAccessEvent {
                note_time_millis: event.start_time_millis,
                duration_millis,
                proxy: event.proxy.clone(),
            },
        );
    }
    snapshot.access_events = access_events.into_iter().collect();
    snapshot
}

fn package_array_hash(package: &str) -> i32 {
    package.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

fn ensure_operation_known(state: &mut OperationState, key: &OperationKey) {
    let parent = key.parent();
    ensure_parent_known(state, &parent);
    let attributions = state.attribution_order.entry(parent).or_default();
    if !attributions.contains(&key.attribution_tag) {
        attributions.push(key.attribution_tag.clone());
    }
}

fn ensure_parent_known(state: &mut OperationState, parent: &ParentOperationKey) {
    state.known_uids.insert(parent.uid);
    state
        .initialized_packages
        .insert((parent.uid, parent.package_name.clone()));
    if state.known_package_ops.insert(parent.clone())
        && !state
            .package_order
            .iter()
            .any(|(uid, package_name)| *uid == parent.uid && package_name == &parent.package_name)
    {
        state
            .package_order
            .push((parent.uid, parent.package_name.clone()));
    }
}

fn remove_package_order_if_empty(state: &mut OperationState, uid: u32, package_name: &str) {
    if !state
        .known_package_ops
        .iter()
        .any(|key| key.uid == uid && key.package_name == package_name)
        && !state
            .initialized_packages
            .contains(&(uid, package_name.to_owned()))
    {
        state
            .package_order
            .retain(|(candidate_uid, candidate_package)| {
                *candidate_uid != uid || candidate_package != package_name
            });
    }
}

/// Mirrors `Op.removeAttributionsWithNoTime` followed by `pruneOpLocked`/resetAllModes package
/// cleanup. Running and paused starts deliberately do not count as retained time in API 34.
fn prune_parent_attributions_with_no_time(state: &mut OperationState, parent: &ParentOperationKey) {
    let removed_tags = state
        .operations
        .iter()
        .filter_map(|(key, operation)| {
            (key.parent() == *parent
                && operation.access_events.is_empty()
                && operation.reject_events.is_empty())
            .then_some(key.attribution_tag.clone())
        })
        .collect::<BTreeSet<_>>();
    state.operations.retain(|key, operation| {
        key.parent() != *parent
            || !operation.access_events.is_empty()
            || !operation.reject_events.is_empty()
    });
    if let Some(order) = state.attribution_order.get_mut(parent) {
        order.retain(|tag| !removed_tags.contains(tag));
    }

    if !state.operations.keys().any(|key| key.parent() == *parent) {
        state.known_package_ops.remove(parent);
        state.attribution_order.remove(parent);
        if !state.known_package_ops.iter().any(|candidate| {
            candidate.uid == parent.uid && candidate.package_name == parent.package_name
        }) {
            state
                .initialized_packages
                .remove(&(parent.uid, parent.package_name.clone()));
        }
        remove_package_order_if_empty(state, parent.uid, &parent.package_name);
    }
}

fn merge_attributed_operation(destination: &mut AttributedOperation, source: AttributedOperation) {
    for (key, event) in source.access_events {
        if destination.access_events.get(&key).map_or(true, |current| {
            event.note_time_millis > current.note_time_millis
        }) {
            destination.access_events.insert(key, event);
        }
    }
    for (key, event) in source.reject_events {
        if destination.reject_events.get(&key).map_or(true, |current| {
            event.note_time_millis > current.note_time_millis
        }) {
            destination.reject_events.insert(key, event);
        }
    }
}

fn proxy_info(party: AppOpsVerifiedProxyParty<'_>) -> AppOpsProxyInfo {
    AppOpsProxyInfo {
        uid: party.uid,
        package_name: Some(party.package_name.to_owned()),
        attribution_tag: party.attribution_tag.map(str::to_owned),
    }
}

fn proxy_result_for_proxied(
    proxied: AppOpsVerifiedProxyParty<'_>,
    code: u32,
    mode: i32,
) -> AppOpsOperationResult {
    AppOpsOperationResult {
        mode,
        code,
        attribution_tag: proxied.attribution_tag.map(str::to_owned),
        package_name: proxied.package_name.to_owned(),
    }
}

fn should_start_for_mode(mode: i32, start_if_mode_default: bool) -> bool {
    mode == MODE_ALLOWED || (mode == MODE_DEFAULT && start_if_mode_default)
}

fn record_rejection(
    operation: &mut AttributedOperation,
    uid_state: i32,
    flags: u32,
    wall_now: i64,
) {
    operation.reject_events.insert(
        AppOpsEventKey { uid_state, flags },
        AppOpsAccessEvent {
            note_time_millis: wall_now,
            duration_millis: -1,
            proxy: None,
        },
    );
}

fn record_finished_access(
    operation: &mut AttributedOperation,
    event: &InProgressEvent,
    elapsed_now: u64,
) -> i64 {
    let duration = elapsed_now.saturating_sub(event.start_elapsed_millis);
    let duration_millis = i64::try_from(duration).unwrap_or(i64::MAX);
    operation.access_events.insert(
        AppOpsEventKey {
            uid_state: event.uid_state,
            flags: event.flags,
        },
        AppOpsAccessEvent {
            note_time_millis: event.start_time_millis,
            duration_millis,
            proxy: event.proxy.clone(),
        },
    );
    duration_millis
}

fn parent_is_running(state: &OperationState, key: &OperationKey) -> bool {
    state.operations.iter().any(|(candidate, operation)| {
        candidate.uid == key.uid
            && candidate.package_name == key.package_name
            && candidate.code == key.code
            && !operation.running.is_empty()
    })
}

fn finish_locked(
    state: &mut OperationState,
    key: &OperationKey,
    client_id: u64,
    _wall_now: i64,
    elapsed_now: u64,
    diagnose: bool,
) -> (bool, Vec<WatcherEmission>, Option<HistoricalMutation>) {
    if !state.operations.contains_key(key) {
        if diagnose {
            state
                .diagnostics
                .push(AppOpsOperationDiagnostic::FinishMissingOperation(
                    key.public(),
                ));
        }
        return (false, Vec::new(), None);
    }

    let mut finished_running = None;
    let mut finished = false;
    let mut history = None;
    {
        let operation = state.operations.get_mut(key).unwrap();
        if let Some(event) = operation.running.get_mut(&client_id) {
            if event.unfinished_starts > 1 {
                event.unfinished_starts -= 1;
                return (true, Vec::new(), None);
            }
            finished_running = operation.running.remove(&client_id);
            if let Some(event) = &finished_running {
                let duration_millis = record_finished_access(operation, event, elapsed_now);
                history = Some(HistoricalMutation::Duration {
                    key: key.clone(),
                    uid_state: event.uid_state,
                    flags: event.flags,
                    event_start_time_millis: event.start_time_millis,
                    duration_millis,
                    attribution_flags: event.attribution_flags,
                    attribution_chain_id: event.attribution_chain_id,
                });
            }
            finished = true;
        } else if let Some(event) = operation.paused.get_mut(&client_id) {
            if event.unfinished_starts > 1 {
                event.unfinished_starts -= 1;
                return (true, Vec::new(), None);
            }
            operation.paused.remove(&client_id);
            finished = true;
        }
    }

    if !finished {
        if diagnose {
            state
                .diagnostics
                .push(AppOpsOperationDiagnostic::FinishUnknownClient {
                    operation: key.public(),
                    client_id,
                });
        }
        return (false, Vec::new(), None);
    }

    let mut emissions = Vec::new();
    if let Some(event) = finished_running {
        if !parent_is_running(state, key) {
            emissions.push(WatcherEmission::Active {
                key: key.clone(),
                active: false,
                attribution_flags: event.attribution_flags,
                attribution_chain_id: event.attribution_chain_id,
            });
        }
    }
    (true, emissions, history)
}

fn split_uid_state(
    operation: &mut AttributedOperation,
    key: &OperationKey,
    new_uid_state: i32,
    wall_now: i64,
    elapsed_now: u64,
    history: &mut Vec<HistoricalMutation>,
) {
    if !operation.running.is_empty() {
        let running_ids = operation.running.keys().copied().collect::<Vec<_>>();
        for client_id in running_ids {
            let Some(mut event) = operation.running.remove(&client_id) else {
                continue;
            };
            if event.uid_state != new_uid_state {
                let duration_millis = record_finished_access(operation, &event, elapsed_now);
                history.push(HistoricalMutation::Duration {
                    key: key.clone(),
                    uid_state: event.uid_state,
                    flags: event.flags,
                    event_start_time_millis: event.start_time_millis,
                    duration_millis,
                    attribution_flags: event.attribution_flags,
                    attribution_chain_id: event.attribution_chain_id,
                });
                event.uid_state = new_uid_state;
                event.start_time_millis = wall_now;
                event.start_elapsed_millis = elapsed_now;
                history.push(HistoricalMutation::Access {
                    key: key.clone(),
                    uid_state: new_uid_state,
                    flags: event.flags,
                    access_time_millis: wall_now,
                    attribution_flags: event.attribution_flags,
                    attribution_chain_id: event.attribution_chain_id,
                });
            }
            operation.running.insert(client_id, event);
        }
    } else {
        for event in operation.paused.values_mut() {
            if event.uid_state != new_uid_state {
                event.uid_state = new_uid_state;
                event.start_time_millis = wall_now;
                event.start_elapsed_millis = elapsed_now;
            }
        }
    }
}

fn pause_operation(
    operation: &mut AttributedOperation,
    key: &OperationKey,
    _wall_now: i64,
    elapsed_now: u64,
    emissions: &mut Vec<WatcherEmission>,
    history: &mut Vec<HistoricalMutation>,
) {
    let running = std::mem::take(&mut operation.running);
    for (client_id, event) in running {
        let duration_millis = record_finished_access(operation, &event, elapsed_now);
        history.push(HistoricalMutation::Duration {
            key: key.clone(),
            uid_state: event.uid_state,
            flags: event.flags,
            event_start_time_millis: event.start_time_millis,
            duration_millis,
            attribution_flags: event.attribution_flags,
            attribution_chain_id: event.attribution_chain_id,
        });
        emissions.push(WatcherEmission::Active {
            key: key.clone(),
            active: false,
            attribution_flags: event.attribution_flags,
            attribution_chain_id: event.attribution_chain_id,
        });
        operation.paused.insert(client_id, event);
    }
}

fn resume_operation(
    operation: &mut AttributedOperation,
    key: &OperationKey,
    wall_now: i64,
    elapsed_now: u64,
    emissions: &mut Vec<WatcherEmission>,
    history: &mut Vec<HistoricalMutation>,
) {
    let should_send_active = !operation.paused.is_empty() && operation.running.is_empty();
    let paused = std::mem::take(&mut operation.paused);
    for (client_id, mut event) in paused {
        event.start_time_millis = wall_now;
        event.start_elapsed_millis = elapsed_now;
        history.push(HistoricalMutation::Access {
            key: key.clone(),
            uid_state: event.uid_state,
            flags: event.flags,
            access_time_millis: wall_now,
            attribution_flags: event.attribution_flags,
            attribution_chain_id: event.attribution_chain_id,
        });
        if should_send_active {
            emissions.push(WatcherEmission::Active {
                key: key.clone(),
                active: true,
                attribution_flags: event.attribution_flags,
                attribution_chain_id: event.attribution_chain_id,
            });
        }
        emissions.push(WatcherEmission::Started {
            key: key.clone(),
            flags: event.flags,
            result: MODE_ALLOWED,
            started_type: START_TYPE_RESUMED,
            attribution_flags: event.attribution_flags,
            attribution_chain_id: event.attribution_chain_id,
        });
        operation.running.insert(client_id, event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{
        AppOpsActiveChanged, AppOpsActiveWatcherRegistration, AppOpsActivityManagerQueue,
        AppOpsAsyncNotedOp, AppOpsModeWatcherEnvironment, AppOpsModeWatcherRegistration,
        AppOpsModeWatchers, AppOpsNoted, AppOpsNotedWatcherRegistration,
        AppOpsOperationWatcherEnvironment, AppOpsResetChange, AppOpsResetEnvironment,
        AppOpsRuntimeMessageCollector, AppOpsStarted, AppOpsStartedWatcherRegistration,
        AppOpsUidStateEnvironment, AppOpsUidStateSettleTimes, PROCESS_CAPABILITY_NONE,
        PROCESS_STATE_TOP, UID_STATE_TOP,
    };
    use crate::native_appops_state::{AppOpCatalog, AppOpsFiles, AppOpsState};
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[derive(Default)]
    struct Environment;

    impl AppOpsUidStateEnvironment for Environment {
        fn is_pending_top_uid(&self, _uid: u32) -> bool {
            false
        }

        fn is_temp_allowlisted_for_fgs_while_in_use(&self, _uid: u32) -> bool {
            false
        }
    }

    impl AppOpsOperationWatcherEnvironment for Environment {
        fn may_read_restricted_op(&self, _calling_pid: i32, _calling_uid: u32) -> bool {
            true
        }
    }

    impl AppOpsModeWatcherEnvironment for Environment {
        fn packages_for_uid(&self, _uid: u32) -> Result<Vec<String>, String> {
            Ok(Vec::new())
        }

        fn may_read_restricted_op(&self, _calling_pid: i32, _calling_uid: u32) -> bool {
            true
        }
    }

    #[derive(Default)]
    struct ResetEnvironment {
        packages: Mutex<BTreeMap<u32, Vec<String>>>,
        uid_role_grants: Mutex<BTreeSet<(u32, u32)>>,
        package_role_grants: Mutex<BTreeSet<(String, u32, u32)>>,
        deferred_ops: Mutex<BTreeSet<u32>>,
        deferred_calls: Mutex<Vec<(u32, Option<String>, i32)>>,
        deferred_uid_mutation: Mutex<Option<(AppOpsModeOwner, u32, u32, i32)>>,
        changes: Mutex<Vec<AppOpsResetChange>>,
        publication_owner: Mutex<Option<AppOpsModeOwner>>,
        published_states: Mutex<Vec<(Option<i32>, Option<i32>)>>,
    }

    impl AppOpsResetEnvironment for ResetEnvironment {
        fn packages_for_uid(&self, uid: u32) -> Result<Vec<String>, String> {
            Ok(lock_unpoisoned(&self.packages)
                .get(&uid)
                .cloned()
                .unwrap_or_default())
        }

        fn package_uid(&self, user_id: u32, package_name: &str) -> Result<Option<u32>, String> {
            Ok(lock_unpoisoned(&self.packages)
                .iter()
                .find_map(|(uid, packages)| {
                    (*uid / PER_USER_RANGE == user_id
                        && packages.iter().any(|package| package == package_name))
                    .then_some(*uid)
                }))
        }

        fn is_uid_op_granted_by_role(&self, uid: u32, code: u32) -> Result<bool, String> {
            Ok(lock_unpoisoned(&self.uid_role_grants).contains(&(uid, code)))
        }

        fn is_package_op_granted_by_role(
            &self,
            package_name: &str,
            uid: u32,
            code: u32,
        ) -> Result<bool, String> {
            Ok(lock_unpoisoned(&self.package_role_grants).contains(&(
                package_name.to_owned(),
                uid,
                code,
            )))
        }

        fn should_defer_reset_to_device_policy(&self, code: u32) -> Result<bool, String> {
            Ok(lock_unpoisoned(&self.deferred_ops).contains(&code))
        }

        fn defer_reset_to_device_policy(
            &self,
            code: u32,
            requested_package_name: Option<&str>,
            requested_user_id: i32,
        ) -> Result<(), String> {
            lock_unpoisoned(&self.deferred_calls).push((
                code,
                requested_package_name.map(str::to_owned),
                requested_user_id,
            ));
            if let Some((owner, uid, mutation_code, mode)) =
                lock_unpoisoned(&self.deferred_uid_mutation).clone()
            {
                owner
                    .set_uid_mode(uid, mutation_code, mode)
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        }

        fn notify_mode_changed_sync(&self, change: &AppOpsResetChange) -> Result<(), String> {
            lock_unpoisoned(&self.changes).push(change.clone());
            let Some(owner) = lock_unpoisoned(&self.publication_owner).clone() else {
                return Ok(());
            };
            let snapshot = owner.snapshot();
            let uid_mode = snapshot
                .uid_modes()
                .get(&change.uid)
                .and_then(|modes| modes.get(&change.code))
                .copied();
            let package_mode = snapshot
                .user_package_modes()
                .get(&(change.uid / PER_USER_RANGE))
                .and_then(|packages| packages.get(&change.package_name))
                .and_then(|modes| modes.get(&change.code))
                .copied();
            lock_unpoisoned(&self.published_states).push((uid_mode, package_mode));
            Ok(())
        }
    }

    struct HistoricalRegistry {
        events: Arc<Mutex<Vec<String>>>,
        mutations: Mutex<Vec<HistoricalMutation>>,
        discrete_writes: AtomicU64,
        shutdowns: AtomicU64,
    }

    impl HistoricalRegistry {
        fn new(events: Arc<Mutex<Vec<String>>>) -> Self {
            Self {
                events,
                mutations: Mutex::new(Vec::new()),
                discrete_writes: AtomicU64::new(0),
                shutdowns: AtomicU64::new(0),
            }
        }
    }

    impl AppOpsHistoricalRegistry for HistoricalRegistry {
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
            lock_unpoisoned(&self.mutations).push(HistoricalMutation::Access {
                key: operation_key(uid, package_name, op_code, attribution_tag),
                uid_state,
                flags,
                access_time_millis,
                attribution_flags,
                attribution_chain_id,
            });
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
            lock_unpoisoned(&self.mutations).push(HistoricalMutation::Reject {
                key: operation_key(uid, package_name, op_code, attribution_tag),
                uid_state,
                flags,
            });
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
            lock_unpoisoned(&self.mutations).push(HistoricalMutation::Duration {
                key: operation_key(uid, package_name, op_code, attribution_tag),
                uid_state,
                flags,
                event_start_time_millis,
                duration_millis: increment_millis,
                attribution_flags,
                attribution_chain_id,
            });
        }

        fn clear_history(&self, uid: u32, package_name: &str) {
            lock_unpoisoned(&self.events).push(format!("history:{uid}:{package_name}"));
        }

        fn write_and_clear_discrete_history(&self) {
            self.discrete_writes.fetch_add(1, Ordering::SeqCst);
        }

        fn shutdown(&self) {
            self.shutdowns.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[derive(Default)]
    struct RuntimeMessages(Mutex<Vec<String>>);

    impl AppOpsRuntimeMessageCollector for RuntimeMessages {
        fn report_async_runtime_access_message(
            &self,
            _uid: u32,
            _package_name: &str,
            _code: u32,
            _attribution_tag: Option<&str>,
            message: &str,
        ) {
            lock_unpoisoned(&self.0).push(message.to_owned());
        }
    }

    struct TestClock {
        wall: AtomicI64,
        elapsed: AtomicU64,
    }

    impl TestClock {
        fn new() -> Self {
            Self {
                wall: AtomicI64::new(1_000),
                elapsed: AtomicU64::new(100),
            }
        }

        fn advance(&self, millis: u64) {
            self.wall.fetch_add(millis as i64, Ordering::SeqCst);
            self.elapsed.fetch_add(millis, Ordering::SeqCst);
        }
    }

    impl AppOpsOperationClock for TestClock {
        fn wall_time_millis(&self) -> i64 {
            self.wall.load(Ordering::SeqCst)
        }

        fn elapsed_realtime_millis(&self) -> u64 {
            self.elapsed.load(Ordering::SeqCst)
        }
    }

    struct Runtime {
        queue: AppOpsActivityManagerQueue,
        modes: AppOpsModeOwner,
        mode_watchers: Arc<AppOpsModeWatchers>,
        restrictions: Arc<AppOpsRestrictionAuthority>,
        tracker: Arc<AppOpsUidStateTracker>,
        watchers: Arc<AppOpsOperationWatchers>,
        async_noted: Arc<AppOpsAsyncNotedOps>,
        runtime_messages: Arc<RuntimeMessages>,
        operations: Arc<AppOpsOperationOwner>,
        clock: Arc<TestClock>,
    }

    fn runtime() -> Runtime {
        runtime_with_recent_accesses(None)
    }

    fn runtime_with_recent_accesses(
        recent_access_files: Option<AppOpsRecentAccessFiles>,
    ) -> Runtime {
        runtime_with_initial_modes(recent_access_files, AppOpsState::default())
    }

    fn runtime_with_initial_modes(
        recent_access_files: Option<AppOpsRecentAccessFiles>,
        initial_modes: AppOpsState,
    ) -> Runtime {
        let queue = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let catalog = AppOpCatalog::api34(MODE_DEFAULT).unwrap();
        let mode_files = recent_access_files
            .as_ref()
            .map(|files| AppOpsFiles::new(files.legacy_modes_path()))
            .unwrap_or_else(|| AppOpsFiles::new("/tmp/native-appops-operation-test.xml"));
        let environment = Arc::new(Environment);
        let mode_watchers =
            AppOpsModeWatchers::attach(queue.handle(), catalog.clone(), environment.clone())
                .unwrap();
        let modes = AppOpsModeOwner::new_with_mode_watchers(
            super::super::AppOpsModeAuthority::new(
                initial_modes,
                mode_files,
                catalog.clone(),
            ),
            queue.handle(),
            mode_watchers.clone(),
        );
        let restrictions = Arc::new(AppOpsRestrictionAuthority::new(catalog.clone()));
        let tracker = AppOpsUidStateTracker::attach(
            queue.handle(),
            environment.clone(),
            AppOpsUidStateSettleTimes {
                top_millis: 0,
                foreground_service_millis: 0,
                background_millis: 0,
            },
        )
        .unwrap();
        let watchers =
            AppOpsOperationWatchers::attach(queue.handle(), catalog, environment).unwrap();
        let runtime_messages = Arc::new(RuntimeMessages::default());
        let async_noted = Arc::new(AppOpsAsyncNotedOps::new(runtime_messages.clone()));
        let clock = Arc::new(TestClock::new());
        let operations = if let Some(files) = recent_access_files {
            AppOpsOperationOwner::attach_with_recent_accesses(
                queue.handle(),
                modes.clone(),
                restrictions.clone(),
                tracker.clone(),
                watchers.clone(),
                async_noted.clone(),
                clock.clone(),
                files,
            )
            .unwrap()
        } else {
            AppOpsOperationOwner::attach(
                queue.handle(),
                modes.clone(),
                restrictions.clone(),
                tracker.clone(),
                watchers.clone(),
                async_noted.clone(),
                clock.clone(),
            )
            .unwrap()
        };
        Runtime {
            queue,
            modes,
            mode_watchers,
            restrictions,
            tracker,
            watchers,
            async_noted,
            runtime_messages,
            operations,
            clock,
        }
    }

    fn temporary_directory(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "native-appops-operation-{name}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn note(package_name: &str) -> AppOpsVerifiedNote<'_> {
        AppOpsVerifiedNote {
            uid: 10_001,
            package_name,
            attribution_tag: None,
            code: 26,
            app_bypass: None,
            proxy: None,
            flags: OP_FLAG_SELF,
            should_collect_async_noted_op: false,
            message: Some(""),
            should_collect_message: false,
            noting_uid: 10_001,
        }
    }

    fn start(package_name: &str, client_id: u64) -> AppOpsStartRequest<'_> {
        AppOpsStartRequest {
            uid: 10_001,
            package_name,
            attribution_tag: None,
            code: 26,
            client_id,
            app_bypass: None,
            proxy: None,
            flags: OP_FLAG_SELF,
            start_if_mode_default: false,
            dry_run: false,
            attribution_flags: ATTRIBUTION_FLAGS_NONE,
            attribution_chain_id: ATTRIBUTION_CHAIN_ID_NONE,
            should_collect_async_noted_op: false,
            message: Some(""),
            should_collect_message: false,
            noting_uid: 10_001,
        }
    }

    #[test]
    fn note_records_allowed_and_restricted_results_and_main_callbacks() {
        let runtime = runtime();
        let observed = Arc::new(Mutex::new(Vec::new()));
        let sink = observed.clone();
        runtime
            .watchers
            .start_watching_noted(AppOpsNotedWatcherRegistration {
                watcher_id: 1,
                operations: vec![26],
                watched_uid: None,
                calling_uid: 1_000,
                calling_pid: 10,
                callback: Arc::new(move |event: AppOpsNoted| {
                    lock_unpoisoned(&sink).push(event.result);
                    Ok(())
                }),
            })
            .unwrap();

        assert_eq!(
            runtime.operations.note_verified(note("pkg")).unwrap().mode,
            MODE_ALLOWED
        );
        assert_eq!(runtime.queue.dispatch_ready().unwrap(), 1);
        runtime
            .restrictions
            .set_user_restriction(9, &[0], 26, true, None)
            .unwrap();
        assert_eq!(runtime.queue.dispatch_ready().unwrap(), 1);
        runtime.clock.advance(5);
        assert_eq!(
            runtime.operations.note_verified(note("pkg")).unwrap().mode,
            MODE_IGNORED
        );
        assert_eq!(runtime.queue.dispatch_ready().unwrap(), 1);

        let snapshot = runtime
            .operations
            .snapshot(10_001, "pkg", 26, None)
            .unwrap();
        assert_eq!(snapshot.access_events.len(), 1);
        assert_eq!(snapshot.reject_events.len(), 1);
        assert_eq!(
            *lock_unpoisoned(&observed),
            vec![MODE_ALLOWED, MODE_IGNORED]
        );
    }

    #[test]
    fn nested_start_and_finish_emit_only_parent_active_edges() {
        let runtime = runtime();
        let active = Arc::new(Mutex::new(Vec::new()));
        let started = Arc::new(Mutex::new(Vec::new()));
        let active_sink = active.clone();
        runtime
            .watchers
            .start_watching_active(AppOpsActiveWatcherRegistration {
                watcher_id: 2,
                operations: vec![26],
                watched_uid: None,
                calling_uid: 1_000,
                calling_pid: 10,
                callback: Arc::new(move |event: AppOpsActiveChanged| {
                    lock_unpoisoned(&active_sink).push(event.active);
                    Ok(())
                }),
            })
            .unwrap();
        let started_sink = started.clone();
        runtime
            .watchers
            .start_watching_started(AppOpsStartedWatcherRegistration {
                watcher_id: 3,
                operations: vec![26],
                watched_uid: None,
                calling_uid: 1_000,
                calling_pid: 10,
                callback: Arc::new(move |event: AppOpsStarted| {
                    lock_unpoisoned(&started_sink).push(event.started_type);
                    Ok(())
                }),
            })
            .unwrap();

        runtime.operations.start_verified(start("pkg", 44)).unwrap();
        runtime.operations.start_verified(start("pkg", 44)).unwrap();
        assert_eq!(runtime.queue.dispatch_ready().unwrap(), 3);
        assert!(runtime.operations.is_operation_active(10_001, "pkg", 26));
        runtime.clock.advance(25);
        assert!(runtime
            .operations
            .finish_verified(AppOpsFinishRequest {
                uid: 10_001,
                package_name: "pkg",
                attribution_tag: None,
                code: 26,
                client_id: 44,
            })
            .unwrap());
        assert_eq!(runtime.queue.dispatch_ready().unwrap(), 0);
        assert!(runtime.operations.is_operation_active(10_001, "pkg", 26));
        assert!(runtime
            .operations
            .finish_verified(AppOpsFinishRequest {
                uid: 10_001,
                package_name: "pkg",
                attribution_tag: None,
                code: 26,
                client_id: 44,
            })
            .unwrap());
        assert_eq!(runtime.queue.dispatch_ready().unwrap(), 1);
        assert!(!runtime.operations.is_operation_active(10_001, "pkg", 26));
        assert_eq!(*lock_unpoisoned(&active), vec![true, false]);
        assert_eq!(
            *lock_unpoisoned(&started),
            vec![START_TYPE_STARTED, START_TYPE_STARTED]
        );
        let snapshot = runtime
            .operations
            .snapshot(10_001, "pkg", 26, None)
            .unwrap();
        assert_eq!(snapshot.access_events[0].1.duration_millis, 25);
    }

    #[test]
    fn restriction_pauses_and_resumes_on_the_real_activity_manager_queue() {
        let runtime = runtime();
        let active = Arc::new(Mutex::new(Vec::new()));
        let started = Arc::new(Mutex::new(Vec::new()));
        let active_sink = active.clone();
        runtime
            .watchers
            .start_watching_active(AppOpsActiveWatcherRegistration {
                watcher_id: 4,
                operations: vec![26],
                watched_uid: None,
                calling_uid: 1_000,
                calling_pid: 10,
                callback: Arc::new(move |event: AppOpsActiveChanged| {
                    lock_unpoisoned(&active_sink).push(event.active);
                    Ok(())
                }),
            })
            .unwrap();
        let started_sink = started.clone();
        runtime
            .watchers
            .start_watching_started(AppOpsStartedWatcherRegistration {
                watcher_id: 5,
                operations: vec![26],
                watched_uid: None,
                calling_uid: 1_000,
                calling_pid: 10,
                callback: Arc::new(move |event: AppOpsStarted| {
                    lock_unpoisoned(&started_sink).push((event.result, event.started_type));
                    Ok(())
                }),
            })
            .unwrap();

        runtime.operations.start_verified(start("pkg", 55)).unwrap();
        assert_eq!(runtime.queue.dispatch_ready().unwrap(), 2);
        runtime.clock.advance(10);
        runtime
            .restrictions
            .set_user_restriction(7, &[0], 26, true, None)
            .unwrap();
        assert_eq!(runtime.queue.dispatch_ready().unwrap(), 2);
        let paused = runtime
            .operations
            .snapshot(10_001, "pkg", 26, None)
            .unwrap();
        assert_eq!((paused.running_clients, paused.paused_clients), (0, 1));

        runtime.clock.advance(20);
        runtime
            .restrictions
            .set_user_restriction(7, &[0], 26, false, None)
            .unwrap();
        assert_eq!(runtime.queue.dispatch_ready().unwrap(), 3);
        let resumed = runtime
            .operations
            .snapshot(10_001, "pkg", 26, None)
            .unwrap();
        assert_eq!((resumed.running_clients, resumed.paused_clients), (1, 0));
        assert_eq!(*lock_unpoisoned(&active), vec![true, false, true]);
        assert_eq!(
            *lock_unpoisoned(&started),
            vec![
                (MODE_ALLOWED, START_TYPE_STARTED),
                (MODE_ALLOWED, START_TYPE_RESUMED)
            ]
        );
    }

    #[test]
    fn mode_change_updates_started_state_before_the_setter_returns() {
        let runtime = runtime();
        runtime.operations.start_verified(start("pkg", 56)).unwrap();
        assert!(runtime.operations.is_operation_active(10_001, "pkg", 26));

        assert!(runtime
            .modes
            .set_uid_mode(10_001, 26, MODE_IGNORED)
            .unwrap());
        let paused = runtime
            .operations
            .snapshot(10_001, "pkg", 26, None)
            .unwrap();
        assert_eq!((paused.running_clients, paused.paused_clients), (0, 1));

        assert!(runtime
            .modes
            .set_uid_mode(10_001, 26, MODE_ALLOWED)
            .unwrap());
        let resumed = runtime
            .operations
            .snapshot(10_001, "pkg", 26, None)
            .unwrap();
        assert_eq!((resumed.running_clients, resumed.paused_clients), (1, 0));
    }

    #[test]
    fn package_and_uid_queries_preserve_visibility_request_and_insertion_order() {
        let mut restored = AppOpsState::default();
        restored.set_uid_mode(10_003, 26, MODE_IGNORED,
            &AppOpCatalog::api34(MODE_DEFAULT).unwrap()).unwrap();
        let runtime = runtime_with_initial_modes(None, restored);
        assert!(runtime.operations.get_uid_ops_after_caller_verification(10_003, None).is_none());
        assert!(!runtime.operations.uid_removed(10_003).unwrap());
        assert_eq!(runtime.modes.snapshot().uid_modes()[&10_003][&26], MODE_IGNORED);
        let mut first = note("z.pkg");
        first.attribution_tag = Some("second-tag");
        runtime.operations.note_verified(first).unwrap();
        let mut second = note("z.pkg");
        second.code = 27;
        second.attribution_tag = Some("first-tag");
        runtime.operations.note_verified(second).unwrap();
        runtime.operations.note_verified(note("a.pkg")).unwrap();
        runtime
            .modes
            .set_package_mode_for_uid(10_002, "mode-only.pkg", 27, MODE_IGNORED)
            .unwrap();

        let own = runtime
            .operations
            .get_packages_for_ops_after_caller_verification(10_001, false, None)
            .unwrap()
            .unwrap();
        assert_eq!(
            own.iter()
                .map(|package| package.package_name.as_deref().unwrap())
                .collect::<Vec<_>>(),
            vec!["z.pkg", "a.pkg"]
        );
        assert_eq!(
            own[0]
                .operations
                .iter()
                .map(|operation| operation.code)
                .collect::<Vec<_>>(),
            vec![26, 27]
        );

        let requested = runtime
            .operations
            .get_ops_for_resolved_package_after_caller_verification(
                10_001,
                "z.pkg",
                Some(&[27, 26, 27, 135]),
            )
            .unwrap()
            .unwrap();
        assert_eq!(
            requested[0]
                .operations
                .iter()
                .map(|operation| operation.code)
                .collect::<Vec<_>>(),
            vec![27, 26, 27]
        );

        let all = runtime
            .operations
            .get_packages_for_ops_after_caller_verification(20_000, true, None)
            .unwrap()
            .unwrap();
        assert_eq!(all.len(), 3);
        let mode_only = all
            .iter()
            .find(|package| package.package_name.as_deref() == Some("mode-only.pkg"))
            .unwrap();
        assert_eq!(mode_only.operations[0].mode, MODE_IGNORED);
        assert!(mode_only.operations[0].attributed_operations.is_empty());

        runtime
            .modes
            .set_uid_mode(10_001, 27, MODE_IGNORED)
            .unwrap();
        let uid_ops = runtime
            .operations
            .get_uid_ops_after_caller_verification(10_001, Some(&[27, 26, 27]))
            .unwrap();
        assert_eq!(
            uid_ops[0]
                .operations
                .iter()
                .map(|operation| operation.code)
                .collect::<Vec<_>>(),
            vec![27, 27]
        );

        runtime
            .modes
            .set_package_mode_for_uid(10_002, "mode-only.pkg", 27, MODE_ALLOWED)
            .unwrap();
        assert!(runtime
            .operations
            .get_ops_for_resolved_package_after_caller_verification(10_002, "mode-only.pkg", None,)
            .unwrap()
            .is_none());
        let failed = runtime.operations.initialize_package_uid_states(|_| Err("inventory failed".to_owned()));
        assert_eq!(failed, Err("inventory failed".to_owned()));
        assert!(runtime.operations.get_uid_ops_after_caller_verification(10_003, None)
            .unwrap().is_empty());
        let initialized = runtime.operations.initialize_package_uid_states(|initialize| {
            // Reentry uses the same AppOps gate while owner queries execute under the outer lock.
            runtime.modes.set_uid_mode(10_003, 27, MODE_IGNORED).unwrap();
            initialize(10_003, "restored.pkg");
            Ok(())
        }).unwrap();
        assert_eq!(initialized, 1);
        let restored = runtime.operations.get_uid_ops_after_caller_verification(10_003, None)
            .unwrap();
        assert_eq!(restored[0].operations[0].mode, MODE_IGNORED);
    }

    #[test]
    fn reset_all_modes_preserves_role_dpm_and_nonresettable_package_state() {
        let runtime = runtime();
        let environment = ResetEnvironment::default();
        lock_unpoisoned(&environment.packages).insert(10_001, vec!["pkg".to_owned()]);
        lock_unpoisoned(&environment.uid_role_grants).insert((10_001, 23));
        lock_unpoisoned(&environment.package_role_grants).insert(("pkg".to_owned(), 10_001, 23));
        lock_unpoisoned(&environment.deferred_ops).insert(26);

        runtime
            .modes
            .set_uid_mode(10_001, 23, MODE_IGNORED)
            .unwrap();
        for code in [23, 26, 27, 119] {
            runtime
                .modes
                .set_package_mode_for_uid(10_001, "pkg", code, MODE_IGNORED)
                .unwrap();
        }
        *lock_unpoisoned(&environment.publication_owner) = Some(runtime.modes.clone());

        let result = runtime
            .operations
            .reset_all_modes_after_caller_verification(
                AppOpsResetRequest {
                    requested_user_id: -1,
                    requested_package_name: None,
                    requested_uid: None,
                },
                &environment,
            )
            .unwrap();
        assert_eq!(
            result,
            AppOpsResetResult {
                changed: true,
                change_count: 2,
                deferred_count: 1,
            }
        );

        let state = runtime.modes.snapshot();
        assert_eq!(state.uid_modes()[&10_001][&23], MODE_ALLOWED);
        let package_modes = &state.user_package_modes()[&0]["pkg"];
        assert_eq!(package_modes[&23], MODE_ALLOWED);
        assert_eq!(package_modes[&26], MODE_IGNORED);
        assert_eq!(package_modes[&119], MODE_IGNORED);
        assert!(!package_modes.contains_key(&27));
        assert_eq!(
            *lock_unpoisoned(&environment.deferred_calls),
            vec![(26, None, -1)]
        );
        assert_eq!(
            lock_unpoisoned(&environment.changes)
                .iter()
                .map(|change| (change.code, change.reported_mode))
                .collect::<Vec<_>>(),
            vec![(23, MODE_DEFAULT), (27, MODE_ALLOWED)]
        );
        assert_eq!(
            *lock_unpoisoned(&environment.published_states),
            vec![(Some(MODE_ALLOWED), Some(MODE_ALLOWED)), (None, None)]
        );

        let queried = runtime
            .operations
            .get_ops_for_resolved_package_after_caller_verification(10_001, "pkg", None)
            .unwrap()
            .unwrap();
        assert_eq!(
            queried[0]
                .operations
                .iter()
                .map(|operation| operation.code)
                .collect::<Vec<_>>(),
            vec![23, 26, 119]
        );
    }

    #[test]
    fn reset_callbacks_are_deduplicated_and_run_after_state_publication() {
        let runtime = runtime();
        let environment = ResetEnvironment::default();
        lock_unpoisoned(&environment.packages).insert(10_001, vec!["pkg".to_owned()]);
        lock_unpoisoned(&environment.uid_role_grants).insert((10_001, 23));
        lock_unpoisoned(&environment.package_role_grants).insert(("pkg".to_owned(), 10_001, 23));
        runtime
            .modes
            .set_uid_mode(10_001, 23, MODE_IGNORED)
            .unwrap();
        runtime
            .modes
            .set_package_mode_for_uid(10_001, "pkg", 23, MODE_IGNORED)
            .unwrap();
        *lock_unpoisoned(&environment.publication_owner) = Some(runtime.modes.clone());

        let callbacks = Arc::new(Mutex::new(Vec::new()));
        let callback_sink = callbacks.clone();
        runtime
            .mode_watchers
            .start_watching(AppOpsModeWatcherRegistration {
                watcher_id: 90,
                requested_op: 23,
                package_name: Some("pkg".to_owned()),
                may_watch_package: true,
                flags: 0,
                watched_uid: None,
                calling_uid: 1_000,
                calling_pid: 20,
                callback: Arc::new(move |code, uid, package_name: Option<&str>| {
                    lock_unpoisoned(&callback_sink).push((
                        code,
                        uid,
                        package_name.map(str::to_owned),
                    ));
                    Ok(())
                }),
            })
            .unwrap();

        runtime
            .operations
            .reset_all_modes_after_caller_verification(
                AppOpsResetRequest {
                    requested_user_id: -1,
                    requested_package_name: None,
                    requested_uid: None,
                },
                &environment,
            )
            .unwrap();
        assert!(lock_unpoisoned(&callbacks).is_empty());
        assert_eq!(
            *lock_unpoisoned(&environment.published_states),
            vec![(Some(MODE_ALLOWED), Some(MODE_ALLOWED))]
        );
        assert_eq!(runtime.queue.dispatch_ready().unwrap(), 1);
        assert_eq!(
            *lock_unpoisoned(&callbacks),
            vec![(23, 10_001, Some("pkg".to_owned()))]
        );
    }

    #[test]
    fn device_policy_reset_reenters_set_uid_mode_without_losing_recursive_mutation() {
        let runtime = runtime();
        let environment = ResetEnvironment::default();
        lock_unpoisoned(&environment.packages).insert(10_001, vec!["pkg".to_owned()]);
        lock_unpoisoned(&environment.deferred_ops).insert(26);
        *lock_unpoisoned(&environment.deferred_uid_mutation) =
            Some((runtime.modes.clone(), 10_001, 119, MODE_IGNORED));
        runtime
            .modes
            .set_package_mode_for_uid(10_001, "pkg", 27, MODE_IGNORED)
            .unwrap();
        runtime
            .modes
            .set_package_mode_for_uid(10_001, "pkg", 26, MODE_IGNORED)
            .unwrap();

        let result = runtime
            .operations
            .reset_all_modes_after_caller_verification(
                AppOpsResetRequest {
                    requested_user_id: -1,
                    requested_package_name: None,
                    requested_uid: None,
                },
                &environment,
            )
            .unwrap();

        assert_eq!(result.deferred_count, 1);
        let state = runtime.modes.snapshot();
        assert_eq!(state.uid_modes()[&10_001][&119], MODE_IGNORED);
        assert_eq!(state.user_package_modes()[&0]["pkg"][&26], MODE_IGNORED);
        assert!(!state.user_package_modes()[&0]["pkg"].contains_key(&27));
    }

    #[test]
    fn missing_requested_package_keeps_package_modes_but_resets_every_uid_override() {
        let runtime = runtime();
        let environment = ResetEnvironment::default();
        lock_unpoisoned(&environment.packages).insert(10_001, vec!["installed.pkg".to_owned()]);
        lock_unpoisoned(&environment.packages).insert(10_002, vec!["other.pkg".to_owned()]);
        runtime
            .modes
            .set_uid_mode(10_001, 26, MODE_IGNORED)
            .unwrap();
        runtime
            .modes
            .set_uid_mode(10_002, 27, MODE_IGNORED)
            .unwrap();
        runtime
            .modes
            .set_package_mode_for_uid(10_001, "installed.pkg", 26, MODE_IGNORED)
            .unwrap();

        runtime
            .operations
            .reset_all_modes_after_caller_verification(
                AppOpsResetRequest {
                    requested_user_id: 0,
                    requested_package_name: Some("missing.pkg"),
                    requested_uid: None,
                },
                &environment,
            )
            .unwrap();
        let state = runtime.modes.snapshot();
        assert!(state.uid_modes().is_empty());
        assert_eq!(
            state.user_package_modes()[&0]["installed.pkg"][&26],
            MODE_IGNORED
        );
    }

    #[test]
    fn reset_queue_rejection_keeps_state_and_skips_device_policy_effects() {
        let runtime = runtime();
        let environment = ResetEnvironment::default();
        lock_unpoisoned(&environment.packages).insert(10_001, vec!["pkg".to_owned()]);
        lock_unpoisoned(&environment.deferred_ops).insert(26);
        runtime
            .modes
            .set_package_mode_for_uid(10_001, "pkg", 27, MODE_IGNORED)
            .unwrap();
        runtime
            .modes
            .set_package_mode_for_uid(10_001, "pkg", 26, MODE_IGNORED)
            .unwrap();
        let before = runtime.modes.snapshot();
        runtime.queue.quit(false);

        assert!(matches!(
            runtime
                .operations
                .reset_all_modes_after_caller_verification(
                    AppOpsResetRequest {
                        requested_user_id: -1,
                        requested_package_name: None,
                        requested_uid: None,
                    },
                    &environment,
                ),
            Err(AppOpsOperationError::Mode(AppOpsOwnerError::Queue(_)))
        ));
        assert_eq!(runtime.modes.snapshot(), before);
        assert!(lock_unpoisoned(&environment.deferred_calls).is_empty());
        assert!(lock_unpoisoned(&environment.changes).is_empty());
    }

    #[test]
    fn recent_queue_rejection_prevents_note_state_publication() {
        let runtime = runtime();
        runtime.queue.quit(false);
        assert!(matches!(
            runtime.operations.note_verified(note("pkg")),
            Err(AppOpsOperationError::Queue(
                AppOpsActivityManagerQueueError::QueueClosed
            ))
        ));
        assert!(runtime
            .operations
            .snapshot(10_001, "pkg", 26, None)
            .is_none());
    }

    #[test]
    fn package_removal_finishes_clients_then_clears_history_on_ams_owner() {
        let runtime = runtime();
        let events = Arc::new(Mutex::new(Vec::new()));
        let history = Arc::new(HistoricalRegistry::new(events.clone()));
        runtime
            .operations
            .bind_historical_registry(history)
            .unwrap();
        let active_events = events.clone();
        runtime
            .watchers
            .start_watching_active(AppOpsActiveWatcherRegistration {
                watcher_id: 98,
                operations: vec![26],
                watched_uid: None,
                calling_uid: 1_000,
                calling_pid: 20,
                callback: Arc::new(move |event: AppOpsActiveChanged| {
                    lock_unpoisoned(&active_events).push(format!("active:{}", event.active));
                    Ok(())
                }),
            })
            .unwrap();
        runtime.operations.start_verified(start("pkg", 70)).unwrap();
        runtime.operations.start_verified(start("pkg", 70)).unwrap();
        assert_eq!(runtime.queue.dispatch_ready().unwrap(), 1);
        runtime
            .modes
            .set_package_mode_for_uid(10_001, "pkg", 27, MODE_IGNORED)
            .unwrap();

        assert_eq!(
            runtime.operations.package_removed(10_001, "pkg").unwrap(),
            1
        );
        assert!(runtime
            .operations
            .snapshot(10_001, "pkg", 26, None)
            .is_none());
        assert!(runtime
            .operations
            .get_ops_for_resolved_package_after_caller_verification(10_001, "pkg", None)
            .unwrap()
            .is_none());
        assert!(!runtime
            .modes
            .snapshot()
            .user_package_modes()
            .get(&0)
            .map_or(false, |packages| packages.contains_key("pkg")));
        assert!(runtime.queue.handle().is_fast_write_scheduled());
        assert!(runtime
            .queue
            .handle()
            .is_fast_recent_access_write_scheduled());
        assert_eq!(*lock_unpoisoned(&events), vec!["active:true".to_owned()]);
        assert_eq!(runtime.queue.dispatch_ready().unwrap(), 2);
        assert_eq!(
            *lock_unpoisoned(&events),
            vec![
                "active:true".to_owned(),
                "active:false".to_owned(),
                "history:10001:pkg".to_owned(),
            ]
        );

        // UidState survives package removal, so a duplicate package lifecycle callback still
        // posts HistoricalRegistry cleanup even though there is no Ops container left.
        assert_eq!(
            runtime.operations.package_removed(10_001, "pkg").unwrap(),
            0
        );
        assert_eq!(runtime.queue.dispatch_ready().unwrap(), 1);
        assert_eq!(
            lock_unpoisoned(&events).last().map(String::as_str),
            Some("history:10001:pkg")
        );
    }

    #[test]
    fn uid_removal_releases_uid_and_package_modes_without_history_callback() {
        let runtime = runtime();
        // AppOpsUidStateTracker's process state is not AppOpsService.mUidStates.
        // Before its queued callback creates a service UidState, removal must do nothing.
        runtime.tracker.update_uid_proc_state(
            10_001, PROCESS_STATE_TOP, PROCESS_CAPABILITY_NONE).unwrap();
        assert!(!runtime.operations.uid_removed(10_001).unwrap());
        assert_eq!(runtime.operations.package_removed(10_001, "first.pkg").unwrap(), 0);
        assert!(!runtime.operations.user_removed(0).unwrap());
        assert_eq!(runtime.tracker.get_uid_state(10_001), UID_STATE_TOP);
        assert_eq!(runtime.queue.dispatch_ready().unwrap(), 1);
        runtime.operations.note_verified(note("first.pkg")).unwrap();
        runtime
            .operations
            .note_verified(note("second.pkg"))
            .unwrap();
        runtime
            .modes
            .set_uid_mode(10_001, 27, MODE_IGNORED)
            .unwrap();
        runtime
            .modes
            .set_package_mode_for_uid(10_001, "first.pkg", 27, MODE_IGNORED)
            .unwrap();

        assert!(runtime.operations.uid_removed(10_001).unwrap());
        assert_eq!(runtime.tracker.get_uid_state(10_001), UID_STATE_TOP);
        assert!(runtime
            .operations
            .get_packages_for_ops_after_caller_verification(1_000, true, None)
            .unwrap()
            .is_none());
        let modes = runtime.modes.snapshot();
        assert!(!modes.uid_modes().contains_key(&10_001));
        assert!(!modes
            .user_package_modes()
            .get(&0)
            .map_or(false, |packages| packages.contains_key("first.pkg")));
        assert!(runtime.queue.handle().is_fast_write_scheduled());
        assert!(runtime
            .queue
            .handle()
            .is_fast_recent_access_write_scheduled());
        assert!(!runtime.operations.uid_removed(10_001).unwrap());
    }

    #[test]
    fn shutdown_flushes_both_pending_files_then_stops_history() {
        let root = temporary_directory("shutdown");
        let files = AppOpsRecentAccessFiles::for_data_root(&root);
        let runtime = runtime_with_recent_accesses(Some(files.clone()));
        let history = Arc::new(HistoricalRegistry::new(Arc::new(Mutex::new(Vec::new()))));
        runtime
            .operations
            .bind_historical_registry(history.clone())
            .unwrap();
        runtime.operations.note_verified(note("pkg")).unwrap();
        runtime
            .modes
            .set_uid_mode(10_001, 27, MODE_IGNORED)
            .unwrap();

        let pending = runtime.queue.take_pending_writes_for_shutdown().unwrap();
        assert_eq!(
            pending,
            AppOpsPendingWrites {
                modes: true,
                recent_accesses: true,
            }
        );
        runtime
            .operations
            .flush_pending_writes_for_shutdown(pending)
            .unwrap();
        assert!(files.recent_path().exists());
        assert!(files.legacy_modes_path().exists());
        assert_eq!(history.discrete_writes.load(Ordering::SeqCst), 1);
        assert_eq!(history.shutdowns.load(Ordering::SeqCst), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn proxy_note_and_start_preserve_two_leg_trust_and_dry_run_order() {
        let runtime = runtime();
        let proxy = AppOpsVerifiedProxyParty {
            uid: 10_001,
            package_name: "proxy.pkg",
            attribution_tag: Some("proxy-tag"),
            app_bypass: None,
        };
        let proxied = AppOpsVerifiedProxyParty {
            uid: 10_002,
            package_name: "proxied.pkg",
            attribution_tag: Some("proxied-tag"),
            app_bypass: None,
        };
        let result = runtime
            .operations
            .note_proxy_verified(AppOpsProxyNoteRequest {
                code: 26,
                proxy,
                proxied,
                requested_skip_proxy: false,
                caller_and_attribution_trusted: false,
                proxy_has_update_app_ops_stats: true,
                calling_uid: 10_001,
                should_collect_async_noted_op: false,
                message: Some("note"),
                should_collect_message: false,
            })
            .unwrap();
        assert_eq!(result.mode, MODE_ALLOWED);
        let proxy_note = runtime
            .operations
            .snapshot(10_001, "proxy.pkg", 26, Some("proxy-tag"))
            .unwrap();
        assert_eq!(proxy_note.access_events[0].0.flags, OP_FLAG_TRUSTED_PROXY);
        let proxied_note = runtime
            .operations
            .snapshot(10_002, "proxied.pkg", 26, Some("proxied-tag"))
            .unwrap();
        assert_eq!(
            proxied_note.access_events[0].0.flags,
            OP_FLAG_TRUSTED_PROXIED
        );
        assert_eq!(
            proxied_note.access_events[0].1.proxy,
            Some(AppOpsProxyInfo {
                uid: 10_001,
                package_name: Some("proxy.pkg".to_owned()),
                attribution_tag: Some("proxy-tag".to_owned()),
            })
        );

        runtime
            .modes
            .set_package_mode_for_uid(10_002, "proxied.pkg", 26, MODE_IGNORED)
            .unwrap();
        let denied = runtime
            .operations
            .start_proxy_verified(AppOpsProxyStartRequest {
                code: 26,
                client_id: 77,
                proxy,
                proxied_proxy_attribution_tag: proxy.attribution_tag,
                proxied,
                requested_skip_proxy: false,
                caller_and_attribution_trusted: true,
                proxy_has_update_app_ops_stats: false,
                calling_uid: 10_001,
                start_if_mode_default: false,
                proxy_attribution_flags: ATTRIBUTION_FLAG_TRUSTED,
                proxied_attribution_flags: 0,
                attribution_chain_id: 5,
                should_collect_async_noted_op: false,
                message: Some("start"),
                should_collect_message: false,
            })
            .unwrap();
        assert_eq!(denied.mode, MODE_IGNORED);
        assert!(!runtime
            .operations
            .is_operation_active(10_001, "proxy.pkg", 26));

        runtime
            .modes
            .set_package_mode_for_uid(10_002, "proxied.pkg", 26, MODE_ALLOWED)
            .unwrap();
        let allowed = runtime
            .operations
            .start_proxy_verified(AppOpsProxyStartRequest {
                code: 26,
                client_id: 77,
                proxy,
                proxied_proxy_attribution_tag: proxy.attribution_tag,
                proxied,
                requested_skip_proxy: false,
                caller_and_attribution_trusted: true,
                proxy_has_update_app_ops_stats: false,
                calling_uid: 10_001,
                start_if_mode_default: false,
                proxy_attribution_flags: ATTRIBUTION_FLAG_TRUSTED,
                proxied_attribution_flags: 0,
                attribution_chain_id: 5,
                should_collect_async_noted_op: false,
                message: Some("start"),
                should_collect_message: false,
            })
            .unwrap();
        assert_eq!(allowed.mode, MODE_ALLOWED);
        assert!(runtime
            .operations
            .is_operation_active(10_001, "proxy.pkg", 26));
        assert!(runtime
            .operations
            .is_operation_active(10_002, "proxied.pkg", 26));
        assert_eq!(
            runtime
                .operations
                .finish_proxy_verified(AppOpsProxyFinishRequest {
                    code: 26,
                    client_id: 77,
                    proxy,
                    proxied,
                    requested_skip_proxy: false,
                    caller_and_attribution_trusted: true,
                })
                .unwrap(),
            2
        );
    }

    #[test]
    fn async_noted_collection_uses_allowed_callsite_and_exact_proxy_rules() {
        let runtime = runtime();
        let observed = Arc::new(Mutex::new(Vec::<(String, AppOpsAsyncNotedOp)>::new()));
        for (uid, package_name) in [(10_001, "proxy.pkg"), (10_002, "proxied.pkg")] {
            let sink = observed.clone();
            let package = package_name.to_owned();
            runtime
                .async_noted
                .start_watching_after_package_verification(
                    uid,
                    package_name,
                    u64::from(uid),
                    Arc::new(move |operation: &AppOpsAsyncNotedOp| {
                        lock_unpoisoned(&sink).push((package.clone(), operation.clone()));
                        Ok(())
                    }),
                );
        }

        let proxy = AppOpsVerifiedProxyParty {
            uid: 10_001,
            package_name: "proxy.pkg",
            attribution_tag: Some("proxy-tag"),
            app_bypass: None,
        };
        let proxied = AppOpsVerifiedProxyParty {
            uid: 10_002,
            package_name: "proxied.pkg",
            attribution_tag: Some("proxied-tag"),
            app_bypass: None,
        };

        runtime
            .operations
            .note_proxy_verified(AppOpsProxyNoteRequest {
                code: 26,
                proxy,
                proxied,
                requested_skip_proxy: false,
                caller_and_attribution_trusted: false,
                proxy_has_update_app_ops_stats: true,
                calling_uid: 20_000,
                should_collect_async_noted_op: true,
                message: Some("trusted-note"),
                should_collect_message: true,
            })
            .unwrap();
        assert_eq!(
            lock_unpoisoned(&observed)
                .iter()
                .map(|(package, operation)| (
                    package.as_str(),
                    operation.message.as_str(),
                    operation.noting_uid,
                ))
                .collect::<Vec<_>>(),
            vec![("proxied.pkg", "trusted-note", 20_000)]
        );
        assert_eq!(
            *lock_unpoisoned(&runtime.runtime_messages.0),
            vec!["trusted-note".to_owned()]
        );

        lock_unpoisoned(&observed).clear();
        runtime
            .operations
            .note_proxy_verified(AppOpsProxyNoteRequest {
                code: 26,
                proxy,
                proxied,
                requested_skip_proxy: false,
                caller_and_attribution_trusted: false,
                proxy_has_update_app_ops_stats: false,
                calling_uid: 20_000,
                should_collect_async_noted_op: true,
                message: Some("untrusted-note"),
                should_collect_message: true,
            })
            .unwrap();
        assert_eq!(
            lock_unpoisoned(&observed)
                .iter()
                .map(|(package, operation)| (package.as_str(), operation.message.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("proxy.pkg", "proxy untrusted-note"),
                ("proxied.pkg", "untrusted-note"),
            ]
        );
        // Neither untrusted proxy flag passes the runtime-message sampling gate.
        assert_eq!(lock_unpoisoned(&runtime.runtime_messages.0).len(), 1);

        lock_unpoisoned(&observed).clear();
        runtime
            .operations
            .start_proxy_verified(AppOpsProxyStartRequest {
                code: 26,
                client_id: 88,
                proxy,
                proxied_proxy_attribution_tag: proxy.attribution_tag,
                proxied,
                requested_skip_proxy: false,
                caller_and_attribution_trusted: true,
                proxy_has_update_app_ops_stats: false,
                calling_uid: 20_000,
                start_if_mode_default: false,
                proxy_attribution_flags: ATTRIBUTION_FLAG_TRUSTED,
                proxied_attribution_flags: 0,
                attribution_chain_id: 9,
                should_collect_async_noted_op: true,
                message: Some("trusted-start"),
                should_collect_message: true,
            })
            .unwrap();
        assert_eq!(
            lock_unpoisoned(&observed)
                .iter()
                .map(|(package, operation)| (package.as_str(), operation.message.as_str()))
                .collect::<Vec<_>>(),
            vec![("proxied.pkg", "trusted-start")]
        );
        // startOperationUnchecked deliberately submits OP_FLAG_SELF to async collection.
        assert_eq!(
            *lock_unpoisoned(&runtime.runtime_messages.0),
            vec!["trusted-note".to_owned(), "trusted-start".to_owned()]
        );
    }

    #[test]
    fn client_death_finishes_all_nesting_and_uid_state_splits_duration() {
        let runtime = runtime();
        let history = Arc::new(HistoricalRegistry::new(Arc::new(Mutex::new(Vec::new()))));
        runtime
            .operations
            .bind_historical_registry(history.clone())
            .unwrap();
        runtime
            .tracker
            .update_uid_proc_state(10_001, PROCESS_STATE_TOP, PROCESS_CAPABILITY_NONE)
            .unwrap();
        assert_eq!(runtime.queue.dispatch_ready().unwrap(), 1);
        runtime.operations.start_verified(start("pkg", 66)).unwrap();
        runtime.operations.start_verified(start("pkg", 66)).unwrap();
        assert_eq!(runtime.queue.dispatch_ready().unwrap(), 0);
        runtime.clock.advance(15);
        // A committed callback re-enters the composite owner and splits the running segment.
        runtime
            .tracker
            .update_uid_proc_state(
                10_001,
                super::super::PROCESS_STATE_RECEIVER,
                PROCESS_CAPABILITY_NONE,
            )
            .unwrap();
        // AppOpsUidStateTrackerImpl posts delayed commits at settleTime + 1ms.
        std::thread::sleep(std::time::Duration::from_millis(2));
        assert!(runtime.queue.dispatch_ready().unwrap() >= 1);
        runtime.clock.advance(5);
        assert_eq!(runtime.operations.client_died(66), 1);
        assert!(!runtime.operations.is_operation_active(10_001, "pkg", 26));
        let snapshot = runtime
            .operations
            .snapshot(10_001, "pkg", 26, None)
            .unwrap();
        assert_eq!(snapshot.running_clients, 0);
        assert_eq!(snapshot.unfinished_starts, 0);
        assert!(snapshot.access_events.len() >= 2);
        let mutations = lock_unpoisoned(&history.mutations);
        assert_eq!(mutations.len(), 5);
        assert!(matches!(mutations[0], HistoricalMutation::Access { .. }));
        assert!(matches!(mutations[1], HistoricalMutation::Access { .. }));
        assert!(matches!(
            mutations[2],
            HistoricalMutation::Duration {
                duration_millis: 15,
                ..
            }
        ));
        assert!(matches!(mutations[3], HistoricalMutation::Access { .. }));
        assert!(matches!(
            mutations[4],
            HistoricalMutation::Duration {
                duration_millis: 5,
                ..
            }
        ));
    }
}
