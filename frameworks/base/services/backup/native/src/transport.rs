// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Backup-owned transport selection and process-local connection leases.
//!
//! This mirrors Android 14 `TransportManager`/`TransportConnection`. The actual service bind and
//! typed Native transport Binder client are injected at the narrow
//! `BackupTransportServiceConnector` boundary; the manager continues to own selection,
//! registration, connection identity, disposal, and death-facing failure semantics.

use binder::ParcelFileDescriptor;
use std::collections::btree_map::Entry;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::native_backup::RestoreTransportIdentity;

/// Transport status indicating successful completion of the requested operation.
pub const TRANSPORT_OK: i32 = 0;
/// Generic API-34 transport failure status.
pub const TRANSPORT_ERROR: i32 = -1000;
/// API-34 status returned when a transport dataset has not been initialized.
pub const TRANSPORT_NOT_INITIALIZED: i32 = -1001;
/// API-34 status returned when a transport rejects one package.
pub const TRANSPORT_PACKAGE_REJECTED: i32 = -1002;
/// API-34 status used for an application BackupAgent failure.
pub const TRANSPORT_AGENT_ERROR: i32 = -1003;
/// API-34 status used when a requested BackupAgent/package is unknown.
pub const TRANSPORT_AGENT_UNKNOWN: i32 = -1004;
/// API-34 status returned when transport quota is exceeded.
pub const TRANSPORT_QUOTA_EXCEEDED: i32 = -1005;
/// API-34 status requiring a non-incremental key/value retry.
pub const TRANSPORT_NON_INCREMENTAL_BACKUP_REQUIRED: i32 = -1006;
/// API-34 full-restore stream sentinel indicating that no more bytes are available.
pub const NO_MORE_FULL_RESTORE_DATA: i32 = -1;
/// Restore-description data type for a key/value entity stream.
pub const RESTORE_DATA_KEY_VALUE: i32 = 1;
/// Restore-description data type for a full-backup archive stream.
pub const RESTORE_DATA_FULL_STREAM: i32 = 2;

/// API-34 `BackupTransport.FLAG_USER_INITIATED`.
pub const TRANSPORT_FLAG_USER_INITIATED: i32 = 1;
/// API-34 `BackupTransport.FLAG_INCREMENTAL`.
pub const TRANSPORT_FLAG_INCREMENTAL: i32 = 1 << 1;
/// API-34 `BackupTransport.FLAG_NON_INCREMENTAL`.
pub const TRANSPORT_FLAG_NON_INCREMENTAL: i32 = 1 << 2;
/// API-34 `BackupTransport.FLAG_DATA_NOT_CHANGED`.
pub const TRANSPORT_FLAG_DATA_NOT_CHANGED: i32 = 1 << 3;

/// API-34 `BackupAgent.FLAG_CLIENT_SIDE_ENCRYPTION_ENABLED` transport capability.
pub const TRANSPORT_CAPABILITY_CLIENT_SIDE_ENCRYPTION: i32 = 1;
/// API-34 device-to-device transport capability.
pub const TRANSPORT_CAPABILITY_DEVICE_TO_DEVICE_TRANSFER: i32 = 1 << 1;
/// API-34 test-only fake client-side-encryption transport capability.
pub const TRANSPORT_CAPABILITY_FAKE_CLIENT_SIDE_ENCRYPTION: i32 = i32::MIN;

const PACKAGE_MANAGER_SENTINEL: &str = "@pm@";
/// API-34 KeyValueBackupTask terminal unchanged-package sentinel.
pub const NO_DATA_END_SENTINEL: &str = "@end@";

/// Transport operation flags. Unknown bits are retained verbatim: the transport, rather than
/// Backup core, remains the authority for any future flag interpretation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupTransportFlags(pub i32);

/// Transport capabilities advertised by the live transport. Unknown bits are retained verbatim.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupTransportCapabilities(pub i32);

/// API-34 caller-specific decision for closing a key/value backup pass.
///
/// This is not transport policy. `KeyValueBackupTask.transportPerformBackup()` calls
/// `finishBackup()` only after `TRANSPORT_OK`, while its no-data unchanged-package path calls it
/// for every status except generic transport error and not-initialized. The client needs this
/// explicit rule to retain or retire its correlation state without guessing from a raw status.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyValueBackupFinishRule {
    /// Normal staged package data: finish only after `TRANSPORT_OK`.
    OnTransportOk,
    /// Unchanged-package or `@end@` sentinel: finish unless error/not-initialized.
    UnlessTransportErrorOrNotInitialized,
}

/// One transport-provided UI target corresponding to API-34's Intent-bearing registration
/// fields. This is a value projection, not a generic Intent compatibility layer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupTransportUiTarget {
    /// Target package name.
    pub package_name: String,
    /// Target class name.
    pub class_name: String,
    /// Optional explicit action.
    pub action: Option<String>,
    /// Optional data URI string.
    pub data_uri: Option<String>,
    /// Intent categories in source order.
    pub categories: Vec<String>,
    /// Intent flags retained verbatim.
    pub flags: i32,
}

/// Per-data-type counters supplied with one BackupManager monitor event.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupMonitorDataTypeResult {
    /// Transport-defined data type name.
    pub data_type: String,
    /// Number of successful entities.
    pub success_count: i32,
    /// Number of failed entities.
    pub fail_count: i32,
    /// Aggregate bytes for the data type.
    pub total_size_bytes: i64,
    /// Transport-defined error strings.
    pub errors: Vec<String>,
}

/// Exact value projection of one API-34 BackupManager monitor event.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupTransportMonitorEvent {
    /// BackupManager monitor event ID.
    pub event_id: i32,
    /// BackupManager monitor category.
    pub category: i32,
    /// Backup operation type.
    pub operation_type: i32,
    /// Optional package to which the event applies.
    pub package_name: Option<String>,
    /// Package version associated with the event.
    pub package_version: i64,
    /// Whether the originating operation cancelled all package work.
    pub cancel_all: bool,
    /// Optional illegal key emitted by a key/value BackupAgent.
    pub illegal_key: Option<String>,
    /// Preflight error or size result.
    pub preflight_error: i64,
    /// Optional exception text.
    pub exception_text: Option<String>,
    /// Source restore version.
    pub restore_version: i64,
    /// Whether restore policy elected to continue despite version mismatch.
    pub restore_anyway: bool,
    /// Whether restore policy permits APK installation.
    pub policy_allows_apks: bool,
    /// Optional manifest package name.
    pub manifest_package_name: Option<String>,
    /// Optional package owning widget payload.
    pub widget_package_name: Option<String>,
    /// Prior installed version used by restore policy.
    pub old_version: i64,
    /// Per-data-type results.
    pub data_type_results: Vec<BackupMonitorDataTypeResult>,
}

/// Transport-owned monitor capability returned by registration.
///
/// The caller may report an event only through this capability. A failure means the endpoint is
/// no longer usable for that notification; callers preserve their primary Backup result exactly
/// as API 34's one-way monitor delivery does.
pub trait BackupTransportMonitor: Send + Sync + 'static {
    /// Delivers one monitor event in call order.
    fn on_event(&self, event: BackupTransportMonitorEvent) -> Result<(), String>;
}

/// Immutable live transport registration facts.
///
/// These values are queried from the connected transport and must not be synthesized from
/// Package/SystemConfig state or cached across connection death.
pub struct BackupTransportRegistration {
    /// Transport-owned name used by Backup's current-transport authority.
    pub transport_name: String,
    /// Transport-owned directory name under Backup's per-user state root.
    pub state_directory_name: String,
    /// Human-readable current destination string.
    pub current_destination: String,
    /// Optional configuration UI target.
    pub configuration_ui: Option<BackupTransportUiTarget>,
    /// Optional data-management UI target.
    pub data_management_ui: Option<BackupTransportUiTarget>,
    /// Optional data-management label.
    pub data_management_label: Option<String>,
    /// Raw API-34 transport capability flags.
    pub capabilities: BackupTransportCapabilities,
    /// Optional transport-provided BackupManager monitor endpoint.
    pub monitor: Option<Arc<dyn BackupTransportMonitor>>,
}

/// The two delay values supplied by a transport for retry and full-backup scheduling.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupTransportSchedule {
    /// Delay requested after key/value failure or pending initialization.
    pub key_value_backup_delay_millis: i64,
    /// Delay requested after full-backup processing.
    pub full_backup_delay_millis: i64,
}

/// One backup policy query result for a package and backup mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupTransportPolicy {
    /// Whether the transport accepts this package for the requested backup mode.
    pub eligible: bool,
    /// Transport-provided quota in bytes. Negative values retain API-34 transport status values.
    pub quota_bytes: i64,
}

/// Request for one transport eligibility/quota query.
#[derive(Clone, Copy)]
pub struct BackupTransportPolicyRequest<'a> {
    /// Package/signing snapshot to query.
    pub package: &'a BackupTransportPackage,
    /// `true` for full backup and `false` for key/value backup.
    pub is_full_backup: bool,
}

/// One transport-advertised restore set.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupRestoreSet {
    /// Optional transport-defined set name.
    pub name: Option<String>,
    /// Optional source device name.
    pub device: Option<String>,
    /// Opaque restore-set token.
    pub token: u64,
    /// Transport capability flags for this restore set.
    pub transport_flags: BackupTransportCapabilities,
}

/// Immutable current restore catalog queried from one live transport.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupRestoreCatalog {
    /// Restore sets available from the current transport.
    pub available_restore_sets: Vec<BackupRestoreSet>,
    /// Current restore-set token, or zero when the transport has none.
    pub current_restore_set_token: u64,
}

/// Opaque positive `finishBackup()` transaction identity allocated by one connection.
///
/// Its raw value is a signed AIDL long and is valid only with its recorded D03 connection
/// generation. Construction is restricted to [`NativeTransportConnection`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct BackupPassId {
    connection_generation: u64,
    value: i64,
}

impl BackupPassId {
    /// Raw positive signed-long value carried to the typed transport endpoint.
    pub fn value(self) -> i64 {
        self.value
    }

    /// Exact D03 connection generation that allocated this token.
    pub fn connection_generation(self) -> u64 {
        self.connection_generation
    }
}

/// Opaque positive full-stream identity nested in one [`BackupPassId`].
///
/// Full-session and backup-pass values are allocated from the same non-reusing namespace, so
/// they are necessarily distinct even before the endpoint validates their one-to-one pairing.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct FullBackupSessionId {
    backup_pass: BackupPassId,
    value: i64,
}

impl FullBackupSessionId {
    /// Raw positive signed-long full-stream value carried to the typed transport endpoint.
    pub fn value(self) -> i64 {
        self.value
    }

    /// Owning `finishBackup()` pass.
    pub fn backup_pass(self) -> BackupPassId {
        self.backup_pass
    }

    /// Exact D03 connection generation that allocated this token.
    pub fn connection_generation(self) -> u64 {
        self.backup_pass.connection_generation
    }
}

/// API-34 `initializeDevice()` request within one caller-owned backup pass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InitializeDeviceRequest {
    /// The pass which must later be finished after successful initialization.
    pub backup_pass: BackupPassId,
}

/// API-34 key/value `performBackup()` request.
pub struct KeyValueBackupRequest<'a> {
    /// The continuous `finishBackup()` pass containing this package operation.
    pub backup_pass: BackupPassId,
    /// Package/signing snapshot for transport-side policy and storage selection.
    pub package: &'a BackupTransportPackage,
    /// Raw API-34 key/value operation flags.
    pub flags: BackupTransportFlags,
    /// The real Java-task rule that decides whether this pass stays open for `finishBackup()`.
    pub finish_rule: KeyValueBackupFinishRule,
    /// Borrowed stage descriptor. Binder duplicates it; the caller retains this descriptor.
    pub data: &'a ParcelFileDescriptor,
}

/// API-34 `clearBackupData()` request.
pub struct ClearBackupRequest<'a> {
    /// The continuous `finishBackup()` pass containing this clear.
    pub backup_pass: BackupPassId,
    /// Package/signing snapshot to clear.
    pub package: &'a BackupTransportPackage,
}

/// API-34 `performFullBackup()` request.
pub struct FullBackupRequest<'a> {
    /// Full-stream token and its owning backup pass.
    pub full_backup_session: FullBackupSessionId,
    /// Package/signing snapshot for transport-side policy and storage selection.
    pub package: &'a BackupTransportPackage,
    /// Raw API-34 full-backup flags.
    pub flags: BackupTransportFlags,
    /// Borrowed transport-pipe descriptor. Binder duplicates it; the caller retains it.
    pub socket: &'a ParcelFileDescriptor,
}

/// API-34 `checkFullBackupSize()` request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FullBackupSizeRequest {
    /// Active full-stream token.
    pub full_backup_session: FullBackupSessionId,
    /// Measured bytes reported by the BackupAgent preflight.
    pub size_bytes: i64,
}

/// API-34 `sendBackupData()` request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FullBackupDataRequest {
    /// Active full-stream token.
    pub full_backup_session: FullBackupSessionId,
    /// Exact number of bytes written into the transport pipe for this chunk.
    pub byte_count: i32,
}

fn lock<'a, T>(mutex: &'a Mutex<T>, what: &str) -> Result<MutexGuard<'a, T>, String> {
    mutex
        .lock()
        .map_err(|_| format!("Native Backup transport {what} lock poisoned"))
}

/// Package identity and signing facts sent when starting a transport restore session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupTransportPackage {
    /// Package name, or the reserved `@pm@` metadata sentinel.
    pub package_name: String,
    /// Installed package version supplied for transport restore selection.
    pub version_code: u64,
    /// Installed full UID, or system UID for the `PackageManager` metadata sentinel.
    pub uid: u32,
    /// Current signing certificates used by transport-side package matching.
    pub signer_certificates: Vec<Vec<u8>>,
}

impl BackupTransportPackage {
    /// Constructs the mandatory `PackageManager` metadata entry placed first in every restore list.
    pub fn package_manager_sentinel() -> Self {
        Self {
            package_name: PACKAGE_MANAGER_SENTINEL.to_owned(),
            version_code: 0,
            uid: 1_000,
            signer_certificates: Vec::new(),
        }
    }

    /// Constructs the API-34 key/value no-data end sentinel.
    ///
    /// Java creates a bare `PackageInfo` for this final `FLAG_DATA_NOT_CHANGED` transport call;
    /// it has no installed UID, version, or signer facts and must not be sent to Package/agent
    /// policy APIs.
    pub fn no_data_end_sentinel() -> Self {
        Self {
            package_name: NO_DATA_END_SENTINEL.to_owned(),
            version_code: 0,
            uid: 0,
            signer_certificates: Vec::new(),
        }
    }
}

/// One ordered result from the transport's `nextRestorePackage` operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BackupRestoreDescription {
    /// A package payload available in the current restore session.
    Package {
        /// Package name associated with the next payload.
        package_name: String,
        /// [`RESTORE_DATA_KEY_VALUE`] or [`RESTORE_DATA_FULL_STREAM`].
        data_type: i32,
    },
    /// Sentinel indicating that the transport restore queue is exhausted.
    NoMorePackages,
}

/// Exact connection-scoped Android 14 `IBackupTransport` Native client.
///
/// One implementation is bound to exactly one live D03 `TransportConnection` generation. It
/// must reject every backup token whose [`BackupPassId::connection_generation`] or
/// [`FullBackupSessionId::connection_generation`] differs from [`Self::connection_generation`],
/// and it must never reconnect, replay, or attach a token to another endpoint generation. Query
/// methods are carrier-free at the AIDL boundary but remain scoped to this same client lease.
///
/// The Integration-owned typed Binder adapter preserves API-34 asynchronous completion, status
/// codes, ordering, and `ParcelFileDescriptor` ownership without exposing Java carrier types or a
/// Java proxy at this boundary. Every method is mandatory: a connection that cannot supply this
/// complete facet fails closed instead of providing a partial backup implementation.
pub trait IBackupTransportNativeClient: Send + Sync + 'static {
    /// Returns the positive D03 connection generation represented by this client capability.
    fn connection_generation(&self) -> u64;

    /// Returns the live registration projection, including the optional monitor capability.
    fn registration(&self) -> Result<BackupTransportRegistration, String>;

    /// Returns both transport-provided scheduling delays from one live query cut.
    fn schedule(&self) -> Result<BackupTransportSchedule, String>;

    /// Returns the live restore catalog and current restore-set token.
    fn restore_catalog(&self) -> Result<BackupRestoreCatalog, String>;

    /// Returns transport eligibility and quota for the supplied package/mode pair.
    fn backup_policy(
        &self,
        request: BackupTransportPolicyRequest<'_>,
    ) -> Result<BackupTransportPolicy, String>;

    /// Runs API-34 `initializeDevice()` in the supplied backup pass.
    ///
    /// A successful initialization keeps the pass open for a matching key/value operation or
    /// `finish_backup_pass`; a non-OK status terminally rejects that pass at the endpoint.
    fn initialize_device(&self, request: InitializeDeviceRequest) -> Result<i32, String>;

    /// Runs API-34 key/value `performBackup()` in the supplied continuous backup pass.
    ///
    /// The caller owns the Java-task-specific `finishBackup()` decision: ordinary data finishes
    /// only on `TRANSPORT_OK`, while the no-data sentinel path has its distinct API-34 rule.
    fn start_key_value_backup(&self, request: KeyValueBackupRequest<'_>) -> Result<i32, String>;

    /// Runs API-34 `clearBackupData()` in the supplied continuous backup pass.
    fn clear_backup_package(&self, request: ClearBackupRequest<'_>) -> Result<i32, String>;

    /// Maps the supplied pass to the one API-34 `finishBackup()` terminal operation.
    ///
    /// The pass is terminal regardless of the returned status. A repeated, stale, cross-
    /// generation, or mismatched finish must fail rather than open a new pass.
    fn finish_backup_pass(&self, backup_pass: BackupPassId) -> Result<i32, String>;

    /// Runs API-34 `performFullBackup()` for the supplied distinct full-stream/pass pair.
    fn start_full_backup(&self, request: FullBackupRequest<'_>) -> Result<i32, String>;

    /// Runs API-34 `checkFullBackupSize()` for the active full stream.
    fn check_full_backup_size(&self, request: FullBackupSizeRequest) -> Result<i32, String>;

    /// Runs API-34 `sendBackupData()` for the active full stream.
    fn send_full_backup_data(&self, request: FullBackupDataRequest) -> Result<i32, String>;

    /// Maps API-34 `cancelFullBackup()` to the active full-stream/pass pair.
    ///
    /// Cancellation terminally consumes both IDs even if the transport reports a non-OK result;
    /// a late finish or stream operation must fail.
    fn cancel_full_backup(&self, full_backup_session: FullBackupSessionId) -> Result<i32, String>;

    /// Starts an ordered restore session for the supplied restore-set token and package snapshot.
    fn start_restore(
        &self,
        restore_set_token: u64,
        packages: &[BackupTransportPackage],
    ) -> Result<i32, String>;

    /// Returns the next package description, preserving transport order and end sentinel.
    fn next_restore_package(&self) -> Result<Option<BackupRestoreDescription>, String>;

    /// Writes the current key/value or metadata payload into the caller-owned descriptor.
    fn get_restore_data(&self, output: &ParcelFileDescriptor) -> Result<i32, String>;

    /// Writes the next full-stream chunk and returns its byte count or transport status.
    fn get_next_full_restore_data_chunk(
        &self,
        output: &ParcelFileDescriptor,
    ) -> Result<i32, String>;

    /// Aborts the active full-stream payload after cancellation or archive/agent failure.
    fn abort_full_restore(&self) -> Result<i32, String>;

    /// Finishes the current restore session after all terminal package processing.
    fn finish_restore(&self) -> Result<(), String>;
}

/// One-shot asynchronous result of binding an exact transport connection generation.
pub type BackupTransportConnectCallback =
    Box<dyn FnOnce(Result<Arc<dyn IBackupTransportNativeClient>, String>) + Send + 'static>;

/// Opaque, generation-bearing D03 service-binding lease used by one AOSP
/// `TransportConnection`.
///
/// Only the connector can construct a lease. The object retains the exact `ServiceConnection` and
/// `ActiveServices` generation needed to unbind it; neither Backup core nor a caller can recreate
/// an authority-bearing disconnect key from user/component strings. A dead lease remains unusable
/// and never reconnects to replay its stateful transport transaction.
pub trait BackupTransportConnectionLease: Send + Sync + 'static {
    /// Concrete Android user used for this service binding.
    fn user_id(&self) -> i32;
    /// Flattened transport service component bound by this lease.
    fn component(&self) -> String;
    /// Positive opaque generation uniquely identifying this connection lease.
    ///
    /// The generation must fit a positive signed AIDL long because the typed endpoint carrier
    /// includes it beside its Binder capability.
    fn generation(&self) -> u64;

    /// Starts or joins this generation's asynchronous bind. A successful return transfers the
    /// callback and guarantees one later invocation. An error means no callback was retained.
    fn connect_async(
        self: Arc<Self>,
        callback: BackupTransportConnectCallback,
    ) -> Result<(), String>;

    /// Releases this exact generation. It must not affect another connection for the same
    /// component/user.
    fn disconnect(&self) -> Result<(), String>;
}

/// Factory for independent AOSP `TransportConnectionManager` leases.
pub trait BackupTransportServiceConnector: Send + Sync + 'static {
    /// Allocates a lease whose positive generation is unique within this connector's shared D03
    /// `ActiveServices` route lifetime, including across Backup users and transport managers.
    fn create_connection(
        &self,
        user_id: i32,
        component: &str,
    ) -> Result<Arc<dyn BackupTransportConnectionLease>, String>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct TransportRegistration {
    component: String,
    transport_dir_name: String,
}

#[derive(Default)]
struct TransportManagerState {
    current_transport_name: Option<String>,
    registered: BTreeMap<String, TransportRegistration>,
}

/// Per-connection backup-pass/full-stream namespace.
///
/// The namespace deliberately has no release operation. API-34 pass/session IDs may be retained
/// by an endpoint until terminal completion, so recycling an ID would let a late callback or
/// stale Binder transaction target unrelated work. Once `i64::MAX` has been issued, the allocator
/// is permanently terminal and refuses every subsequent allocation.
struct ConnectionBackupIdAllocator {
    next: i64,
    terminal: bool,
}

impl ConnectionBackupIdAllocator {
    fn new() -> Self {
        Self {
            next: 1,
            terminal: false,
        }
    }

    fn allocate(&mut self) -> Result<i64, String> {
        if self.terminal {
            return Err(
                "Backup transport pass/full ID namespace is terminal after signed-long exhaustion"
                    .to_owned(),
            );
        }
        let value = self.next;
        if value <= 0 {
            self.terminal = true;
            return Err(
                "Backup transport pass/full ID namespace became non-positive and is terminal"
                    .to_owned(),
            );
        }
        if value == i64::MAX {
            // `i64::MAX` is valid on the wire. The allocator becomes terminal immediately after
            // issuing it rather than overflowing/reusing a value on the next request.
            self.terminal = true;
        } else {
            // The branch excludes `i64::MAX`, so this increment cannot overflow.
            self.next = value + 1;
        }
        Ok(value)
    }
}

/// One process-local AOSP `TransportConnection` lease.
pub struct NativeTransportConnection {
    user_id: i32,
    identity: RestoreTransportIdentity,
    transport_dir_name: String,
    lease: Arc<dyn BackupTransportConnectionLease>,
    submission_lock: Mutex<()>,
    backup_ids: Mutex<ConnectionBackupIdAllocator>,
    disposed: AtomicBool,
}

impl NativeTransportConnection {
    /// Returns the component and opaque generation transferred with restore work.
    pub fn identity(&self) -> &RestoreTransportIdentity {
        &self.identity
    }

    /// Returns the validated transport-owned subdirectory name for persistent transport state.
    pub fn transport_dir_name(&self) -> &str {
        &self.transport_dir_name
    }

    /// Allocates one positive, generation-bound API-34 `finishBackup()` pass ID.
    ///
    /// Pass and full-stream IDs share one connection-local signed-long namespace and are never
    /// reused. Allocation after disposal, or after signed-long exhaustion, fails closed.
    pub fn allocate_backup_pass(&self) -> Result<BackupPassId, String> {
        let _submission = lock(&self.submission_lock, "connection submission")?;
        let value = self.allocate_backup_identifier_locked()?;
        Ok(BackupPassId {
            connection_generation: self.identity.connection_generation,
            value,
        })
    }

    /// Allocates the full-stream ID nested in an already-issued pass from this same connection.
    ///
    /// This neither opens a transport pass nor performs a Binder transaction. The caller later
    /// submits both exact IDs together through [`IBackupTransportNativeClient::start_full_backup`]
    /// and the endpoint enforces the one active pair.
    pub fn allocate_full_backup_session(
        &self,
        backup_pass: BackupPassId,
    ) -> Result<FullBackupSessionId, String> {
        let _submission = lock(&self.submission_lock, "connection submission")?;
        self.validate_backup_pass_generation(backup_pass)?;
        let value = self.allocate_backup_identifier_locked()?;
        if value == backup_pass.value {
            // This cannot occur unless the namespace was corrupted. Fail closed rather than
            // allowing a full-stream identity to alias its pass identity.
            return Err("Backup transport full-session ID aliased its backup pass".to_owned());
        }
        Ok(FullBackupSessionId { backup_pass, value })
    }

    fn allocate_backup_identifier_locked(&self) -> Result<i64, String> {
        if self.disposed.load(Ordering::Acquire) {
            return Err(format!(
                "Backup transport connection {}#{} was disposed",
                self.identity.component, self.identity.connection_generation
            ));
        }
        lock(&self.backup_ids, "backup ID allocator")?.allocate()
    }

    fn validate_backup_pass_generation(&self, backup_pass: BackupPassId) -> Result<(), String> {
        if backup_pass.connection_generation != self.identity.connection_generation {
            return Err(format!(
                "Backup pass {} belongs to connection generation {}, not {}",
                backup_pass.value,
                backup_pass.connection_generation,
                self.identity.connection_generation
            ));
        }
        Ok(())
    }

    /// Asynchronous AOSP `TransportConnection.connectAsync()`. The adapter places the service
    /// callback on Backup's existing Handler; this method never blocks that Handler waiting for
    /// itself.
    pub fn connect_async(
        self: &Arc<Self>,
        callback: BackupTransportConnectCallback,
    ) -> Result<(), String> {
        let _submission = lock(&self.submission_lock, "connection submission")?;
        if self.disposed.load(Ordering::Acquire) {
            return Err(format!(
                "Backup transport connection {}#{} was disposed",
                self.identity.component, self.identity.connection_generation
            ));
        }
        let weak = Arc::downgrade(self);
        Arc::clone(&self.lease).connect_async(Box::new(move |result| {
            let Some(connection) = weak.upgrade() else {
                return;
            };
            if connection.disposed.load(Ordering::Acquire) {
                callback(Err(
                    "Backup transport was disposed while connecting".to_owned()
                ));
            } else {
                match result {
                    Ok(client)
                        if client.connection_generation()
                            == connection.identity.connection_generation => callback(Ok(client)),
                    Ok(client) => {
                        // A client whose claimed generation differs from this D03 lease cannot
                        // receive this connection's pass/session IDs. Terminally dispose the
                        // exact lease instead of retaining a capability that could be confused
                        // with a later bind.
                        if !connection.disposed.swap(true, Ordering::AcqRel) {
                            let _ = connection.lease.disconnect();
                        }
                        callback(Err(format!(
                            "Backup transport client generation {} did not match lease generation {}",
                            client.connection_generation(),
                            connection.identity.connection_generation
                        )));
                    }
                    Err(error) => callback(Err(error)),
                }
            }
        }))
    }

    /// Single process-local disposal of this connection's Binder/service resources.
    pub fn dispose(&self) -> Result<(), String> {
        let _submission = lock(&self.submission_lock, "connection submission")?;
        if self.disposed.swap(true, Ordering::AcqRel) {
            return Err(format!(
                "Backup transport connection {}#{} was disposed twice",
                self.identity.component, self.identity.connection_generation
            ));
        }
        self.lease.disconnect()
    }
}

/// Backup's registered/current transport authority for one user.
pub struct NativeTransportManager {
    user_id: i32,
    connector: Arc<dyn BackupTransportServiceConnector>,
    state: Mutex<TransportManagerState>,
}

impl NativeTransportManager {
    /// Creates an empty per-user registry backed by the D03 service connector.
    pub fn new(user_id: i32, connector: Arc<dyn BackupTransportServiceConnector>) -> Self {
        Self {
            user_id,
            connector,
            state: Mutex::new(TransportManagerState::default()),
        }
    }

    /// Registers a trusted transport name, service component, and state-directory identity.
    pub fn register_transport(
        &self,
        transport_name: String,
        component: String,
        transport_dir_name: String,
    ) -> Result<(), String> {
        validate_transport_name(&transport_name, "name")?;
        validate_transport_name(&component, "component")?;
        validate_transport_name(&transport_dir_name, "directory name")?;
        let mut state = lock(&self.state, "registry")?;
        match state.registered.entry(transport_name) {
            Entry::Occupied(entry) => Err(format!(
                "Backup transport {} was registered twice",
                entry.key()
            )),
            Entry::Vacant(entry) => {
                entry.insert(TransportRegistration {
                    component,
                    transport_dir_name,
                });
                Ok(())
            }
        }
    }

    /// Selects an already registered transport as this user's current transport.
    pub fn select_transport(&self, transport_name: &str) -> Result<(), String> {
        let mut state = lock(&self.state, "registry")?;
        if !state.registered.contains_key(transport_name) {
            return Err(format!(
                "Backup selected unregistered transport {transport_name}"
            ));
        }
        state.current_transport_name = Some(transport_name.to_owned());
        Ok(())
    }

    /// Removes a registration while retaining the selected name, matching API-34 behavior.
    pub fn unregister_transport(&self, transport_name: &str) -> Result<(), String> {
        let mut state = lock(&self.state, "registry")?;
        if state.registered.remove(transport_name).is_none() {
            return Err(format!(
                "Backup attempted to unregister unknown transport {transport_name}"
            ));
        }
        // AOSP retains the selected name; a subsequent getCurrentTransportClient() returns null
        // until that transport is registered again.
        Ok(())
    }

    /// AOSP `getCurrentTransportClient`: no selection is an error; a selected but currently
    /// unregistered transport produces `None`.
    pub fn get_current_transport_client(
        &self,
    ) -> Result<Option<Arc<NativeTransportConnection>>, String> {
        let state = lock(&self.state, "registry")?;
        let current = state
            .current_transport_name
            .as_ref()
            .ok_or_else(|| "No Backup transport selected".to_owned())?;
        let Some(registration) = state.registered.get(current).cloned() else {
            return Ok(None);
        };
        let lease = self
            .connector
            .create_connection(self.user_id, &registration.component)?;
        let generation = lease.generation();
        if lease.user_id() != self.user_id
            || lease.component() != registration.component
            || generation == 0
            || generation > i64::MAX as u64
        {
            let _ = lease.disconnect();
            return Err("Backup connector returned a mismatched transport lease".to_owned());
        }
        Ok(Some(Arc::new(NativeTransportConnection {
            user_id: self.user_id,
            identity: RestoreTransportIdentity {
                component: registration.component,
                connection_generation: generation,
            },
            transport_dir_name: registration.transport_dir_name,
            lease,
            submission_lock: Mutex::new(()),
            backup_ids: Mutex::new(ConnectionBackupIdAllocator::new()),
            disposed: AtomicBool::new(false),
        })))
    }

    /// Releases exactly the supplied same-user connection lease without affecting sibling leases.
    pub fn dispose_of_transport_client(
        &self,
        connection: &NativeTransportConnection,
    ) -> Result<(), String> {
        if connection.user_id != self.user_id {
            return Err(format!(
                "Backup user {} attempted to dispose user {} transport",
                self.user_id, connection.user_id
            ));
        }
        connection.dispose()
    }
}

fn validate_transport_name(value: &str, what: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 4_096 || value.as_bytes().contains(&0) {
        return Err(format!("Backup transport {what} is invalid"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering as AtomicOrdering};

    struct TestTransport {
        generation: u64,
    }

    impl IBackupTransportNativeClient for TestTransport {
        fn connection_generation(&self) -> u64 {
            self.generation
        }

        fn registration(&self) -> Result<BackupTransportRegistration, String> {
            Ok(BackupTransportRegistration {
                transport_name: "test".to_owned(),
                state_directory_name: "test".to_owned(),
                current_destination: "test".to_owned(),
                configuration_ui: None,
                data_management_ui: None,
                data_management_label: None,
                capabilities: BackupTransportCapabilities(0),
                monitor: None,
            })
        }

        fn schedule(&self) -> Result<BackupTransportSchedule, String> {
            Ok(BackupTransportSchedule {
                key_value_backup_delay_millis: 0,
                full_backup_delay_millis: 0,
            })
        }

        fn restore_catalog(&self) -> Result<BackupRestoreCatalog, String> {
            Ok(BackupRestoreCatalog {
                available_restore_sets: Vec::new(),
                current_restore_set_token: 0,
            })
        }

        fn backup_policy(
            &self,
            _request: BackupTransportPolicyRequest<'_>,
        ) -> Result<BackupTransportPolicy, String> {
            Ok(BackupTransportPolicy {
                eligible: true,
                quota_bytes: i64::MAX,
            })
        }

        fn initialize_device(&self, _request: InitializeDeviceRequest) -> Result<i32, String> {
            Ok(TRANSPORT_OK)
        }

        fn start_key_value_backup(
            &self,
            _request: KeyValueBackupRequest<'_>,
        ) -> Result<i32, String> {
            Ok(TRANSPORT_OK)
        }

        fn clear_backup_package(&self, _request: ClearBackupRequest<'_>) -> Result<i32, String> {
            Ok(TRANSPORT_OK)
        }

        fn finish_backup_pass(&self, _backup_pass: BackupPassId) -> Result<i32, String> {
            Ok(TRANSPORT_OK)
        }

        fn start_full_backup(&self, _request: FullBackupRequest<'_>) -> Result<i32, String> {
            Ok(TRANSPORT_OK)
        }

        fn check_full_backup_size(&self, _request: FullBackupSizeRequest) -> Result<i32, String> {
            Ok(TRANSPORT_OK)
        }

        fn send_full_backup_data(&self, _request: FullBackupDataRequest) -> Result<i32, String> {
            Ok(TRANSPORT_OK)
        }

        fn cancel_full_backup(
            &self,
            _full_backup_session: FullBackupSessionId,
        ) -> Result<i32, String> {
            Ok(TRANSPORT_OK)
        }

        fn start_restore(
            &self,
            _restore_set_token: u64,
            _packages: &[BackupTransportPackage],
        ) -> Result<i32, String> {
            Ok(TRANSPORT_OK)
        }

        fn next_restore_package(&self) -> Result<Option<BackupRestoreDescription>, String> {
            Ok(Some(BackupRestoreDescription::NoMorePackages))
        }

        fn get_restore_data(&self, _output: &ParcelFileDescriptor) -> Result<i32, String> {
            Ok(TRANSPORT_OK)
        }

        fn get_next_full_restore_data_chunk(
            &self,
            _output: &ParcelFileDescriptor,
        ) -> Result<i32, String> {
            Ok(0)
        }

        fn abort_full_restore(&self) -> Result<i32, String> {
            Ok(TRANSPORT_OK)
        }

        fn finish_restore(&self) -> Result<(), String> {
            Ok(())
        }
    }

    struct TestLease {
        user_id: i32,
        component: String,
        generation: u64,
        callback: Mutex<Option<BackupTransportConnectCallback>>,
        disconnects: AtomicUsize,
    }

    impl TestLease {
        fn complete(&self, result: Result<Arc<dyn IBackupTransportNativeClient>, String>) {
            if let Some(callback) = lock(&self.callback, "test callback").unwrap().take() {
                callback(result);
            }
        }
    }

    impl BackupTransportConnectionLease for TestLease {
        fn user_id(&self) -> i32 {
            self.user_id
        }

        fn component(&self) -> String {
            self.component.clone()
        }

        fn generation(&self) -> u64 {
            self.generation
        }

        fn connect_async(
            self: Arc<Self>,
            callback: BackupTransportConnectCallback,
        ) -> Result<(), String> {
            let mut slot = lock(&self.callback, "test callback")?;
            if slot.is_some() {
                return Err("test lease already connecting".to_owned());
            }
            *slot = Some(callback);
            Ok(())
        }

        fn disconnect(&self) -> Result<(), String> {
            self.disconnects.fetch_add(1, AtomicOrdering::Relaxed);
            Ok(())
        }
    }

    struct TestConnector {
        leases: Mutex<Vec<Arc<TestLease>>>,
        next_generation: AtomicU64,
    }

    impl Default for TestConnector {
        fn default() -> Self {
            Self {
                leases: Mutex::new(Vec::new()),
                next_generation: AtomicU64::new(1),
            }
        }
    }

    impl BackupTransportServiceConnector for TestConnector {
        fn create_connection(
            &self,
            user_id: i32,
            component: &str,
        ) -> Result<Arc<dyn BackupTransportConnectionLease>, String> {
            let generation = self
                .next_generation
                .fetch_add(1, AtomicOrdering::Relaxed)
                .max(1);
            let lease = Arc::new(TestLease {
                user_id,
                component: component.to_owned(),
                generation,
                callback: Mutex::new(None),
                disconnects: AtomicUsize::new(0),
            });
            lock(&self.leases, "test leases")?.push(Arc::clone(&lease));
            Ok(lease)
        }
    }

    fn selected_test_manager(
        user_id: i32,
        connector: Arc<TestConnector>,
    ) -> NativeTransportManager {
        let manager = NativeTransportManager::new(user_id, connector);
        manager
            .register_transport(
                "transport".to_owned(),
                "com.example/.Transport".to_owned(),
                "transport-state".to_owned(),
            )
            .unwrap();
        manager.select_transport("transport").unwrap();
        manager
    }

    #[test]
    fn package_manager_sentinel_is_first_class_transport_work() {
        let package = BackupTransportPackage::package_manager_sentinel();
        assert_eq!(package.package_name, "@pm@");
        assert_eq!(package.uid, 1_000);
    }

    #[test]
    fn same_component_connections_have_independent_opaque_leases() {
        let connector = Arc::new(TestConnector::default());
        let manager = selected_test_manager(10, Arc::clone(&connector));
        let first = manager.get_current_transport_client().unwrap().unwrap();
        let second = manager.get_current_transport_client().unwrap().unwrap();
        assert_ne!(first.identity(), second.identity());

        let leases = lock(&connector.leases, "test leases").unwrap();
        assert_eq!(leases.len(), 2);
        manager.dispose_of_transport_client(&first).unwrap();
        assert_eq!(leases[0].disconnects.load(AtomicOrdering::Relaxed), 1);
        assert_eq!(leases[1].disconnects.load(AtomicOrdering::Relaxed), 0);
        manager.dispose_of_transport_client(&second).unwrap();
        assert_eq!(leases[1].disconnects.load(AtomicOrdering::Relaxed), 1);
    }

    #[test]
    fn shared_connector_generations_do_not_collide_across_users() {
        let connector = Arc::new(TestConnector::default());
        let first_manager = selected_test_manager(10, Arc::clone(&connector));
        let second_manager = selected_test_manager(11, Arc::clone(&connector));
        let first = first_manager
            .get_current_transport_client()
            .unwrap()
            .unwrap();
        let second = second_manager
            .get_current_transport_client()
            .unwrap()
            .unwrap();
        assert_ne!(
            first.identity().connection_generation,
            second.identity().connection_generation
        );
    }

    #[test]
    fn disposed_connection_rejects_late_success_callback() {
        let connector = Arc::new(TestConnector::default());
        let manager = selected_test_manager(10, Arc::clone(&connector));
        let connection = manager.get_current_transport_client().unwrap().unwrap();
        let result = Arc::new(Mutex::new(None));
        let reported = Arc::clone(&result);
        connection
            .connect_async(Box::new(move |value| {
                *lock(&reported, "test result").unwrap() = Some(value.map(|_| ()));
            }))
            .unwrap();
        manager.dispose_of_transport_client(&connection).unwrap();
        let lease = Arc::clone(&lock(&connector.leases, "test leases").unwrap()[0]);
        lease.complete(Ok(Arc::new(TestTransport { generation: 1 })));
        assert_eq!(
            lock(&result, "test result").unwrap().as_ref(),
            Some(&Err(
                "Backup transport was disposed while connecting".to_owned()
            ))
        );
    }

    #[test]
    fn pass_and_full_ids_share_one_generation_bound_non_reusing_namespace() {
        let connector = Arc::new(TestConnector::default());
        let manager = selected_test_manager(10, connector);
        let connection = manager.get_current_transport_client().unwrap().unwrap();

        let pass = connection.allocate_backup_pass().unwrap();
        let full = connection.allocate_full_backup_session(pass).unwrap();
        let next_pass = connection.allocate_backup_pass().unwrap();

        assert_eq!(pass.value(), 1);
        assert_eq!(full.value(), 2);
        assert_eq!(next_pass.value(), 3);
        assert_eq!(
            pass.connection_generation(),
            connection.identity().connection_generation
        );
        assert_eq!(
            full.connection_generation(),
            connection.identity().connection_generation
        );
        assert_eq!(full.backup_pass(), pass);
    }

    #[test]
    fn id_allocator_terminally_fails_closed_after_signed_long_exhaustion_or_dispose() {
        let connector = Arc::new(TestConnector::default());
        let manager = selected_test_manager(10, connector);
        let connection = manager.get_current_transport_client().unwrap().unwrap();
        *lock(&connection.backup_ids, "test backup ID allocator").unwrap() =
            ConnectionBackupIdAllocator {
                next: i64::MAX,
                terminal: false,
            };

        assert_eq!(connection.allocate_backup_pass().unwrap().value(), i64::MAX);
        assert!(connection.allocate_backup_pass().is_err());
        manager.dispose_of_transport_client(&connection).unwrap();
        assert!(connection.allocate_backup_pass().is_err());
    }

    #[test]
    fn client_with_a_different_generation_is_terminally_rejected() {
        let connector = Arc::new(TestConnector::default());
        let manager = selected_test_manager(10, Arc::clone(&connector));
        let connection = manager.get_current_transport_client().unwrap().unwrap();
        let result = Arc::new(Mutex::new(None));
        let reported = Arc::clone(&result);
        connection
            .connect_async(Box::new(move |value| {
                *lock(&reported, "test result").unwrap() = Some(value.map(|_| ()));
            }))
            .unwrap();
        let lease = Arc::clone(&lock(&connector.leases, "test leases").unwrap()[0]);
        lease.complete(Ok(Arc::new(TestTransport { generation: 2 })));

        assert!(lock(&result, "test result")
            .unwrap()
            .as_ref()
            .unwrap()
            .is_err());
        assert_eq!(lease.disconnects.load(AtomicOrdering::Relaxed), 1);
        assert!(connection.allocate_backup_pass().is_err());
    }
}
