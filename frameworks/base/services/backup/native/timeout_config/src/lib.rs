// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 BackupManagerService timeout and scheduling configuration.
//!
//! SettingsProvider remains the only Settings/DeviceConfig persistence authority.  This owner
//! consumes one deliberately narrow, typed source and publishes one generation-bound snapshot to
//! every Backup consumer.  It neither reads Settings files nor owns an executor: source callbacks,
//! user lifecycle, parsing and publication are serialized on the existing per-user Backup Handler.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// API-34 `Settings.Global.BACKUP_AGENT_TIMEOUT_PARAMETERS` setting name.
pub const BACKUP_AGENT_TIMEOUT_PARAMETERS: &str = "backup_agent_timeout_parameters";
/// API-34 per-user `Settings.Secure.BACKUP_MANAGER_CONSTANTS` setting name.
pub const BACKUP_MANAGER_CONSTANTS: &str = "backup_manager_constants";
/// DeviceConfig namespace containing API-34 Backup and Restore feature flags.
pub const BACKUP_AND_RESTORE_NAMESPACE: &str = "backup_and_restore";

/// Global key controlling the key/value BackupAgent operation deadline in milliseconds.
pub const KV_BACKUP_AGENT_TIMEOUT_MILLIS: &str = "kv_backup_agent_timeout_millis";
/// Global key controlling the ordinary full-data BackupAgent deadline in milliseconds.
pub const FULL_BACKUP_AGENT_TIMEOUT_MILLIS: &str = "full_backup_agent_timeout_millis";
/// Global key controlling the shared-storage BackupAgent deadline in milliseconds.
pub const SHARED_BACKUP_AGENT_TIMEOUT_MILLIS: &str = "shared_backup_agent_timeout_millis";
/// Global key controlling a non-core application restore-agent deadline in milliseconds.
pub const RESTORE_AGENT_TIMEOUT_MILLIS: &str = "restore_agent_timeout_millis";
/// Global key controlling a core/system restore-agent deadline in milliseconds.
pub const RESTORE_SYSTEM_AGENT_TIMEOUT_MILLIS: &str = "restore_system_agent_timeout_millis";
/// Global key controlling the `doRestoreFinished` agent deadline in milliseconds.
pub const RESTORE_AGENT_FINISHED_TIMEOUT_MILLIS: &str = "restore_agent_finished_timeout_millis";
/// Global key controlling restore-session inactivity in milliseconds.
pub const RESTORE_SESSION_TIMEOUT_MILLIS: &str = "restore_session_timeout_millis";
/// Global key controlling the BackupAgent quota-exceeded callback deadline in milliseconds.
pub const QUOTA_EXCEEDED_TIMEOUT_MILLIS: &str = "quota_exceeded_timeout_millis";

/// Secure key controlling the nominal key/value backup interval in milliseconds.
pub const KEY_VALUE_BACKUP_INTERVAL_MILLISECONDS: &str = "key_value_backup_interval_milliseconds";
/// Secure key controlling random fuzz added to the key/value backup interval.
pub const KEY_VALUE_BACKUP_FUZZ_MILLISECONDS: &str = "key_value_backup_fuzz_milliseconds";
/// Secure key controlling whether the key/value backup Job requires charging.
pub const KEY_VALUE_BACKUP_REQUIRE_CHARGING: &str = "key_value_backup_require_charging";
/// Secure key carrying the `JobInfo` network type required by key/value backup.
pub const KEY_VALUE_BACKUP_REQUIRED_NETWORK_TYPE: &str = "key_value_backup_required_network_type";
/// Secure key controlling the nominal full-data backup interval in milliseconds.
pub const FULL_BACKUP_INTERVAL_MILLISECONDS: &str = "full_backup_interval_milliseconds";
/// Secure key controlling whether the full-data backup Job requires charging.
pub const FULL_BACKUP_REQUIRE_CHARGING: &str = "full_backup_require_charging";
/// Secure key carrying the `JobInfo` network type required by full-data backup.
pub const FULL_BACKUP_REQUIRED_NETWORK_TYPE: &str = "full_backup_required_network_type";
/// Secure key containing colon-delimited packages notified when a backup pass finishes.
pub const BACKUP_FINISHED_NOTIFICATION_RECEIVERS: &str = "backup_finished_notification_receivers";

/// DeviceConfig key for typed-future Backup transport call deadlines in milliseconds.
pub const BACKUP_TRANSPORT_FUTURE_TIMEOUT_MILLIS: &str = "backup_transport_future_timeout_millis";
/// DeviceConfig key for status-callback Backup transport call deadlines in milliseconds.
pub const BACKUP_TRANSPORT_CALLBACK_TIMEOUT_MILLIS: &str =
    "backup_transport_callback_timeout_millis";
/// DeviceConfig key for chunks written by full backup to a transport, measured in bytes.
pub const FULL_BACKUP_WRITE_TO_TRANSPORT_BUFFER_SIZE_BYTES: &str =
    "full_backup_write_to_transport_buffer_size_bytes";
/// DeviceConfig key for chunks routed from a BackupAgent pipe to a full-backup task, in bytes.
pub const FULL_BACKUP_UTILS_ROUTE_BUFFER_SIZE_BYTES: &str =
    "full_backup_utils_route_buffer_size_bytes";
/// DeviceConfig key deciding whether unified restore advances after a KV transport failure.
pub const UNIFIED_RESTORE_CONTINUE_AFTER_TRANSPORT_FAILURE_IN_KV_RESTORE: &str =
    "unified_restore_continue_after_transport_failure_in_kv_restore";

/// API-34 fallback for key/value BackupAgent work: 30 seconds.
pub const DEFAULT_KV_BACKUP_AGENT_TIMEOUT_MILLIS: i64 = 30_000;
/// API-34 fallback for ordinary full-data BackupAgent work: 5 minutes.
pub const DEFAULT_FULL_BACKUP_AGENT_TIMEOUT_MILLIS: i64 = 5 * 60_000;
/// API-34 fallback for shared-storage BackupAgent work: 30 minutes.
pub const DEFAULT_SHARED_BACKUP_AGENT_TIMEOUT_MILLIS: i64 = 30 * 60_000;
/// API-34 fallback for non-core application restore-agent work: 1 minute.
pub const DEFAULT_RESTORE_AGENT_TIMEOUT_MILLIS: i64 = 60_000;
/// API-34 fallback for core/system restore-agent work: 3 minutes.
pub const DEFAULT_RESTORE_SYSTEM_AGENT_TIMEOUT_MILLIS: i64 = 180_000;
/// API-34 fallback for the restore-finished agent callback: 30 seconds.
pub const DEFAULT_RESTORE_AGENT_FINISHED_TIMEOUT_MILLIS: i64 = 30_000;
/// API-34 fallback for restore-session inactivity: 1 minute.
pub const DEFAULT_RESTORE_SESSION_TIMEOUT_MILLIS: i64 = 60_000;
/// API-34 fallback for the quota-exceeded agent callback: 3 seconds.
pub const DEFAULT_QUOTA_EXCEEDED_TIMEOUT_MILLIS: i64 = 3_000;

/// API-34 fallback key/value backup interval: 4 hours.
pub const DEFAULT_KEY_VALUE_BACKUP_INTERVAL_MILLISECONDS: i64 = 4 * 60 * 60_000;
/// API-34 fallback key/value scheduling fuzz: 10 minutes.
pub const DEFAULT_KEY_VALUE_BACKUP_FUZZ_MILLISECONDS: i64 = 10 * 60_000;
/// API-34 fallback requiring key/value backup while charging.
pub const DEFAULT_KEY_VALUE_BACKUP_REQUIRE_CHARGING: bool = true;
/// API-34 numeric value of `JobInfo.NETWORK_TYPE_ANY`.
pub const NETWORK_TYPE_ANY: i32 = 1;
/// API-34 fallback network constraint for key/value backup.
pub const DEFAULT_KEY_VALUE_BACKUP_REQUIRED_NETWORK_TYPE: i32 = NETWORK_TYPE_ANY;
/// API-34 fallback full-data backup interval: 24 hours.
pub const DEFAULT_FULL_BACKUP_INTERVAL_MILLISECONDS: i64 = 24 * 60 * 60_000;
/// API-34 fallback requiring full-data backup while charging.
pub const DEFAULT_FULL_BACKUP_REQUIRE_CHARGING: bool = true;
/// API-34 numeric value of `JobInfo.NETWORK_TYPE_UNMETERED`.
pub const NETWORK_TYPE_UNMETERED: i32 = 2;
/// API-34 fallback network constraint for full-data backup.
pub const DEFAULT_FULL_BACKUP_REQUIRED_NETWORK_TYPE: i32 = NETWORK_TYPE_UNMETERED;

/// API-34 fallback for typed-future transport operations: 10 minutes.
pub const DEFAULT_BACKUP_TRANSPORT_FUTURE_TIMEOUT_MILLIS: i64 = 600_000;
/// API-34 fallback for status-callback transport operations: 5 minutes.
pub const DEFAULT_BACKUP_TRANSPORT_CALLBACK_TIMEOUT_MILLIS: i64 = 300_000;
/// API-34 fallback chunk written to a full-backup transport: 8 KiB.
pub const DEFAULT_FULL_BACKUP_WRITE_TO_TRANSPORT_BUFFER_SIZE_BYTES: i32 = 8 * 1024;
/// API-34 fallback chunk routed through `FullBackupUtils`: 32 KiB.
pub const DEFAULT_FULL_BACKUP_UTILS_ROUTE_BUFFER_SIZE_BYTES: i32 = 32 * 1024;
/// API-34 fallback that lets unified restore continue after a KV transport failure.
pub const DEFAULT_UNIFIED_RESTORE_CONTINUE_AFTER_TRANSPORT_FAILURE_IN_KV_RESTORE: bool = true;

// These are API-34 scheduling policy constants consumed beside BackupManagerConstants.  They are
// included in the scheduling projection so the Native scheduler does not grow another constant
// source.  They are intentionally not exposed as dynamic keys.
/// Fixed API-34 maximum deferral for a key/value backup Job: 24 hours.
pub const KEY_VALUE_MAX_DEFERRAL_MILLIS: i64 = 24 * 60 * 60_000;
/// Fixed API-34 minimum delay before retrying a busy full-backup target: 1 hour.
pub const BUSY_BACKOFF_MIN_MILLIS: i64 = 60 * 60_000;
/// Fixed API-34 random range added to busy-target backoff: 2 hours.
pub const BUSY_BACKOFF_FUZZ_MILLIS: i64 = 2 * 60 * 60_000;
/// Fixed API-34 full-backup Job constraint requiring device idle.
pub const FULL_BACKUP_REQUIRES_DEVICE_IDLE: bool = true;
/// First appId reserved for applications, used by API-34 `UserHandle.isCore` semantics.
pub const FIRST_APPLICATION_UID: i32 = 10_000;
/// Number of UIDs allocated to each Android user when extracting an appId.
pub const PER_USER_RANGE: i32 = 100_000;

/// The existing Backup Handler. Implementations enqueue onto that handler and must not create a
/// thread or execute the closure inline from a Settings/Binder callback.
pub trait BackupHandler: Send + Sync + 'static {
    /// Enqueues one owner closure on the existing per-user Backup Handler.
    fn post(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), String>;
}

/// Lifetime of the exact Settings/DeviceConfig observer and connection-listener registration.
/// Dropping it must unregister observers and suppress callbacks already queued by the source.
pub trait BackupConfigSourceRegistration: Send + Sync + 'static {}

/// Raw SettingsProvider state at one register/query or query cut.
///
/// `agent_timeout_parameters` is the effective Global value, including a non-empty
/// `def_backup_agent_timeout_parameters` that SettingsProvider materialized during bootstrap.
/// `manager_constants` is the corresponding per-user Secure value, including its resource-overlay
/// default. An absent value is therefore a successful Settings read and uses the Java owner's
/// hard-coded defaults; it is not source failure. API 34 has no overlapping Secure/DeviceConfig
/// keys: each key is resolved by its original owner, so this merge must not invent a cross-source
/// override rule.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RawBackupConfigSnapshot {
    /// Source-owned monotonic generation for this live connection.
    pub source_generation: u64,
    /// Effective Global comma-delimited agent-timeout setting, or `None` when absent/null.
    pub agent_timeout_parameters: Option<String>,
    /// Effective Secure comma-delimited scheduling setting for the requested concrete user.
    pub manager_constants: Option<String>,
    /// Complete `backup_and_restore` namespace. A present null is distinct from absence but both
    /// use the DeviceConfig typed getter default.
    pub device_config: BTreeMap<String, Option<String>>,
}

/// Source callback. The source dispatches through its D05 observer/connection adapter; this owner
/// immediately posts the event to the Backup Handler.
pub trait BackupConfigSourceCallback: Send + Sync + 'static {
    /// Reports one source change or SettingsProvider connection transition.
    fn on_source_event(&self, event: BackupConfigSourceEvent);
}

/// Events emitted by the narrow D05 Settings/DeviceConfig source registration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackupConfigSourceEvent {
    /// A published Global, per-user Secure, or DeviceConfig namespace mutation is observable.
    Changed {
        /// Source-owned generation at or after the published change notification.
        source_generation: u64,
    },
    /// SettingsProvider (or its content endpoint) died. Consumers must fail closed immediately
    /// when this event reaches the Backup Handler.
    ProviderDied,
    /// The existing D05 connection listener observed a replacement provider. The owner will
    /// register observers first and only then query the replacement.
    ProviderAvailable,
}

/// Exact observer/connection lifetime and initial query result from register-then-query.
pub struct BackupConfigSourceSession {
    /// Registration retaining all three observers and D05's provider connection listener.
    pub registration: Arc<dyn BackupConfigSourceRegistration>,
    /// Query performed after registration. Keeping the session even when this read fails retains
    /// the D05 connection listener needed for deterministic recovery.
    pub initial: Result<RawBackupConfigSnapshot, String>,
}

/// Narrow D05 Content/Settings adapter required by Backup.
///
/// Production implementations use D05's `observe_global_then_read` for
/// `backup_agent_timeout_parameters`, `observe_secure_for_all_users` for
/// `backup_manager_constants` while filtering delivery to this concrete `user_id`, and
/// `observe_device_config_then_read` for `backup_and_restore`. They register every observer before
/// completing the merged query cut, under a scoped cleared Binder identity, then restore identity
/// before returning. `query` uses the same identity rule. The registration also retains D05's
/// provider connection listener across provider death. Neither method may wait indefinitely for
/// provider publication on the Backup Handler; absence is an error and later publication is
/// delivered through the connection listener.
pub trait BackupTimeoutConfigSource: Send + Sync + 'static {
    /// Registers the per-user Backup observers before taking their merged initial query cut.
    ///
    /// An outer error means no usable registration exists. A successful session can carry an
    /// initial query error while retaining its connection listener for recovery.
    fn register_then_query(
        &self,
        user_id: i32,
        callback: Arc<dyn BackupConfigSourceCallback>,
    ) -> Result<BackupConfigSourceSession, String>;

    /// Reads all three current source groups for `user_id` after a registered change.
    fn query(&self, user_id: i32) -> Result<RawBackupConfigSnapshot, String>;
}

/// Parsed API-34 BackupAgent and restore-session timeout values from the Global setting.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentTimeouts {
    /// Key/value BackupAgent operation deadline in milliseconds.
    pub kv_backup_agent_timeout_millis: i64,
    /// Ordinary full-data BackupAgent operation deadline in milliseconds.
    pub full_backup_agent_timeout_millis: i64,
    /// Shared-storage BackupAgent operation deadline in milliseconds.
    pub shared_backup_agent_timeout_millis: i64,
    /// Non-core application restore-agent operation deadline in milliseconds.
    pub restore_agent_timeout_millis: i64,
    /// Core/system restore-agent operation deadline in milliseconds.
    pub restore_system_agent_timeout_millis: i64,
    /// `doRestoreFinished` agent operation deadline in milliseconds.
    pub restore_agent_finished_timeout_millis: i64,
    /// Restore-session inactivity deadline in milliseconds.
    pub restore_session_timeout_millis: i64,
    /// Quota-exceeded BackupAgent callback deadline in milliseconds.
    pub quota_exceeded_timeout_millis: i64,
}

impl AgentTimeouts {
    /// API-34 `UserHandle.isCore`: negative UIDs are not core; otherwise compare appId.
    pub fn restore_agent_timeout_for_uid(&self, uid: i32) -> i64 {
        let is_core = uid >= 0 && uid % PER_USER_RANGE < FIRST_APPLICATION_UID;
        if is_core {
            self.restore_system_agent_timeout_millis
        } else {
            self.restore_agent_timeout_millis
        }
    }
}

impl Default for AgentTimeouts {
    fn default() -> Self {
        Self {
            kv_backup_agent_timeout_millis: DEFAULT_KV_BACKUP_AGENT_TIMEOUT_MILLIS,
            full_backup_agent_timeout_millis: DEFAULT_FULL_BACKUP_AGENT_TIMEOUT_MILLIS,
            shared_backup_agent_timeout_millis: DEFAULT_SHARED_BACKUP_AGENT_TIMEOUT_MILLIS,
            restore_agent_timeout_millis: DEFAULT_RESTORE_AGENT_TIMEOUT_MILLIS,
            restore_system_agent_timeout_millis: DEFAULT_RESTORE_SYSTEM_AGENT_TIMEOUT_MILLIS,
            restore_agent_finished_timeout_millis: DEFAULT_RESTORE_AGENT_FINISHED_TIMEOUT_MILLIS,
            restore_session_timeout_millis: DEFAULT_RESTORE_SESSION_TIMEOUT_MILLIS,
            quota_exceeded_timeout_millis: DEFAULT_QUOTA_EXCEEDED_TIMEOUT_MILLIS,
        }
    }
}

/// DeviceConfig deadlines consumed by `BackupTransportClient` operation styles.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupTransportTimeouts {
    /// Deadline in milliseconds for transport results delivered through typed futures.
    pub future_timeout_millis: i64,
    /// Deadline in milliseconds for transport results delivered through status callbacks.
    pub callback_timeout_millis: i64,
}

impl Default for BackupTransportTimeouts {
    fn default() -> Self {
        Self {
            future_timeout_millis: DEFAULT_BACKUP_TRANSPORT_FUTURE_TIMEOUT_MILLIS,
            callback_timeout_millis: DEFAULT_BACKUP_TRANSPORT_CALLBACK_TIMEOUT_MILLIS,
        }
    }
}

/// DeviceConfig byte-buffer sizes used along the full-backup transport data path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FullBackupBuffers {
    /// Maximum chunk written from the full-backup task to its transport, in bytes.
    pub write_to_transport_buffer_size_bytes: i32,
    /// Maximum chunk routed from the BackupAgent pipe by `FullBackupUtils`, in bytes.
    pub utils_route_buffer_size_bytes: i32,
}

impl Default for FullBackupBuffers {
    fn default() -> Self {
        Self {
            write_to_transport_buffer_size_bytes:
                DEFAULT_FULL_BACKUP_WRITE_TO_TRANSPORT_BUFFER_SIZE_BYTES,
            utils_route_buffer_size_bytes: DEFAULT_FULL_BACKUP_UTILS_ROUTE_BUFFER_SIZE_BYTES,
        }
    }
}

/// DeviceConfig decisions consumed by the unified restore state machine.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RestoreFeatureFlags {
    /// Whether KV restore advances to the next package after a transport-level failure.
    pub continue_after_transport_failure_in_kv_restore: bool,
}

impl Default for RestoreFeatureFlags {
    fn default() -> Self {
        Self {
            continue_after_transport_failure_in_kv_restore:
                DEFAULT_UNIFIED_RESTORE_CONTINUE_AFTER_TRANSPORT_FAILURE_IN_KV_RESTORE,
        }
    }
}

/// Per-user Backup scheduling parameters and the adjacent fixed API-34 Job policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SchedulingConfig {
    /// Nominal interval between key/value backup passes, in milliseconds.
    pub key_value_backup_interval_milliseconds: i64,
    /// Random range added to the nominal key/value interval, in milliseconds.
    pub key_value_backup_fuzz_milliseconds: i64,
    /// Whether the key/value backup Job requires charging.
    pub key_value_backup_require_charging: bool,
    /// Numeric `JobInfo` network constraint for the key/value backup Job.
    pub key_value_backup_required_network_type: i32,
    /// Nominal interval between full-data backups of a package, in milliseconds.
    pub full_backup_interval_milliseconds: i64,
    /// Whether the full-data backup Job requires charging.
    pub full_backup_require_charging: bool,
    /// Numeric `JobInfo` network constraint for the full-data backup Job.
    pub full_backup_required_network_type: i32,
    /// Package names receiving API-34's backup-finished notification broadcast.
    pub backup_finished_notification_receivers: Vec<String>,
    /// Fixed maximum deferral applied to the key/value backup Job, in milliseconds.
    pub key_value_max_deferral_millis: i64,
    /// Fixed minimum delay before reconsidering a busy full-backup target, in milliseconds.
    pub busy_backoff_min_millis: i64,
    /// Fixed random range added to busy-target delay, in milliseconds.
    pub busy_backoff_fuzz_millis: i64,
    /// Fixed requirement that the full-data backup Job run while the device is idle.
    pub full_backup_requires_device_idle: bool,
}

impl Default for SchedulingConfig {
    fn default() -> Self {
        Self {
            key_value_backup_interval_milliseconds: DEFAULT_KEY_VALUE_BACKUP_INTERVAL_MILLISECONDS,
            key_value_backup_fuzz_milliseconds: DEFAULT_KEY_VALUE_BACKUP_FUZZ_MILLISECONDS,
            key_value_backup_require_charging: DEFAULT_KEY_VALUE_BACKUP_REQUIRE_CHARGING,
            key_value_backup_required_network_type: DEFAULT_KEY_VALUE_BACKUP_REQUIRED_NETWORK_TYPE,
            full_backup_interval_milliseconds: DEFAULT_FULL_BACKUP_INTERVAL_MILLISECONDS,
            full_backup_require_charging: DEFAULT_FULL_BACKUP_REQUIRE_CHARGING,
            full_backup_required_network_type: DEFAULT_FULL_BACKUP_REQUIRED_NETWORK_TYPE,
            backup_finished_notification_receivers: Vec::new(),
            key_value_max_deferral_millis: KEY_VALUE_MAX_DEFERRAL_MILLIS,
            busy_backoff_min_millis: BUSY_BACKOFF_MIN_MILLIS,
            busy_backoff_fuzz_millis: BUSY_BACKOFF_FUZZ_MILLIS,
            full_backup_requires_device_idle: FULL_BACKUP_REQUIRES_DEVICE_IDLE,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ConfigValues {
    agent: AgentTimeouts,
    transport: BackupTransportTimeouts,
    buffers: FullBackupBuffers,
    restore_flags: RestoreFeatureFlags,
    scheduling: SchedulingConfig,
}

/// One immutable publication. Every projection cloned from this handle has exactly this generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupConfigSnapshot {
    generation: u64,
    values: Arc<ConfigValues>,
}

impl BackupConfigSnapshot {
    /// Returns the nonzero per-user authority generation shared by every projection.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Projects all Global BackupAgent timeouts without taking another authority snapshot.
    pub fn agent_timeouts(&self) -> AgentTimeoutsSnapshot {
        AgentTimeoutsSnapshot {
            generation: self.generation,
            values: self.values.agent.clone(),
        }
    }

    /// Projects the parameters needed to construct agent, transport, and restore operations.
    pub fn operation_config(&self) -> OperationConfigSnapshot {
        OperationConfigSnapshot {
            generation: self.generation,
            agent_timeouts: self.values.agent.clone(),
            transport_timeouts: self.values.transport.clone(),
            full_backup_buffers: self.values.buffers.clone(),
            restore_flags: self.values.restore_flags.clone(),
        }
    }

    /// Projects the complete per-user scheduling policy used by Backup jobs and queues.
    pub fn scheduling_config(&self) -> SchedulingConfigSnapshot {
        SchedulingConfigSnapshot {
            generation: self.generation,
            values: self.values.scheduling.clone(),
        }
    }

    /// Projects the two DeviceConfig transport deadlines from this exact generation.
    pub fn transport_timeouts(&self) -> BackupTransportTimeoutsSnapshot {
        BackupTransportTimeoutsSnapshot {
            generation: self.generation,
            values: self.values.transport.clone(),
        }
    }
}

/// Generation-bound Global BackupAgent timeout projection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentTimeoutsSnapshot {
    /// Per-user authority generation that produced `values`.
    pub generation: u64,
    /// Parsed Global agent and restore-session timeout values.
    pub values: AgentTimeouts,
}

/// Generation-bound parameters consumed while constructing one Backup operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OperationConfigSnapshot {
    /// Per-user authority generation shared by every field in this projection.
    pub generation: u64,
    /// Global timeouts used by BackupAgent, restore-agent, and session operations.
    pub agent_timeouts: AgentTimeouts,
    /// DeviceConfig deadlines used by callback and future transport operations.
    pub transport_timeouts: BackupTransportTimeouts,
    /// DeviceConfig full-backup pipe and transport buffer sizes.
    pub full_backup_buffers: FullBackupBuffers,
    /// DeviceConfig unified-restore continuation decision.
    pub restore_flags: RestoreFeatureFlags,
}

/// Generation-bound per-user Backup scheduling projection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SchedulingConfigSnapshot {
    /// Per-user authority generation that produced `values`.
    pub generation: u64,
    /// Secure scheduling parameters plus fixed API-34 Job policy.
    pub values: SchedulingConfig,
}

/// Generation-bound DeviceConfig transport deadline projection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupTransportTimeoutsSnapshot {
    /// Per-user authority generation that produced `values`.
    pub generation: u64,
    /// Future-style and callback-style transport deadlines.
    pub values: BackupTransportTimeouts,
}

/// Consumer edge used by BackupTransportClient and TransportStatusCallback.
pub trait BackupTransportTimeoutsSource {
    /// Acquires both transport deadlines from one ready owner generation.
    fn backup_transport_timeouts(
        &self,
    ) -> Result<BackupTransportTimeoutsSnapshot, BackupConfigUnavailable>;
}

/// Consumer edge for BackupAgent, restore-agent, session, and quota callback deadlines.
pub trait BackupAgentTimeoutsSource {
    /// Acquires every Global agent timeout from one ready owner generation.
    fn backup_agent_timeouts(&self) -> Result<AgentTimeoutsSnapshot, BackupConfigUnavailable>;
}

/// Consumer edge for operation construction and OperationStorage timeout selection.
pub trait BackupOperationConfigSource {
    /// Acquires agent, transport, buffer, and restore flags from one owner generation.
    fn backup_operation_config(&self) -> Result<OperationConfigSnapshot, BackupConfigUnavailable>;
}

/// Consumer edge for KeyValueBackupJob, FullBackupJob, and the full-backup queue.
pub trait BackupSchedulingConfigSource {
    /// Acquires the complete per-user scheduling policy from one ready owner generation.
    fn backup_scheduling_config(&self)
        -> Result<SchedulingConfigSnapshot, BackupConfigUnavailable>;
}

/// Per-user observer/readiness lifecycle serialized by the existing Backup Handler.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackupConfigLifecycle {
    /// User service is absent/stopped; no registration or readable snapshot exists.
    Stopped,
    /// User service started, but per-user Secure settings are not yet available before unlock.
    StartedLocked,
    /// Handler is registering all observers before obtaining the initial merged query.
    Connecting,
    /// One immutable generation is available to every Backup consumer.
    Ready,
    /// Source is absent/dead/failed; consumers fail closed while registration awaits recovery.
    WaitingForProvider,
}

/// Why a per-user timeout/config snapshot cannot currently be supplied.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BackupConfigUnavailable {
    /// Construction rejected a negative Android user identifier.
    InvalidUser(i32),
    /// The existing Backup Handler rejected a lifecycle or source event closure.
    HandlerRejected(String),
    /// Production composition did not provide the mandatory typed D05 source.
    MissingSource,
    /// The per-user Backup service has not started or has already stopped.
    UserStopped,
    /// The user has started but not unlocked, so per-user Secure state is unavailable.
    UserLocked,
    /// Register-then-query is still in progress on the Backup Handler.
    Connecting,
    /// SettingsProvider registration/query/death made the source unavailable.
    ProviderUnavailable(String),
}

impl fmt::Display for BackupConfigUnavailable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUser(user_id) => write!(formatter, "invalid Android user {user_id}"),
            Self::HandlerRejected(detail) => {
                write!(formatter, "Backup Handler rejected event: {detail}")
            }
            Self::MissingSource => {
                formatter.write_str("Backup Settings/DeviceConfig source is absent")
            }
            Self::UserStopped => formatter.write_str("Backup timeout/config owner is stopped"),
            Self::UserLocked => formatter.write_str("Backup user has not unlocked"),
            Self::Connecting => {
                formatter.write_str("Backup timeout/config initial snapshot is pending")
            }
            Self::ProviderUnavailable(detail) => {
                write!(formatter, "SettingsProvider unavailable: {detail}")
            }
        }
    }
}

impl std::error::Error for BackupConfigUnavailable {}

struct OwnerState {
    lifecycle: BackupConfigLifecycle,
    lifecycle_generation: u64,
    binding_generation: u64,
    next_binding_generation: u64,
    next_snapshot_generation: u64,
    last_source_generation: Option<u64>,
    snapshot: Option<BackupConfigSnapshot>,
    registration: Option<Arc<dyn BackupConfigSourceRegistration>>,
    unavailable_detail: Option<String>,
}

impl Default for OwnerState {
    fn default() -> Self {
        Self {
            lifecycle: BackupConfigLifecycle::Stopped,
            lifecycle_generation: 0,
            binding_generation: 0,
            next_binding_generation: 1,
            next_snapshot_generation: 1,
            last_source_generation: None,
            snapshot: None,
            registration: None,
            unavailable_detail: None,
        }
    }
}

/// One per-user BackupManagerService-owned configuration authority.
pub struct NativeBackupTimeoutConfig {
    user_id: i32,
    source: Option<Arc<dyn BackupTimeoutConfigSource>>,
    handler: Arc<dyn BackupHandler>,
    state: Mutex<OwnerState>,
}

impl NativeBackupTimeoutConfig {
    /// Constructs a stopped per-user authority over the typed D05 source and existing Handler.
    ///
    /// Passing `None` is retained only as an explicit fail-closed composition state: it can never
    /// publish defaults as readiness. A negative `user_id` is rejected immediately.
    pub fn new(
        user_id: i32,
        source: Option<Arc<dyn BackupTimeoutConfigSource>>,
        handler: Arc<dyn BackupHandler>,
    ) -> Result<Arc<Self>, BackupConfigUnavailable> {
        if user_id < 0 {
            return Err(BackupConfigUnavailable::InvalidUser(user_id));
        }
        Ok(Arc::new(Self {
            user_id,
            source,
            handler,
            state: Mutex::new(OwnerState::default()),
        }))
    }

    /// Returns the concrete Android user owned by this authority instance.
    pub fn user_id(&self) -> i32 {
        self.user_id
    }

    /// Queues the user-start boundary. No observer is registered and no default snapshot is
    /// published while credential-encrypted per-user Settings are still locked.
    pub fn on_user_started(self: &Arc<Self>) -> Result<(), BackupConfigUnavailable> {
        self.post_owner_event(|owner| owner.handle_user_started())
    }

    /// Queues unlock. The Handler performs register-then-query and publishes the initial snapshot.
    pub fn on_user_unlocked(self: &Arc<Self>) -> Result<(), BackupConfigUnavailable> {
        self.post_owner_event(|owner| owner.handle_user_unlocked())
    }

    /// Queues stop behind earlier Backup work, then removes registration and invalidates the
    /// snapshot. Callback generations captured before this cut can never publish again.
    pub fn on_user_stopped(self: &Arc<Self>) -> Result<(), BackupConfigUnavailable> {
        self.post_owner_event(|owner| owner.handle_user_stopped())
    }

    /// Explicit connection-listener hook for an initial registration failure where no session
    /// token was available to report `ProviderAvailable`.
    pub fn on_settings_provider_available(self: &Arc<Self>) -> Result<(), BackupConfigUnavailable> {
        self.post_owner_event(|owner| owner.handle_external_provider_available())
    }

    /// Returns the current observer/readiness state without fabricating a snapshot.
    pub fn lifecycle(&self) -> BackupConfigLifecycle {
        lock_state(&self.state).lifecycle
    }

    /// Atomic full-snapshot acquisition. Callers should acquire once at operation construction and
    /// take every required projection from that handle.
    pub fn snapshot(&self) -> Result<BackupConfigSnapshot, BackupConfigUnavailable> {
        let state = lock_state(&self.state);
        if let Some(snapshot) = state.snapshot.as_ref() {
            return Ok(snapshot.clone());
        }
        Err(unavailable_from_state(&state, self.source.is_some()))
    }

    fn post_owner_event<F>(self: &Arc<Self>, event: F) -> Result<(), BackupConfigUnavailable>
    where
        F: FnOnce(Arc<Self>) + Send + 'static,
    {
        let weak = Arc::downgrade(self);
        self.handler
            .post(Box::new(move || {
                if let Some(owner) = weak.upgrade() {
                    event(owner);
                }
            }))
            .map_err(BackupConfigUnavailable::HandlerRejected)
    }

    fn handle_user_started(self: Arc<Self>) {
        let old_registration = {
            let mut state = lock_state(&self.state);
            // BackupManagerService suppresses duplicate per-user service construction. Preserve
            // that idempotence at this boundary as well; a duplicate lifecycle callback must not
            // tear down a live observer or revoke a ready snapshot.
            if state.lifecycle != BackupConfigLifecycle::Stopped {
                return;
            }
            state.lifecycle_generation = state.lifecycle_generation.wrapping_add(1).max(1);
            state.binding_generation = 0;
            state.last_source_generation = None;
            state.snapshot = None;
            state.unavailable_detail = None;
            state.lifecycle = BackupConfigLifecycle::StartedLocked;
            state.registration.take()
        };
        drop(old_registration);
    }

    fn handle_user_unlocked(self: Arc<Self>) {
        let lifecycle_generation = {
            let mut state = lock_state(&self.state);
            if state.lifecycle != BackupConfigLifecycle::StartedLocked {
                return;
            }
            state.lifecycle = BackupConfigLifecycle::Connecting;
            state.lifecycle_generation
        };
        self.connect(lifecycle_generation);
    }

    fn handle_user_stopped(self: Arc<Self>) {
        let old_registration = {
            let mut state = lock_state(&self.state);
            state.lifecycle_generation = state.lifecycle_generation.wrapping_add(1).max(1);
            state.binding_generation = 0;
            state.last_source_generation = None;
            state.snapshot = None;
            state.unavailable_detail = None;
            state.lifecycle = BackupConfigLifecycle::Stopped;
            state.registration.take()
        };
        drop(old_registration);
    }

    fn handle_external_provider_available(self: Arc<Self>) {
        let lifecycle_generation = {
            let mut state = lock_state(&self.state);
            if state.lifecycle != BackupConfigLifecycle::WaitingForProvider {
                return;
            }
            state.lifecycle = BackupConfigLifecycle::Connecting;
            state.lifecycle_generation
        };
        self.connect(lifecycle_generation);
    }

    fn connect(self: &Arc<Self>, lifecycle_generation: u64) {
        let Some(source) = self.source.as_ref().cloned() else {
            let mut state = lock_state(&self.state);
            if state.lifecycle_generation == lifecycle_generation {
                state.lifecycle = BackupConfigLifecycle::WaitingForProvider;
                state.snapshot = None;
                state.unavailable_detail = Some("typed source is absent".to_owned());
            }
            return;
        };

        let binding_generation = {
            let mut state = lock_state(&self.state);
            if state.lifecycle_generation != lifecycle_generation
                || state.lifecycle == BackupConfigLifecycle::Stopped
            {
                return;
            }
            let generation = state.next_binding_generation;
            state.next_binding_generation = generation.wrapping_add(1).max(1);
            state.binding_generation = generation;
            generation
        };
        let callback: Arc<dyn BackupConfigSourceCallback> = Arc::new(SourceCallback {
            owner: Arc::downgrade(self),
            handler: self.handler.clone(),
            lifecycle_generation,
            binding_generation,
        });
        match source.register_then_query(self.user_id, callback) {
            Ok(session) => self.install_session(lifecycle_generation, binding_generation, session),
            Err(detail) => {
                let mut state = lock_state(&self.state);
                if state.lifecycle_generation == lifecycle_generation
                    && state.binding_generation == binding_generation
                {
                    state.snapshot = None;
                    state.lifecycle = BackupConfigLifecycle::WaitingForProvider;
                    state.unavailable_detail = Some(detail);
                }
            }
        }
    }

    fn install_session(
        &self,
        lifecycle_generation: u64,
        binding_generation: u64,
        session: BackupConfigSourceSession,
    ) {
        let BackupConfigSourceSession {
            registration,
            initial,
        } = session;
        let initial = match initial {
            Ok(initial) => initial,
            Err(detail) => {
                let old_registration = {
                    let mut state = lock_state(&self.state);
                    if state.lifecycle_generation != lifecycle_generation
                        || state.binding_generation != binding_generation
                        || state.lifecycle == BackupConfigLifecycle::Stopped
                    {
                        drop(state);
                        drop(registration);
                        return;
                    }
                    state.snapshot = None;
                    state.lifecycle = BackupConfigLifecycle::WaitingForProvider;
                    state.unavailable_detail = Some(detail);
                    state.registration.replace(registration)
                };
                drop(old_registration);
                return;
            }
        };
        let values = parse_raw_snapshot(&initial);
        let old_registration = {
            let mut state = lock_state(&self.state);
            if state.lifecycle_generation != lifecycle_generation
                || state.binding_generation != binding_generation
                || state.lifecycle == BackupConfigLifecycle::Stopped
            {
                drop(state);
                drop(registration);
                return;
            }
            let generation = state.next_snapshot_generation;
            state.next_snapshot_generation = generation.wrapping_add(1).max(1);
            state.snapshot = Some(BackupConfigSnapshot {
                generation,
                values: Arc::new(values),
            });
            state.last_source_generation = Some(initial.source_generation);
            state.lifecycle = BackupConfigLifecycle::Ready;
            state.unavailable_detail = None;
            state.registration.replace(registration)
        };
        drop(old_registration);
    }

    fn handle_source_event(
        self: Arc<Self>,
        lifecycle_generation: u64,
        binding_generation: u64,
        event: BackupConfigSourceEvent,
    ) {
        {
            let state = lock_state(&self.state);
            if state.lifecycle_generation != lifecycle_generation
                || state.binding_generation != binding_generation
                || state.lifecycle == BackupConfigLifecycle::Stopped
            {
                return;
            }
        }
        match event {
            BackupConfigSourceEvent::Changed { source_generation } => {
                let waiting =
                    lock_state(&self.state).lifecycle == BackupConfigLifecycle::WaitingForProvider;
                if waiting {
                    // A failed read does not necessarily produce a Binder death/publication event.
                    // Treat the next real Settings notification as proof that the source can be
                    // retried, but still register before querying it.
                    {
                        let mut state = lock_state(&self.state);
                        state.lifecycle = BackupConfigLifecycle::Connecting;
                    }
                    self.connect(lifecycle_generation);
                } else {
                    self.refresh(lifecycle_generation, binding_generation, source_generation)
                }
            }
            BackupConfigSourceEvent::ProviderDied => {
                let mut state = lock_state(&self.state);
                if state.lifecycle_generation == lifecycle_generation
                    && state.binding_generation == binding_generation
                {
                    state.snapshot = None;
                    state.lifecycle = BackupConfigLifecycle::WaitingForProvider;
                    state.unavailable_detail = Some("provider died".to_owned());
                }
                // Retain the D05 connection-listener registration so it can report replacement.
            }
            BackupConfigSourceEvent::ProviderAvailable => {
                let should_connect = {
                    let mut state = lock_state(&self.state);
                    if state.lifecycle_generation != lifecycle_generation
                        || state.binding_generation != binding_generation
                        || state.lifecycle != BackupConfigLifecycle::WaitingForProvider
                    {
                        false
                    } else {
                        state.lifecycle = BackupConfigLifecycle::Connecting;
                        true
                    }
                };
                if should_connect {
                    self.connect(lifecycle_generation);
                }
            }
        }
    }

    fn refresh(
        &self,
        lifecycle_generation: u64,
        binding_generation: u64,
        observed_generation: u64,
    ) {
        let should_query = {
            let state = lock_state(&self.state);
            state.lifecycle_generation == lifecycle_generation
                && state.binding_generation == binding_generation
                && state.lifecycle == BackupConfigLifecycle::Ready
                && state
                    .last_source_generation
                    .map_or(true, |current| observed_generation > current)
        };
        if !should_query {
            return;
        }
        let Some(source) = self.source.as_ref() else {
            return;
        };
        let raw = match source.query(self.user_id) {
            Ok(raw) => raw,
            Err(detail) => {
                let mut state = lock_state(&self.state);
                if state.lifecycle_generation == lifecycle_generation
                    && state.binding_generation == binding_generation
                {
                    state.snapshot = None;
                    state.lifecycle = BackupConfigLifecycle::WaitingForProvider;
                    state.unavailable_detail = Some(detail);
                }
                return;
            }
        };
        if raw.source_generation < observed_generation {
            let mut state = lock_state(&self.state);
            if state.lifecycle_generation == lifecycle_generation
                && state.binding_generation == binding_generation
            {
                state.snapshot = None;
                state.lifecycle = BackupConfigLifecycle::WaitingForProvider;
                state.unavailable_detail =
                    Some("query preceded the observer generation; reconnect required".to_owned());
            }
            return;
        }
        let values = parse_raw_snapshot(&raw);
        let mut state = lock_state(&self.state);
        if state.lifecycle_generation != lifecycle_generation
            || state.binding_generation != binding_generation
            || state.lifecycle != BackupConfigLifecycle::Ready
            || state
                .last_source_generation
                .map_or(false, |current| raw.source_generation <= current)
        {
            return;
        }
        let generation = state.next_snapshot_generation;
        state.next_snapshot_generation = generation.wrapping_add(1).max(1);
        state.snapshot = Some(BackupConfigSnapshot {
            generation,
            values: Arc::new(values),
        });
        state.last_source_generation = Some(raw.source_generation);
    }
}

impl BackupTransportTimeoutsSource for NativeBackupTimeoutConfig {
    fn backup_transport_timeouts(
        &self,
    ) -> Result<BackupTransportTimeoutsSnapshot, BackupConfigUnavailable> {
        self.snapshot()
            .map(|snapshot| snapshot.transport_timeouts())
    }
}

impl BackupAgentTimeoutsSource for NativeBackupTimeoutConfig {
    fn backup_agent_timeouts(&self) -> Result<AgentTimeoutsSnapshot, BackupConfigUnavailable> {
        self.snapshot().map(|snapshot| snapshot.agent_timeouts())
    }
}

impl BackupOperationConfigSource for NativeBackupTimeoutConfig {
    fn backup_operation_config(&self) -> Result<OperationConfigSnapshot, BackupConfigUnavailable> {
        self.snapshot().map(|snapshot| snapshot.operation_config())
    }
}

impl BackupSchedulingConfigSource for NativeBackupTimeoutConfig {
    fn backup_scheduling_config(
        &self,
    ) -> Result<SchedulingConfigSnapshot, BackupConfigUnavailable> {
        self.snapshot().map(|snapshot| snapshot.scheduling_config())
    }
}

struct SourceCallback {
    owner: Weak<NativeBackupTimeoutConfig>,
    handler: Arc<dyn BackupHandler>,
    lifecycle_generation: u64,
    binding_generation: u64,
}

impl BackupConfigSourceCallback for SourceCallback {
    fn on_source_event(&self, event: BackupConfigSourceEvent) {
        let owner = self.owner.clone();
        let lifecycle_generation = self.lifecycle_generation;
        let binding_generation = self.binding_generation;
        let _ = self.handler.post(Box::new(move || {
            if let Some(owner) = owner.upgrade() {
                owner.handle_source_event(lifecycle_generation, binding_generation, event);
            }
        }));
    }
}

fn lock_state(state: &Mutex<OwnerState>) -> MutexGuard<'_, OwnerState> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn unavailable_from_state(state: &OwnerState, has_source: bool) -> BackupConfigUnavailable {
    if !has_source {
        return BackupConfigUnavailable::MissingSource;
    }
    match state.lifecycle {
        BackupConfigLifecycle::Stopped => BackupConfigUnavailable::UserStopped,
        BackupConfigLifecycle::StartedLocked => BackupConfigUnavailable::UserLocked,
        BackupConfigLifecycle::Connecting => BackupConfigUnavailable::Connecting,
        BackupConfigLifecycle::WaitingForProvider => BackupConfigUnavailable::ProviderUnavailable(
            state
                .unavailable_detail
                .clone()
                .unwrap_or_else(|| "provider unavailable".to_owned()),
        ),
        BackupConfigLifecycle::Ready => {
            BackupConfigUnavailable::ProviderUnavailable("ready state has no snapshot".to_owned())
        }
    }
}

fn parse_raw_snapshot(raw: &RawBackupConfigSnapshot) -> ConfigValues {
    let agent_values = parse_key_value_list(raw.agent_timeout_parameters.as_deref());
    let manager_values = parse_key_value_list(raw.manager_constants.as_deref());
    ConfigValues {
        agent: AgentTimeouts {
            kv_backup_agent_timeout_millis: get_i64(
                &agent_values,
                KV_BACKUP_AGENT_TIMEOUT_MILLIS,
                DEFAULT_KV_BACKUP_AGENT_TIMEOUT_MILLIS,
            ),
            full_backup_agent_timeout_millis: get_i64(
                &agent_values,
                FULL_BACKUP_AGENT_TIMEOUT_MILLIS,
                DEFAULT_FULL_BACKUP_AGENT_TIMEOUT_MILLIS,
            ),
            shared_backup_agent_timeout_millis: get_i64(
                &agent_values,
                SHARED_BACKUP_AGENT_TIMEOUT_MILLIS,
                DEFAULT_SHARED_BACKUP_AGENT_TIMEOUT_MILLIS,
            ),
            restore_agent_timeout_millis: get_i64(
                &agent_values,
                RESTORE_AGENT_TIMEOUT_MILLIS,
                DEFAULT_RESTORE_AGENT_TIMEOUT_MILLIS,
            ),
            restore_system_agent_timeout_millis: get_i64(
                &agent_values,
                RESTORE_SYSTEM_AGENT_TIMEOUT_MILLIS,
                DEFAULT_RESTORE_SYSTEM_AGENT_TIMEOUT_MILLIS,
            ),
            restore_agent_finished_timeout_millis: get_i64(
                &agent_values,
                RESTORE_AGENT_FINISHED_TIMEOUT_MILLIS,
                DEFAULT_RESTORE_AGENT_FINISHED_TIMEOUT_MILLIS,
            ),
            restore_session_timeout_millis: get_i64(
                &agent_values,
                RESTORE_SESSION_TIMEOUT_MILLIS,
                DEFAULT_RESTORE_SESSION_TIMEOUT_MILLIS,
            ),
            quota_exceeded_timeout_millis: get_i64(
                &agent_values,
                QUOTA_EXCEEDED_TIMEOUT_MILLIS,
                DEFAULT_QUOTA_EXCEEDED_TIMEOUT_MILLIS,
            ),
        },
        transport: BackupTransportTimeouts {
            future_timeout_millis: device_config_i64(
                &raw.device_config,
                BACKUP_TRANSPORT_FUTURE_TIMEOUT_MILLIS,
                DEFAULT_BACKUP_TRANSPORT_FUTURE_TIMEOUT_MILLIS,
            ),
            callback_timeout_millis: device_config_i64(
                &raw.device_config,
                BACKUP_TRANSPORT_CALLBACK_TIMEOUT_MILLIS,
                DEFAULT_BACKUP_TRANSPORT_CALLBACK_TIMEOUT_MILLIS,
            ),
        },
        buffers: FullBackupBuffers {
            write_to_transport_buffer_size_bytes: device_config_i32(
                &raw.device_config,
                FULL_BACKUP_WRITE_TO_TRANSPORT_BUFFER_SIZE_BYTES,
                DEFAULT_FULL_BACKUP_WRITE_TO_TRANSPORT_BUFFER_SIZE_BYTES,
            ),
            utils_route_buffer_size_bytes: device_config_i32(
                &raw.device_config,
                FULL_BACKUP_UTILS_ROUTE_BUFFER_SIZE_BYTES,
                DEFAULT_FULL_BACKUP_UTILS_ROUTE_BUFFER_SIZE_BYTES,
            ),
        },
        restore_flags: RestoreFeatureFlags {
            continue_after_transport_failure_in_kv_restore: device_config_bool(
                &raw.device_config,
                UNIFIED_RESTORE_CONTINUE_AFTER_TRANSPORT_FAILURE_IN_KV_RESTORE,
                DEFAULT_UNIFIED_RESTORE_CONTINUE_AFTER_TRANSPORT_FAILURE_IN_KV_RESTORE,
            ),
        },
        scheduling: SchedulingConfig {
            key_value_backup_interval_milliseconds: get_i64(
                &manager_values,
                KEY_VALUE_BACKUP_INTERVAL_MILLISECONDS,
                DEFAULT_KEY_VALUE_BACKUP_INTERVAL_MILLISECONDS,
            ),
            key_value_backup_fuzz_milliseconds: get_i64(
                &manager_values,
                KEY_VALUE_BACKUP_FUZZ_MILLISECONDS,
                DEFAULT_KEY_VALUE_BACKUP_FUZZ_MILLISECONDS,
            ),
            key_value_backup_require_charging: get_java_bool(
                &manager_values,
                KEY_VALUE_BACKUP_REQUIRE_CHARGING,
                DEFAULT_KEY_VALUE_BACKUP_REQUIRE_CHARGING,
            ),
            key_value_backup_required_network_type: get_i32(
                &manager_values,
                KEY_VALUE_BACKUP_REQUIRED_NETWORK_TYPE,
                DEFAULT_KEY_VALUE_BACKUP_REQUIRED_NETWORK_TYPE,
            ),
            full_backup_interval_milliseconds: get_i64(
                &manager_values,
                FULL_BACKUP_INTERVAL_MILLISECONDS,
                DEFAULT_FULL_BACKUP_INTERVAL_MILLISECONDS,
            ),
            full_backup_require_charging: get_java_bool(
                &manager_values,
                FULL_BACKUP_REQUIRE_CHARGING,
                DEFAULT_FULL_BACKUP_REQUIRE_CHARGING,
            ),
            full_backup_required_network_type: get_i32(
                &manager_values,
                FULL_BACKUP_REQUIRED_NETWORK_TYPE,
                DEFAULT_FULL_BACKUP_REQUIRED_NETWORK_TYPE,
            ),
            backup_finished_notification_receivers: get_receivers(&manager_values),
            ..SchedulingConfig::default()
        },
    }
}

/// API-34 KeyValueListParser behavior for the comma-delimited Backup strings. A malformed pair
/// clears the entire map; duplicate keys retain the last value.
fn parse_key_value_list(value: Option<&str>) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    let Some(value) = value else {
        return values;
    };
    if value.is_empty() {
        return values;
    }
    for pair in value.split_terminator(',') {
        let Some(separator) = pair.find('=') else {
            values.clear();
            return values;
        };
        let key = java_trim(&pair[..separator]).to_owned();
        let item = java_trim(&pair[separator + 1..]).to_owned();
        values.insert(key, item);
    }
    values
}

fn java_trim(value: &str) -> &str {
    value.trim_matches(|character| character <= '\u{20}')
}

fn get_i64(values: &BTreeMap<String, String>, key: &str, default_value: i64) -> i64 {
    values
        .get(key)
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(default_value)
}

fn get_i32(values: &BTreeMap<String, String>, key: &str, default_value: i32) -> i32 {
    values
        .get(key)
        .and_then(|value| value.parse::<i32>().ok())
        .unwrap_or(default_value)
}

fn get_java_bool(values: &BTreeMap<String, String>, key: &str, default_value: bool) -> bool {
    values
        .get(key)
        .map(|value| value.eq_ignore_ascii_case("true"))
        .unwrap_or(default_value)
}

fn get_receivers(values: &BTreeMap<String, String>) -> Vec<String> {
    let Some(value) = values.get(BACKUP_FINISHED_NOTIFICATION_RECEIVERS) else {
        return Vec::new();
    };
    if value.is_empty() {
        return Vec::new();
    }
    let mut receivers: Vec<String> = value.split(':').map(str::to_owned).collect();
    while receivers.last().map_or(false, String::is_empty) {
        receivers.pop();
    }
    receivers
}

fn device_config_i64(
    values: &BTreeMap<String, Option<String>>,
    key: &str,
    default_value: i64,
) -> i64 {
    values
        .get(key)
        .and_then(|value| value.as_deref())
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(default_value)
}

fn device_config_i32(
    values: &BTreeMap<String, Option<String>>,
    key: &str,
    default_value: i32,
) -> i32 {
    values
        .get(key)
        .and_then(|value| value.as_deref())
        .and_then(|value| value.parse::<i32>().ok())
        .unwrap_or(default_value)
}

fn device_config_bool(
    values: &BTreeMap<String, Option<String>>,
    key: &str,
    default_value: bool,
) -> bool {
    values
        .get(key)
        .and_then(|value| value.as_deref())
        .map(|value| value.eq_ignore_ascii_case("true"))
        .unwrap_or(default_value)
}

#[cfg(test)]
mod tests;
