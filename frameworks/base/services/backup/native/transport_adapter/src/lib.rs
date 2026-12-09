// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 Backup transport Binder and `TransportConnection` adapter.
//!
//! A connection is one generation of one explicit `android.backup.TRANSPORT_HOST` service bind.
//! It is deliberately not a transport registry: Package/SystemConfig remain authoritative for
//! resolution, the privileged bit and the component allowlist, while Backup core owns the current
//! transport and its state directory.  All callbacks are placed on an injected existing Handler
//! executor and all service lifecycle work is routed through D03's one ActiveServices authority.

#[cfg(native_services_image)]
use native_framework::native_binder_process;

use binder::{
    BinderFeatures, DeathRecipient, IBinder, Interface, ParcelFileDescriptor, SpIBinder, Strong,
};
use native_activity_manager_service::{
    NativeSystemServiceActiveServicesRoute, NativeSystemServiceBindingCallbacks,
    NativeSystemServiceBindingRequest,
};
use native_async_task_executor::Executor;
use native_backup::{
    BackupPassId, BackupRestoreCatalog, BackupRestoreDescription, BackupTransportConnectCallback,
    BackupTransportConnectionLease, BackupTransportPackage, BackupTransportPolicy,
    BackupTransportPolicyRequest, BackupTransportRegistration, BackupTransportSchedule,
    BackupTransportServiceConnector, ClearBackupRequest, FullBackupDataRequest,
    FullBackupRequest, FullBackupSessionId, FullBackupSizeRequest, IBackupTransportNativeClient,
    InitializeDeviceRequest, KeyValueBackupFinishRule, KeyValueBackupRequest, TRANSPORT_ERROR,
    TRANSPORT_NOT_INITIALIZED, TRANSPORT_OK,
};
use native_binder_process::BinderCallingIdentity;
use native_intent::ComponentName;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::INativeBackupTransportConnectionCapability::{
    BnNativeBackupTransportConnectionCapability, INativeBackupTransportConnectionCapability,
};
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupTransportConnection::NativeBackupTransportConnection;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

mod wire;

/// Production decoder for the owner-specific Native Backup transport AIDL endpoint.
///
/// The connector installs this implementation for normal system-server wiring; tests or a
/// composition root may inject another [`GeneratedIBackupTransportWireFactory`] when they must
/// preserve the same typed Binder/death contract.
pub use wire::GeneratedNativeBackupTransportWireFactory;

/// API-34 action used to resolve one explicit privileged Backup transport host service.
pub const TRANSPORT_HOST_ACTION: &str = "android.backup.TRANSPORT_HOST";

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Binder identity issued by the adapter for one live D03 TransportConnection lease.
///
/// This marker deliberately has no callable API. Its Binder object is the capability the endpoint
/// may retain, compare, and link to death; its lifetime is held by the per-connection generated
/// wire until the adapter terminally retires that lease.
struct TransportConnectionCapability;

impl Interface for TransportConnectionCapability {}
impl INativeBackupTransportConnectionCapability for TransportConnectionCapability {}

fn signed_connection_generation(generation: u64) -> Result<i64, BackupTransportConnectError> {
    let generation = i64::try_from(generation).map_err(|_| {
        BackupTransportConnectError::InvalidRequest(
            "Backup transport connection generation does not fit signed AIDL long".to_owned(),
        )
    })?;
    if generation <= 0 {
        return Err(BackupTransportConnectError::InvalidRequest(
            "Backup transport connection generation must be positive".to_owned(),
        ));
    }
    Ok(generation)
}

fn transport_connection_carrier(
    generation: u64,
) -> Result<NativeBackupTransportConnection, BackupTransportConnectError> {
    let generation = signed_connection_generation(generation)?;
    let capability: Strong<dyn INativeBackupTransportConnectionCapability> =
        BnNativeBackupTransportConnectionCapability::new_binder(
            TransportConnectionCapability,
            BinderFeatures::default(),
        );
    Ok(NativeBackupTransportConnection {
        r#generation: generation,
        r#capability: Some(capability),
    })
}

/// Live Package/SystemConfig facts for one explicit transport host.
///
/// API 34 does not define `android.permission.BIND_BACKUP_TRANSPORT`.  Its actual trust check is
/// `TRANSPORT_HOST` resolution plus the SystemConfig component allowlist and
/// `PRIVATE_FLAG_PRIVILEGED`; this projection intentionally contains no invented permission bit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupTransportServiceFacts {
    /// Android user for which Package resolved the service.
    pub user_id: i32,
    /// Explicit service component returned by Package/SystemConfig.
    pub component: ComponentName,
    /// Resolved action, which must remain [`TRANSPORT_HOST_ACTION`].
    pub resolved_action: String,
    /// Whether SystemConfig allows this exact component to host a Backup transport.
    pub allowlisted_component: bool,
    /// Whether the owning package has API-34's privileged private flag.
    pub privileged_package: bool,
}

/// Package/SystemConfig-owned live lookup.  The adapter never retains or reconstructs its state.
pub trait BackupTransportServiceFactsSource: Send + Sync + 'static {
    /// Resolves the exact transport host for `user_id`, `component`, and `action`.
    ///
    /// `Ok(None)` means that Package did not resolve that exact service.  The adapter treats an
    /// error as a readiness failure and never recreates Package/SystemConfig authority locally.
    fn resolve_transport_host(
        &self,
        user_id: i32,
        component: &ComponentName,
        action: &str,
    ) -> Result<Option<BackupTransportServiceFacts>, String>;
}

/// DeviceConfig-owned live operation deadlines.  A missing or invalid value is a readiness error,
/// not permission to silently replace the platform configuration with an adapter-local value.
pub trait BackupTransportTimeoutsSource: Send + Sync + 'static {
    /// Returns the DeviceConfig deadline for status-callback transport operations.
    ///
    /// A failure prevents the operation rather than substituting an adapter-local timeout.
    fn callback_timeout(&self) -> Result<Duration, String>;

    /// Returns the DeviceConfig deadline for typed future-style transport results.
    ///
    /// A failure prevents the operation rather than substituting an adapter-local timeout.
    fn future_timeout(&self) -> Result<Duration, String>;
}

/// Failure while resolving, binding, or retaining one API-34 transport connection generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BackupTransportConnectError {
    /// The caller supplied an invalid generation, user, component, or binding input.
    InvalidRequest(String),
    /// Package did not resolve the requested explicit transport host.
    NotResolved,
    /// SystemConfig did not allowlist the resolved transport component.
    NotAllowlisted,
    /// The resolved transport package is not privileged.
    NotPrivileged,
    /// D03 ActiveServices rejected the exact generation's bind request.
    BindRejected,
    /// The injected Backup Handler exited before it could serialize a callback or loss event.
    HandlerExiting,
    /// The published Binder could not satisfy the typed Native transport contract.
    InvalidBinder(String),
    /// The service binding or transport Binder died; this generation cannot reconnect.
    BinderDied,
    /// The caller attempted to use a generation already made terminal.
    Unusable,
}

impl fmt::Display for BackupTransportConnectError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRequest(message) => formatter.write_str(message),
            Self::NotResolved => formatter.write_str("Backup transport host did not resolve"),
            Self::NotAllowlisted => {
                formatter.write_str("Backup transport component is not allowlisted")
            }
            Self::NotPrivileged => {
                formatter.write_str("Backup transport package is not privileged")
            }
            Self::BindRejected => formatter.write_str("Backup transport bind was rejected"),
            Self::HandlerExiting => formatter.write_str("Backup Handler is exiting"),
            Self::InvalidBinder(message) => {
                write!(formatter, "invalid IBackupTransport: {message}")
            }
            Self::BinderDied => formatter.write_str("Backup transport Binder died"),
            Self::Unusable => formatter.write_str("Backup transport connection is unusable"),
        }
    }
}

impl std::error::Error for BackupTransportConnectError {}

/// Immediate failure of a generated one-way `IBackupTransport` transaction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BackupTransportWireError {
    /// Binder returned `DEAD_OBJECT`; the connection must schedule its existing death path.
    DeadObject,
    /// A non-death generated Binder transaction failed with endpoint acceptance uncertain.
    Transaction(String),
    /// The typed AIDL parcel or endpoint descriptor could not be represented safely.
    InvalidParcelable(String),
    /// A local generated-wire state check rejected the operation before a Binder transaction.
    LocalState(String),
}

impl fmt::Display for BackupTransportWireError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DeadObject => formatter.write_str("IBackupTransport Binder is dead"),
            Self::Transaction(message) => {
                write!(formatter, "IBackupTransport transaction failed: {message}")
            }
            Self::InvalidParcelable(message) => {
                write!(
                    formatter,
                    "IBackupTransport parcel conversion failed: {message}"
                )
            }
            Self::LocalState(message) => {
                write!(
                    formatter,
                    "IBackupTransport local state rejected operation: {message}"
                )
            }
        }
    }
}

impl std::error::Error for BackupTransportWireError {}

impl BackupTransportWireError {
    fn leaves_endpoint_state_uncertain(&self) -> bool {
        matches!(self, Self::Transaction(_))
    }
}

/// Completion for an accepted typed operation whose API-34 result is an integer transport status.
///
/// The AIDL authority invokes it exactly once with the same operation ID; adapter cancellation or
/// timeout instead resolves the local waiting side without replaying the transaction.
pub type StatusCompletion = Arc<dyn Fn(i32) + Send + Sync + 'static>;

/// Keeps a caller-owned key/value pass alive precisely when API-34's matching Java task will
/// issue `finishBackup()`. The rule itself belongs to Backup core; this adapter only preserves
/// its resulting endpoint correlation.
fn key_value_keeps_pass_open(rule: KeyValueBackupFinishRule, status: i32) -> bool {
    match rule {
        KeyValueBackupFinishRule::OnTransportOk => status == TRANSPORT_OK,
        KeyValueBackupFinishRule::UnlessTransportErrorOrNotInitialized => {
            status != TRANSPORT_ERROR && status != TRANSPORT_NOT_INITIALIZED
        }
    }
}

/// Completion for an accepted `nextRestorePackage` result.
///
/// The result keeps malformed or unexpected typed callback payloads distinct from the valid
/// no-more-packages and package descriptions.
pub type RestoreDescriptionCompletion =
    Arc<dyn Fn(Result<Option<BackupRestoreDescription>, String>) + Send + Sync + 'static>;

/// Typed completion used by carrier-free, live transport queries.
pub type ResultCompletion<T> = Arc<dyn Fn(Result<T, String>) + Send + Sync + 'static>;

/// Completion for an accepted typed transport-registration query. Registration facts remain
/// transport-owned and are delivered once for the operation's current Binder generation.
pub type RegistrationCompletion = ResultCompletion<BackupTransportRegistration>;

/// Completion for an accepted typed transport scheduling query.
pub type ScheduleCompletion = ResultCompletion<BackupTransportSchedule>;

/// Completion for an accepted typed transport restore-catalog query.
pub type RestoreCatalogCompletion = ResultCompletion<BackupRestoreCatalog>;

/// Completion for an accepted typed transport package/mode policy query.
pub type PolicyCompletion = ResultCompletion<BackupTransportPolicy>;

/// Thin, owner-specific generated-AIDL surface used by the connection runtime.
///
/// Its production implementation wraps generated Rust for
/// `com.android.server.backup.nativetransport.INativeBackupTransport`. The hidden Java descriptor,
/// AndroidFuture, PackageInfo and Intent carriers are deliberately unsupported. For each `in
/// ParcelFileDescriptor`, generated Binder parceling transfers a duplicate to the transport; it
/// must not close the caller's borrowed descriptor, while the transport owns and closes its
/// received duplicate.
pub trait GeneratedIBackupTransportWire: Send + Sync + 'static {
    /// Enqueues the one-way terminal marker for this wire's already-issued connection carrier.
    ///
    /// This is strictly a D03 bind-lease retirement signal. It does not map to `finishBackup()`
    /// or `cancelFullBackup()`, and an endpoint must not create a new connection state when the
    /// carrier is unknown, stale, or already terminal.
    fn retire_transport_connection(&self) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `getRegistration` and delivers its one registration callback.
    ///
    /// The adapter calls this under cleared Binder calling identity; an immediate
    /// [`BackupTransportWireError::DeadObject`] makes the connection terminal.
    fn registration(
        &self,
        completion: RegistrationCompletion,
    ) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `getSchedule` and delivers both transport-owned retry delays.
    fn schedule(&self, completion: ScheduleCompletion) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `getRestoreCatalog` for this live transport generation.
    fn restore_catalog(
        &self,
        completion: RestoreCatalogCompletion,
    ) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `getBackupPolicy` for one package/mode pair.
    fn backup_policy(
        &self,
        package: &BackupTransportPackage,
        is_full_backup: bool,
        completion: PolicyCompletion,
    ) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `initializeDevice` for the supplied API-34 backup-pass token.
    ///
    /// A successful initialization remains in that pass until the Backup task either calls
    /// `finish_backup_pass` or joins its first key/value operation to the same token.
    fn initialize_device(
        &self,
        backup_pass_id: i64,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `startKeyValueBackup` for one caller-owned backup-pass token.
    ///
    /// `data` is borrowed: Binder transfers a duplicate to the transport, which owns and closes
    /// that duplicate on every terminal path while the caller retains this descriptor.
    fn start_key_value_backup(
        &self,
        backup_pass_id: i64,
        package: &BackupTransportPackage,
        flags: i32,
        data: &ParcelFileDescriptor,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `clearBackupPackage` for one caller-owned backup-pass token.
    fn clear_backup_package(
        &self,
        backup_pass_id: i64,
        package: &BackupTransportPackage,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `finishBackupPass`, the sole Native mapping of API-34
    /// `IBackupTransport.finishBackup()`.
    fn finish_backup_pass(
        &self,
        backup_pass_id: i64,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `startFullBackup` for one distinct backup-pass/full-stream pair.
    ///
    /// `backup_pass_id` is consumed later by `finish_backup_pass`; `full_backup_session_id` is
    /// used only by full-stream check/send/cancel operations. `socket` has the same
    /// borrowed/duplicated PFD ownership as the key/value descriptor.
    fn start_full_backup(
        &self,
        backup_pass_id: i64,
        full_backup_session_id: i64,
        package: &BackupTransportPackage,
        flags: i32,
        socket: &ParcelFileDescriptor,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `checkFullBackupSize` for the active full stream.
    fn check_full_backup_size(
        &self,
        full_backup_session_id: i64,
        size_bytes: i64,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `sendFullBackupData` for the active full stream.
    fn send_full_backup_data(
        &self,
        full_backup_session_id: i64,
        byte_count: i32,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `cancelFullBackup` for the active full stream.
    fn cancel_full_backup(
        &self,
        full_backup_session_id: i64,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `startRestoreSession` for one positive restore-set token and package
    /// projection.
    ///
    /// The generated implementation reserves a generation-scoped session ID, clears it if
    /// submission fails, and delivers the terminal status through `completion` exactly once.
    fn start_restore(
        &self,
        restore_set_token: u64,
        packages: &[BackupTransportPackage],
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `nextRestorePackage` for the active generation-scoped restore session.
    ///
    /// A valid callback produces either the explicit no-more-packages marker or a validated
    /// package description; an unexpected callback kind is terminal for this operation.
    fn next_restore_package(
        &self,
        completion: RestoreDescriptionCompletion,
    ) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `writeRestoreData` for the active restore session.
    ///
    /// `output` is borrowed: generated Binder parceling transfers a duplicate to the transport,
    /// which owns and closes that duplicate on every terminal path while the caller retains this
    /// descriptor.
    fn get_restore_data(
        &self,
        output: &ParcelFileDescriptor,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `writeNextFullRestoreChunk` for the active restore session.
    ///
    /// `output` has the same borrowed/duplicated PFD ownership as [`Self::get_restore_data`].
    fn get_next_full_restore_data_chunk(
        &self,
        output: &ParcelFileDescriptor,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `abortFullRestore` for the active generation-scoped restore session.
    ///
    /// The transport completes the accepted abort once; Binder death or cancellation never moves
    /// this operation to a replacement transport process.
    fn abort_full_restore(
        &self,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError>;

    /// Enqueues typed AIDL `finishRestoreSession` and consumes the active restore-session ID.
    ///
    /// The callback is awaited for API-34 ordering even though the Backup core exposes a void
    /// result after successful submission.
    fn finish_restore(&self, completion: StatusCompletion) -> Result<(), BackupTransportWireError>;
}

/// Decodes a published service Binder through an instance-owned Native `IBackupTransport` factory.
pub trait GeneratedIBackupTransportWireFactory: Send + Sync + 'static {
    /// Decodes `endpoint` through this factory instance into the typed Native transport proxy.
    ///
    /// The operation validates the owner-specific AIDL descriptor for this exact service binding;
    /// it does not create a static conversion, cache authority, or replace Binder death handling.
    ///
    /// `connection` is the adapter-issued Binder capability for this exact D03 bind lease. The
    /// factory must retain and attach it unchanged to every stateful backup and restore request.
    fn decode_binder(
        &self,
        endpoint: &SpIBinder,
        connection: NativeBackupTransportConnection,
    ) -> Result<Arc<dyn GeneratedIBackupTransportWire>, BackupTransportWireError>;
}

trait CancelPendingOperation: Send + Sync {
    fn cancel(&self);
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum PendingCompletionError {
    TimedOut,
    Cancelled,
    Failed(String),
}

impl fmt::Display for PendingCompletionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TimedOut => formatter.write_str("Backup transport operation timed out"),
            Self::Cancelled => formatter.write_str("Backup transport connection became unusable"),
            Self::Failed(error) => formatter.write_str(error),
        }
    }
}

struct PendingCompletion<T> {
    result: Mutex<Option<Result<T, PendingCompletionError>>>,
    ready: Condvar,
}

impl<T> PendingCompletion<T> {
    fn new() -> Self {
        Self {
            result: Mutex::new(None),
            ready: Condvar::new(),
        }
    }

    fn complete(&self, result: Result<T, String>) -> bool {
        self.resolve(result.map_err(PendingCompletionError::Failed))
    }

    fn resolve(&self, result: Result<T, PendingCompletionError>) -> bool {
        let mut slot = lock_unpoisoned(&self.result);
        if slot.is_some() {
            return false;
        }
        *slot = Some(result);
        self.ready.notify_all();
        true
    }

    fn wait(&self, timeout: Duration) -> Result<T, PendingCompletionError> {
        let deadline = Instant::now() + timeout;
        let mut slot = lock_unpoisoned(&self.result);
        loop {
            if let Some(result) = slot.take() {
                return result;
            }
            let now = Instant::now();
            if now >= deadline {
                *slot = Some(Err(PendingCompletionError::TimedOut));
                return Err(PendingCompletionError::TimedOut);
            }
            let remaining = deadline.saturating_duration_since(now);
            let (next, timed_out) = self
                .ready
                .wait_timeout(slot, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            slot = next;
            if timed_out.timed_out() && slot.is_none() {
                *slot = Some(Err(PendingCompletionError::TimedOut));
                return Err(PendingCompletionError::TimedOut);
            }
        }
    }
}

impl<T: Send> CancelPendingOperation for PendingCompletion<T> {
    fn cancel(&self) {
        self.resolve(Err(PendingCompletionError::Cancelled));
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BackupPassKind {
    Generic,
    Full { full_backup_session_id: i64 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BackupPassOperation {
    Idle,
    Initialize,
    KeyValue,
    Clear,
    StartFull,
    CheckFull,
    SendFull,
    Finish,
    CancelFull,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ActiveBackupPass {
    backup_pass_id: i64,
    connection_generation: u64,
    kind: BackupPassKind,
    in_flight: BackupPassOperation,
}

/// Client-side correlation state for one API-34 `finishBackup()` transaction.
///
/// The transport remains authoritative for its durable backup state. This narrowly mirrors the
/// caller-visible transaction only to preserve Binder arrival order and to reject an old,
/// repeated, cross-generation, or mismatched ID before it can be sent to a different transport
/// operation.
#[derive(Default)]
struct BackupPassState {
    active: Option<ActiveBackupPass>,
}

impl BackupPassState {
    fn validate_id(value: i64, what: &str) -> Result<(), String> {
        if value <= 0 {
            return Err(format!(
                "Native Backup transport {what} ID must be positive"
            ));
        }
        Ok(())
    }

    fn begin_generic(
        &mut self,
        connection_generation: u64,
        backup_pass_id: i64,
        operation: BackupPassOperation,
    ) -> Result<(), String> {
        Self::validate_id(backup_pass_id, "backup pass")?;
        match self.active.as_mut() {
            None => {
                self.active = Some(ActiveBackupPass {
                    backup_pass_id,
                    connection_generation,
                    kind: BackupPassKind::Generic,
                    in_flight: operation,
                });
                Ok(())
            }
            Some(active)
                if active.connection_generation == connection_generation
                    && active.backup_pass_id == backup_pass_id
                    && active.kind == BackupPassKind::Generic
                    && active.in_flight == BackupPassOperation::Idle =>
            {
                active.in_flight = operation;
                Ok(())
            }
            Some(active)
                if active.connection_generation == connection_generation
                    && active.backup_pass_id == backup_pass_id
                    && active.kind == BackupPassKind::Generic =>
            {
                Err(format!(
                    "Native Backup transport pass {backup_pass_id} has an in-flight {:?} operation",
                    active.in_flight
                ))
            }
            Some(active) => Err(format!(
                "Native Backup transport cannot begin pass {backup_pass_id} while pass {} is active",
                active.backup_pass_id
            )),
        }
    }

    fn complete_generic(
        &mut self,
        connection_generation: u64,
        backup_pass_id: i64,
        operation: BackupPassOperation,
        keep_open: bool,
    ) -> Result<(), String> {
        let Some(active) = self.active.as_mut() else {
            return Err("Native Backup transport lost its active backup pass".to_owned());
        };
        if active.connection_generation != connection_generation
            || active.backup_pass_id != backup_pass_id
            || active.kind != BackupPassKind::Generic
            || active.in_flight != operation
        {
            self.active = None;
            return Err(
                "Native Backup transport backup-pass completion did not match its start".to_owned(),
            );
        }
        if keep_open {
            // A generic pass may continue with the same ID. This is required for the API-34
            // KeyValueBackupTask initialization path, where initializeDevice() can precede the
            // first performBackup()/finishBackup() pair on the same connection.
            active.in_flight = BackupPassOperation::Idle;
            Ok(())
        } else {
            self.active = None;
            Ok(())
        }
    }

    fn begin_full(
        &mut self,
        connection_generation: u64,
        backup_pass_id: i64,
        full_backup_session_id: i64,
    ) -> Result<(), String> {
        Self::validate_id(backup_pass_id, "backup pass")?;
        Self::validate_id(full_backup_session_id, "full backup session")?;
        if backup_pass_id == full_backup_session_id {
            return Err(
                "Native Backup transport backup-pass and full-session IDs must be distinct"
                    .to_owned(),
            );
        }
        let Some(active) = self.active else {
            self.active = Some(ActiveBackupPass {
                backup_pass_id,
                connection_generation,
                kind: BackupPassKind::Full {
                    full_backup_session_id,
                },
                in_flight: BackupPassOperation::StartFull,
            });
            return Ok(());
        };
        Err(format!(
            "Native Backup transport cannot begin full pass {backup_pass_id} while pass {} is active",
            active.backup_pass_id
        ))
    }

    fn begin_full_step(
        &mut self,
        connection_generation: u64,
        full_backup_session_id: i64,
        operation: BackupPassOperation,
    ) -> Result<i64, String> {
        Self::validate_id(full_backup_session_id, "full backup session")?;
        let Some(active) = self.active.as_mut() else {
            return Err("Native Backup transport has no active full-backup pass".to_owned());
        };
        let BackupPassKind::Full {
            full_backup_session_id: active_session_id,
        } = active.kind
        else {
            return Err("Native Backup transport has no active full-backup session".to_owned());
        };
        if active.connection_generation != connection_generation
            || active_session_id != full_backup_session_id
        {
            return Err(
                "Native Backup transport full-backup session is stale or mismatched".to_owned(),
            );
        }
        if active.in_flight != BackupPassOperation::Idle {
            return Err(format!(
                "Native Backup transport full session {full_backup_session_id} has an in-flight {:?} operation",
                active.in_flight
            ));
        }
        active.in_flight = operation;
        Ok(active.backup_pass_id)
    }

    fn complete_full_step(
        &mut self,
        connection_generation: u64,
        backup_pass_id: i64,
        full_backup_session_id: i64,
        operation: BackupPassOperation,
    ) -> Result<(), String> {
        let Some(active) = self.active.as_mut() else {
            return Err("Native Backup transport lost its active full-backup pass".to_owned());
        };
        if active.connection_generation != connection_generation
            || active.backup_pass_id != backup_pass_id
            || active.kind
                != (BackupPassKind::Full {
                    full_backup_session_id,
                })
            || active.in_flight != operation
        {
            self.active = None;
            return Err(
                "Native Backup transport full-backup completion did not match its start".to_owned(),
            );
        }
        active.in_flight = BackupPassOperation::Idle;
        Ok(())
    }

    fn complete_full_start(
        &mut self,
        connection_generation: u64,
        backup_pass_id: i64,
        full_backup_session_id: i64,
        keep_open: bool,
    ) -> Result<(), String> {
        let Some(active) = self.active.as_mut() else {
            return Err("Native Backup transport lost its starting full-backup pass".to_owned());
        };
        if active.connection_generation != connection_generation
            || active.backup_pass_id != backup_pass_id
            || active.kind
                != (BackupPassKind::Full {
                    full_backup_session_id,
                })
            || active.in_flight != BackupPassOperation::StartFull
        {
            self.active = None;
            return Err(
                "Native Backup transport full-backup start completion did not match".to_owned(),
            );
        }
        if keep_open {
            active.in_flight = BackupPassOperation::Idle;
        } else {
            self.active = None;
        }
        Ok(())
    }

    fn begin_finish(
        &mut self,
        connection_generation: u64,
        backup_pass_id: i64,
    ) -> Result<(), String> {
        Self::validate_id(backup_pass_id, "backup pass")?;
        let Some(active) = self.active.as_mut() else {
            return Err("Native Backup transport has no backup pass to finish".to_owned());
        };
        if active.connection_generation != connection_generation
            || active.backup_pass_id != backup_pass_id
        {
            return Err("Native Backup transport backup-pass ID is stale or mismatched".to_owned());
        }
        if active.in_flight != BackupPassOperation::Idle {
            return Err(format!(
                "Native Backup transport pass {backup_pass_id} has an in-flight {:?} operation",
                active.in_flight
            ));
        }
        active.in_flight = BackupPassOperation::Finish;
        Ok(())
    }

    fn finish_terminal(
        &mut self,
        connection_generation: u64,
        backup_pass_id: i64,
    ) -> Result<(), String> {
        let Some(active) = self.active else {
            return Err("Native Backup transport lost its finishing backup pass".to_owned());
        };
        if active.connection_generation != connection_generation
            || active.backup_pass_id != backup_pass_id
            || active.in_flight != BackupPassOperation::Finish
        {
            self.active = None;
            return Err(
                "Native Backup transport finish completion did not match its start".to_owned(),
            );
        }
        self.active = None;
        Ok(())
    }

    fn cancel_terminal(
        &mut self,
        connection_generation: u64,
        backup_pass_id: i64,
        full_backup_session_id: i64,
    ) -> Result<(), String> {
        let Some(active) = self.active else {
            return Err("Native Backup transport lost its cancelling full-backup pass".to_owned());
        };
        if active.connection_generation != connection_generation
            || active.backup_pass_id != backup_pass_id
            || active.kind
                != (BackupPassKind::Full {
                    full_backup_session_id,
                })
            || active.in_flight != BackupPassOperation::CancelFull
        {
            self.active = None;
            return Err(
                "Native Backup transport cancel completion did not match its start".to_owned(),
            );
        }
        self.active = None;
        Ok(())
    }

    fn retire(&mut self) {
        self.active = None;
    }
}

struct TransportClientInner {
    wire: Arc<dyn GeneratedIBackupTransportWire>,
    timeouts: Arc<dyn BackupTransportTimeoutsSource>,
    unusable: AtomicBool,
    /// Serializes stateful one-way submissions and the terminal marker in endpoint arrival order.
    stateful_submission: Mutex<()>,
    /// Ensures the endpoint sees at most one terminal marker for this connection capability.
    terminal_sent: AtomicBool,
    connection_generation: u64,
    next_operation_id: AtomicU64,
    active: Mutex<BTreeMap<u64, Arc<dyn CancelPendingOperation>>>,
    backup_pass: Mutex<BackupPassState>,
    terminal_notifier: Arc<dyn Fn(BackupTransportConnectError) + Send + Sync>,
}

/// AOSP `BackupTransportClient` over the generated Native Binder proxy.
///
/// Each transaction clears its incoming Binder identity, retains one completion, and turns an
/// immediate `DEAD_OBJECT` into the owning connection's serialized death path.  Borrowed restore
/// PFDs remain owned by the caller while generated AIDL transfers a duplicate to the transport.
pub struct NativeBackupTransportBinderClient {
    inner: Arc<TransportClientInner>,
}

impl NativeBackupTransportBinderClient {
    fn new(
        wire: Arc<dyn GeneratedIBackupTransportWire>,
        timeouts: Arc<dyn BackupTransportTimeoutsSource>,
        connection_generation: u64,
        terminal_notifier: Arc<dyn Fn(BackupTransportConnectError) + Send + Sync>,
    ) -> Arc<Self> {
        Arc::new(Self {
            inner: Arc::new(TransportClientInner {
                wire,
                timeouts,
                unusable: AtomicBool::new(false),
                stateful_submission: Mutex::new(()),
                terminal_sent: AtomicBool::new(false),
                connection_generation,
                next_operation_id: AtomicU64::new(1),
                active: Mutex::new(BTreeMap::new()),
                backup_pass: Mutex::new(BackupPassState::default()),
                terminal_notifier,
            }),
        })
    }

    fn allocate<T: Send + 'static>(&self) -> Result<(u64, Arc<PendingCompletion<T>>), String> {
        if self.inner.unusable.load(Ordering::Acquire) {
            return Err("Backup transport connection is unusable".to_owned());
        }
        let operation_id = self.inner.next_operation_id.fetch_add(1, Ordering::Relaxed);
        if operation_id == 0 {
            self.terminally_fail_connection();
            return Err("Backup transport operation ID exhausted".to_owned());
        }
        let completion = Arc::new(PendingCompletion::new());
        lock_unpoisoned(&self.inner.active).insert(
            operation_id,
            Arc::clone(&completion) as Arc<dyn CancelPendingOperation>,
        );
        if self.inner.unusable.load(Ordering::Acquire) {
            self.remove(operation_id);
            completion.cancel();
        }
        Ok((operation_id, completion))
    }

    fn remove(&self, operation_id: u64) {
        lock_unpoisoned(&self.inner.active).remove(&operation_id);
    }

    fn submit_failed(&self, operation_id: u64, error: &BackupTransportWireError) {
        self.remove(operation_id);
        if matches!(error, BackupTransportWireError::DeadObject) && self.mark_unusable() {
            (self.inner.terminal_notifier)(BackupTransportConnectError::BinderDied);
        }
    }

    fn submit_stateful(
        &self,
        submit: impl FnOnce() -> Result<(), BackupTransportWireError>,
    ) -> Result<(), BackupTransportWireError> {
        let _submission = lock_unpoisoned(&self.inner.stateful_submission);
        if self.inner.unusable.load(Ordering::Acquire) {
            return Err(BackupTransportWireError::Transaction(
                "Backup transport connection is unusable".to_owned(),
            ));
        }
        let _identity = BinderCallingIdentity::clear();
        submit()
    }

    fn stateful_callback_timeout(&self) -> Result<Duration, String> {
        match self.inner.timeouts.callback_timeout() {
            Ok(timeout) => Ok(timeout),
            Err(error) => {
                self.terminally_fail_connection();
                Err(error)
            }
        }
    }

    fn stateful_future_timeout(&self) -> Result<Duration, String> {
        match self.inner.timeouts.future_timeout() {
            Ok(timeout) => Ok(timeout),
            Err(error) => {
                self.terminally_fail_connection();
                Err(error)
            }
        }
    }

    fn handle_submit_failure(&self, operation_id: u64, error: &BackupTransportWireError) {
        self.submit_failed(operation_id, error);
        if error.leaves_endpoint_state_uncertain() {
            // A one-way transaction that did not report DEAD_OBJECT has an uncertain endpoint
            // acceptance state. Retire the explicit carrier before the existing Handler path
            // unbinds this generation instead of allowing a later call to guess its state.
            self.terminally_fail_connection();
        }
    }

    fn handle_wait_failure(&self, error: &PendingCompletionError) {
        if !matches!(error, PendingCompletionError::Cancelled) {
            // Timeouts and malformed/failed typed callbacks leave endpoint progress uncertain.
            // Cancellation is already caused by an existing death/dispose/terminal path and must
            // not issue a second marker.
            self.terminally_fail_connection();
        }
    }

    fn stateful_status_call(
        &self,
        submit: impl FnOnce(StatusCompletion) -> Result<(), BackupTransportWireError>,
    ) -> Result<i32, String> {
        let timeout = self.stateful_callback_timeout()?;
        let (operation_id, completion) = self.allocate::<i32>()?;
        let callback_completion = Arc::clone(&completion);
        let callback: StatusCompletion = Arc::new(move |status| {
            callback_completion.complete(Ok(status));
        });
        if let Err(error) = self.submit_stateful(|| submit(callback)) {
            self.handle_submit_failure(operation_id, &error);
            return Err(error.to_string());
        }
        let result = completion.wait(timeout);
        self.remove(operation_id);
        // TransportStatusCallback folds timeout/cancellation to TRANSPORT_ERROR.
        match result {
            Ok(status) => Ok(status),
            Err(error) => {
                self.handle_wait_failure(&error);
                Ok(TRANSPORT_ERROR)
            }
        }
    }

    /// Like [`Self::stateful_status_call`], but preserves timeout/cancellation/transaction
    /// failure for the stateful backup-pass machine. Folding such a failure into a status would
    /// permit a late callback to revive or finish an operation whose endpoint state is no longer
    /// knowable.
    fn backup_status_call(
        &self,
        submit: impl FnOnce(StatusCompletion) -> Result<(), BackupTransportWireError>,
    ) -> Result<i32, String> {
        let timeout = self.stateful_callback_timeout()?;
        let (operation_id, completion) = self.allocate::<i32>()?;
        let callback_completion = Arc::clone(&completion);
        let callback: StatusCompletion = Arc::new(move |status| {
            callback_completion.complete(Ok(status));
        });
        if let Err(error) = self.submit_stateful(|| submit(callback)) {
            self.handle_submit_failure(operation_id, &error);
            return Err(error.to_string());
        }
        let result = completion.wait(timeout);
        self.remove(operation_id);
        match result {
            Ok(status) => Ok(status),
            Err(error) => {
                self.handle_wait_failure(&error);
                Err(error.to_string())
            }
        }
    }

    /// Runs one carrier-free, live transport query under cleared Binder identity.
    ///
    /// Queries do not participate in pass arrival order, but they are still bound to this client
    /// lease: a callback failure, timeout, or immediate uncertain transaction retires the same
    /// connection rather than allowing a result to be reused after reconnect.
    fn future_call<T: Send + 'static>(
        &self,
        submit: impl FnOnce(ResultCompletion<T>) -> Result<(), BackupTransportWireError>,
    ) -> Result<T, String> {
        let timeout = self.stateful_future_timeout()?;
        let (operation_id, completion) = self.allocate::<T>()?;
        let callback_completion = Arc::clone(&completion);
        let callback: ResultCompletion<T> = Arc::new(move |result| {
            callback_completion.complete(result);
        });
        let submitted = {
            let _identity = BinderCallingIdentity::clear();
            submit(callback)
        };
        if let Err(error) = submitted {
            self.handle_submit_failure(operation_id, &error);
            return Err(error.to_string());
        }
        let result = completion.wait(timeout);
        self.remove(operation_id);
        match result {
            Ok(result) => Ok(result),
            Err(error) => {
                self.handle_wait_failure(&error);
                Err(error.to_string())
            }
        }
    }

    fn registration_call(&self) -> Result<BackupTransportRegistration, String> {
        self.future_call(|completion| self.inner.wire.registration(completion))
    }

    fn schedule_call(&self) -> Result<BackupTransportSchedule, String> {
        self.future_call(|completion| self.inner.wire.schedule(completion))
    }

    fn restore_catalog_call(&self) -> Result<BackupRestoreCatalog, String> {
        self.future_call(|completion| self.inner.wire.restore_catalog(completion))
    }

    fn backup_policy_call(
        &self,
        package: &BackupTransportPackage,
        is_full_backup: bool,
    ) -> Result<BackupTransportPolicy, String> {
        self.future_call(|completion| {
            self.inner
                .wire
                .backup_policy(package, is_full_backup, completion)
        })
    }

    /// Returns the exact Binder connection generation to which every pass/session accepted by
    /// this client is bound.
    fn connection_generation(&self) -> u64 {
        self.inner.connection_generation
    }

    fn validate_backup_pass(&self, backup_pass: BackupPassId) -> Result<i64, String> {
        let generation = self.connection_generation();
        if backup_pass.connection_generation() != generation {
            return Err(format!(
                "Native Backup transport pass belongs to connection generation {}, not {generation}",
                backup_pass.connection_generation()
            ));
        }
        let value = backup_pass.value();
        if value <= 0 {
            return Err("Native Backup transport backup-pass ID must be positive".to_owned());
        }
        Ok(value)
    }

    fn validate_full_backup_session(
        &self,
        full_backup_session: FullBackupSessionId,
    ) -> Result<(i64, i64), String> {
        let backup_pass = full_backup_session.backup_pass();
        let backup_pass_id = self.validate_backup_pass(backup_pass)?;
        let generation = self.connection_generation();
        if full_backup_session.connection_generation() != generation {
            return Err(format!(
                "Native Backup transport full session belongs to connection generation {}, not {generation}",
                full_backup_session.connection_generation()
            ));
        }
        let full_backup_session_id = full_backup_session.value();
        if full_backup_session_id <= 0 {
            return Err(
                "Native Backup transport full-backup session ID must be positive".to_owned(),
            );
        }
        if full_backup_session_id == backup_pass_id {
            return Err(
                "Native Backup transport backup-pass and full-session IDs must be distinct"
                    .to_owned(),
            );
        }
        Ok((backup_pass_id, full_backup_session_id))
    }

    /// Starts API-34 `initializeDevice()` within one caller-owned backup pass.
    ///
    /// A successful result keeps the pass open for the matching `finish_backup_pass`, or for the
    /// first key/value operation that belongs to the same pass. Any non-OK status closes the
    /// local correlation because API-34's initialization task does not call finish in that case.
    fn initialize_device_raw(&self, backup_pass_id: i64) -> Result<i32, String> {
        let generation = self.connection_generation();
        lock_unpoisoned(&self.inner.backup_pass).begin_generic(
            generation,
            backup_pass_id,
            BackupPassOperation::Initialize,
        )?;
        let result = self.backup_status_call(|completion| {
            self.inner
                .wire
                .initialize_device(backup_pass_id, completion)
        });
        match result {
            Ok(status) => {
                let completion = lock_unpoisoned(&self.inner.backup_pass).complete_generic(
                    generation,
                    backup_pass_id,
                    BackupPassOperation::Initialize,
                    status == TRANSPORT_OK,
                );
                if let Err(error) = completion {
                    self.retire_backup_pass_after_mismatch();
                    return Err(error);
                }
                Ok(status)
            }
            Err(error) => {
                self.retire_backup_pass_after_mismatch();
                Err(error)
            }
        }
    }

    /// Starts API-34 `performBackup()` within one caller-owned backup pass.
    ///
    /// `finish_rule` is selected by the real Backup task call site. The adapter does not infer it
    /// from a raw status because API-34's normal and no-data key/value paths intentionally differ.
    fn start_key_value_backup_raw(
        &self,
        backup_pass_id: i64,
        package: &BackupTransportPackage,
        flags: i32,
        data: &ParcelFileDescriptor,
        finish_rule: KeyValueBackupFinishRule,
    ) -> Result<i32, String> {
        let generation = self.connection_generation();
        lock_unpoisoned(&self.inner.backup_pass).begin_generic(
            generation,
            backup_pass_id,
            BackupPassOperation::KeyValue,
        )?;
        let result = self.backup_status_call(|completion| {
            self.inner
                .wire
                .start_key_value_backup(backup_pass_id, package, flags, data, completion)
        });
        match result {
            Ok(status) => {
                let completion = lock_unpoisoned(&self.inner.backup_pass).complete_generic(
                    generation,
                    backup_pass_id,
                    BackupPassOperation::KeyValue,
                    key_value_keeps_pass_open(finish_rule, status),
                );
                if let Err(error) = completion {
                    self.retire_backup_pass_after_mismatch();
                    return Err(error);
                }
                Ok(status)
            }
            Err(error) => {
                self.retire_backup_pass_after_mismatch();
                Err(error)
            }
        }
    }

    /// Starts API-34 `clearBackupData()` within one caller-owned backup pass.
    ///
    /// `PerformClearTask` calls `finishBackup()` in its finally block for every completed status,
    /// so a callback status never retires the pass here.
    fn clear_backup_package_raw(
        &self,
        backup_pass_id: i64,
        package: &BackupTransportPackage,
    ) -> Result<i32, String> {
        let generation = self.connection_generation();
        lock_unpoisoned(&self.inner.backup_pass).begin_generic(
            generation,
            backup_pass_id,
            BackupPassOperation::Clear,
        )?;
        let result = self.backup_status_call(|completion| {
            self.inner
                .wire
                .clear_backup_package(backup_pass_id, package, completion)
        });
        match result {
            Ok(status) => {
                let completion = lock_unpoisoned(&self.inner.backup_pass).complete_generic(
                    generation,
                    backup_pass_id,
                    BackupPassOperation::Clear,
                    true,
                );
                if let Err(error) = completion {
                    self.retire_backup_pass_after_mismatch();
                    return Err(error);
                }
                Ok(status)
            }
            Err(error) => {
                self.retire_backup_pass_after_mismatch();
                Err(error)
            }
        }
    }

    /// Starts API-34 `performFullBackup()` with distinct pass and stream identities.
    fn start_full_backup_raw(
        &self,
        backup_pass_id: i64,
        full_backup_session_id: i64,
        package: &BackupTransportPackage,
        flags: i32,
        socket: &ParcelFileDescriptor,
    ) -> Result<i32, String> {
        let generation = self.connection_generation();
        lock_unpoisoned(&self.inner.backup_pass).begin_full(
            generation,
            backup_pass_id,
            full_backup_session_id,
        )?;
        let result = self.backup_status_call(|completion| {
            self.inner.wire.start_full_backup(
                backup_pass_id,
                full_backup_session_id,
                package,
                flags,
                socket,
                completion,
            )
        });
        match result {
            Ok(status) => {
                let completion = lock_unpoisoned(&self.inner.backup_pass).complete_full_start(
                    generation,
                    backup_pass_id,
                    full_backup_session_id,
                    status == TRANSPORT_OK,
                );
                if let Err(error) = completion {
                    self.retire_backup_pass_after_mismatch();
                    return Err(error);
                }
                Ok(status)
            }
            Err(error) => {
                self.retire_backup_pass_after_mismatch();
                Err(error)
            }
        }
    }

    /// Runs API-34 `checkFullBackupSize()` on the sole active full stream.
    fn check_full_backup_size_raw(
        &self,
        full_backup_session_id: i64,
        size_bytes: i64,
    ) -> Result<i32, String> {
        self.full_status_step(
            full_backup_session_id,
            BackupPassOperation::CheckFull,
            |completion| {
                self.inner.wire.check_full_backup_size(
                    full_backup_session_id,
                    size_bytes,
                    completion,
                )
            },
        )
    }

    /// Runs API-34 `sendBackupData()` on the sole active full stream.
    fn send_full_backup_data_raw(
        &self,
        full_backup_session_id: i64,
        byte_count: i32,
    ) -> Result<i32, String> {
        self.full_status_step(
            full_backup_session_id,
            BackupPassOperation::SendFull,
            |completion| {
                self.inner.wire.send_full_backup_data(
                    full_backup_session_id,
                    byte_count,
                    completion,
                )
            },
        )
    }

    /// Maps API-34 `finishBackup()` to the active pass identified by `backup_pass_id`.
    ///
    /// The pass is terminal regardless of the returned status: Java makes one finish attempt and
    /// must never retry the same pass ID.
    fn finish_backup_pass_raw(&self, backup_pass_id: i64) -> Result<i32, String> {
        let generation = self.connection_generation();
        lock_unpoisoned(&self.inner.backup_pass).begin_finish(generation, backup_pass_id)?;
        let result = self.backup_status_call(|completion| {
            self.inner
                .wire
                .finish_backup_pass(backup_pass_id, completion)
        });
        if let Err(error) = &result {
            lock_unpoisoned(&self.inner.backup_pass).retire();
            self.terminally_fail_connection();
            return Err(error.clone());
        }
        let terminal =
            lock_unpoisoned(&self.inner.backup_pass).finish_terminal(generation, backup_pass_id);
        if let Err(error) = terminal {
            self.retire_backup_pass_after_mismatch();
            return Err(error);
        }
        // `result` is known to be Ok after the early-return above.
        result
    }

    /// Maps API-34 `cancelFullBackup()` to the active full session.
    ///
    /// Cancellation consumes both the full-stream and its associated backup pass. A successful
    /// cancel is void in Java; a non-OK typed callback is returned for diagnostics but the client
    /// becomes unusable so no potentially retained stream state can receive a later operation.
    fn cancel_full_backup_raw(&self, full_backup_session_id: i64) -> Result<i32, String> {
        let generation = self.connection_generation();
        let backup_pass_id = lock_unpoisoned(&self.inner.backup_pass).begin_full_step(
            generation,
            full_backup_session_id,
            BackupPassOperation::CancelFull,
        )?;
        let result = self.backup_status_call(|completion| {
            self.inner
                .wire
                .cancel_full_backup(full_backup_session_id, completion)
        });
        if let Err(error) = &result {
            lock_unpoisoned(&self.inner.backup_pass).retire();
            self.terminally_fail_connection();
            return Err(error.clone());
        }
        let terminal = lock_unpoisoned(&self.inner.backup_pass).cancel_terminal(
            generation,
            backup_pass_id,
            full_backup_session_id,
        );
        if let Err(error) = terminal {
            self.retire_backup_pass_after_mismatch();
            return Err(error);
        }
        // `result` is known to be Ok after the early-return above.
        if let Ok(status) = &result {
            if *status != TRANSPORT_OK {
                self.terminally_fail_connection();
            }
        }
        result
    }

    fn full_status_step(
        &self,
        full_backup_session_id: i64,
        operation: BackupPassOperation,
        submit: impl FnOnce(StatusCompletion) -> Result<(), BackupTransportWireError>,
    ) -> Result<i32, String> {
        let generation = self.connection_generation();
        let backup_pass_id = lock_unpoisoned(&self.inner.backup_pass).begin_full_step(
            generation,
            full_backup_session_id,
            operation,
        )?;
        let result = self.backup_status_call(submit);
        match result {
            Ok(status) => {
                let completion = lock_unpoisoned(&self.inner.backup_pass).complete_full_step(
                    generation,
                    backup_pass_id,
                    full_backup_session_id,
                    operation,
                );
                if let Err(error) = completion {
                    self.retire_backup_pass_after_mismatch();
                    return Err(error);
                }
                Ok(status)
            }
            Err(error) => {
                self.retire_backup_pass_after_mismatch();
                Err(error)
            }
        }
    }

    fn mark_unusable(&self) -> bool {
        if self.inner.unusable.swap(true, Ordering::AcqRel) {
            return false;
        }
        let active = std::mem::take(&mut *lock_unpoisoned(&self.inner.active));
        for operation in active.into_values() {
            operation.cancel();
        }
        lock_unpoisoned(&self.inner.backup_pass).retire();
        true
    }

    fn send_terminal_retirement(&self) -> Option<BackupTransportConnectError> {
        if !claim_terminal_retirement(&self.inner.terminal_sent) {
            return None;
        }
        let _submission = lock_unpoisoned(&self.inner.stateful_submission);
        let _identity = BinderCallingIdentity::clear();
        match self.inner.wire.retire_transport_connection() {
            Err(BackupTransportWireError::DeadObject) => {
                // Do not invent another endpoint terminal mechanism after a dead Binder. Route
                // this through the same D03/Handler death transition as linkToDeath.
                Some(BackupTransportConnectError::BinderDied)
            }
            Ok(()) | Err(_) => None,
        }
    }

    fn terminally_fail_connection(&self) {
        if self.mark_unusable() {
            let error = self
                .send_terminal_retirement()
                .unwrap_or(BackupTransportConnectError::Unusable);
            (self.inner.terminal_notifier)(error);
        }
    }

    fn retire_backup_pass_after_mismatch(&self) {
        lock_unpoisoned(&self.inner.backup_pass).retire();
        self.terminally_fail_connection();
    }

    fn become_unusable(&self) {
        self.mark_unusable();
    }

    fn dispose(&self) {
        if self.mark_unusable() {
            // Disposal has no completion callback to notify, but the endpoint must receive the
            // same explicit terminal identity before D03 releases its binding.
            let _ = self.send_terminal_retirement();
        }
    }
}

fn claim_terminal_retirement(terminal_sent: &AtomicBool) -> bool {
    !terminal_sent.swap(true, Ordering::AcqRel)
}

impl IBackupTransportNativeClient for NativeBackupTransportBinderClient {
    fn connection_generation(&self) -> u64 {
        NativeBackupTransportBinderClient::connection_generation(self)
    }

    fn registration(&self) -> Result<BackupTransportRegistration, String> {
        self.registration_call()
    }

    fn schedule(&self) -> Result<BackupTransportSchedule, String> {
        self.schedule_call()
    }

    fn restore_catalog(&self) -> Result<BackupRestoreCatalog, String> {
        self.restore_catalog_call()
    }

    fn backup_policy(
        &self,
        request: BackupTransportPolicyRequest<'_>,
    ) -> Result<BackupTransportPolicy, String> {
        self.backup_policy_call(request.package, request.is_full_backup)
    }

    fn initialize_device(&self, request: InitializeDeviceRequest) -> Result<i32, String> {
        let backup_pass_id = self.validate_backup_pass(request.backup_pass)?;
        self.initialize_device_raw(backup_pass_id)
    }

    fn start_key_value_backup(&self, request: KeyValueBackupRequest<'_>) -> Result<i32, String> {
        let backup_pass_id = self.validate_backup_pass(request.backup_pass)?;
        self.start_key_value_backup_raw(
            backup_pass_id,
            request.package,
            request.flags.0,
            request.data,
            request.finish_rule,
        )
    }

    fn clear_backup_package(&self, request: ClearBackupRequest<'_>) -> Result<i32, String> {
        let backup_pass_id = self.validate_backup_pass(request.backup_pass)?;
        self.clear_backup_package_raw(backup_pass_id, request.package)
    }

    fn finish_backup_pass(&self, backup_pass: BackupPassId) -> Result<i32, String> {
        let backup_pass_id = self.validate_backup_pass(backup_pass)?;
        self.finish_backup_pass_raw(backup_pass_id)
    }

    fn start_full_backup(&self, request: FullBackupRequest<'_>) -> Result<i32, String> {
        let (backup_pass_id, full_backup_session_id) =
            self.validate_full_backup_session(request.full_backup_session)?;
        self.start_full_backup_raw(
            backup_pass_id,
            full_backup_session_id,
            request.package,
            request.flags.0,
            request.socket,
        )
    }

    fn check_full_backup_size(&self, request: FullBackupSizeRequest) -> Result<i32, String> {
        let (_, full_backup_session_id) =
            self.validate_full_backup_session(request.full_backup_session)?;
        if request.size_bytes < 0 {
            return Err("Native Backup transport full-backup size must be nonnegative".to_owned());
        }
        self.check_full_backup_size_raw(full_backup_session_id, request.size_bytes)
    }

    fn send_full_backup_data(&self, request: FullBackupDataRequest) -> Result<i32, String> {
        let (_, full_backup_session_id) =
            self.validate_full_backup_session(request.full_backup_session)?;
        if request.byte_count <= 0 {
            return Err(
                "Native Backup transport full-backup byte count must be positive".to_owned(),
            );
        }
        self.send_full_backup_data_raw(full_backup_session_id, request.byte_count)
    }

    fn cancel_full_backup(&self, full_backup_session: FullBackupSessionId) -> Result<i32, String> {
        let (_, full_backup_session_id) = self.validate_full_backup_session(full_backup_session)?;
        self.cancel_full_backup_raw(full_backup_session_id)
    }

    fn start_restore(
        &self,
        restore_set_token: u64,
        packages: &[BackupTransportPackage],
    ) -> Result<i32, String> {
        self.stateful_status_call(|completion| {
            self.inner
                .wire
                .start_restore(restore_set_token, packages, completion)
        })
    }

    fn next_restore_package(&self) -> Result<Option<BackupRestoreDescription>, String> {
        let timeout = self.stateful_future_timeout()?;
        let (operation_id, completion) = self.allocate::<Option<BackupRestoreDescription>>()?;
        let callback_completion = Arc::clone(&completion);
        let callback: RestoreDescriptionCompletion = Arc::new(move |result| {
            callback_completion.complete(result);
        });
        if let Err(error) = self.submit_stateful(|| self.inner.wire.next_restore_package(callback))
        {
            self.handle_submit_failure(operation_id, &error);
            return Err(error.to_string());
        }
        let result = completion.wait(timeout);
        self.remove(operation_id);
        match result {
            Ok(description) => Ok(description),
            Err(error) => {
                self.handle_wait_failure(&error);
                Err(error.to_string())
            }
        }
    }

    fn get_restore_data(&self, output: &ParcelFileDescriptor) -> Result<i32, String> {
        self.stateful_status_call(|completion| self.inner.wire.get_restore_data(output, completion))
    }

    fn get_next_full_restore_data_chunk(
        &self,
        output: &ParcelFileDescriptor,
    ) -> Result<i32, String> {
        self.stateful_status_call(|completion| {
            self.inner
                .wire
                .get_next_full_restore_data_chunk(output, completion)
        })
    }

    fn abort_full_restore(&self) -> Result<i32, String> {
        self.stateful_status_call(|completion| self.inner.wire.abort_full_restore(completion))
    }

    fn finish_restore(&self) -> Result<(), String> {
        // API 34 waits for the callback but exposes a void result to PerformUnifiedRestoreTask.
        let _ =
            self.stateful_status_call(|completion| self.inner.wire.finish_restore(completion))?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ConnectionPhase {
    Idle,
    Binding,
    Connected,
    Unusable,
}

/// One-shot result listener for one transport-connection bind attempt.
///
/// The adapter serializes delivery on its injected existing Backup Handler.  A successful bind
/// yields a client scoped to this lease generation; rejection, Binder death, or invalid endpoint
/// yields the corresponding connection error exactly once.
pub type ConnectionListener = Box<
    dyn FnOnce(Result<Arc<NativeBackupTransportBinderClient>, BackupTransportConnectError>)
        + Send
        + 'static,
>;

struct ConnectionState {
    phase: ConnectionPhase,
    client: Option<Arc<NativeBackupTransportBinderClient>>,
    endpoint: Option<SpIBinder>,
    death: Option<DeathRecipient>,
    listeners: Vec<ConnectionListener>,
}

/// Required owner dependencies for one [`NativeBackupTransportConnectionAdapter`] generation.
///
/// Every dependency is mandatory: the adapter neither creates a fallback resolver/route/executor
/// nor weakens typed AIDL, DeviceConfig, Binder-death, PFD, or callback semantics with defaults.
pub struct NativeBackupTransportConnectionDependencies {
    /// Live Package/SystemConfig resolver for the exact privileged transport component.
    pub facts: Arc<dyn BackupTransportServiceFactsSource>,
    /// D03 ActiveServices authority that owns this generation's bind and unbind lifecycle.
    pub route: Arc<NativeSystemServiceActiveServicesRoute>,
    /// Existing Backup Handler executor that serializes connection callbacks and death cleanup.
    pub handler: Arc<dyn Executor>,
    /// Instance decoder for the published owner-specific typed Native transport Binder endpoint.
    pub wire_factory: Arc<dyn GeneratedIBackupTransportWireFactory>,
    /// DeviceConfig source for callback and typed-future operation deadlines.
    pub timeouts: Arc<dyn BackupTransportTimeoutsSource>,
}

/// One generation of Android 14 `TransportConnection`.
///
/// The Backup core lease owner must allocate the positive generation and later unbind this exact
/// object.  A dead generation is never rebound; a subsequent request must allocate another
/// instance/generation, so an in-flight stateful restore transaction can never be replayed against
/// a new transport process.  The injected Handler serializes connection callbacks and Binder
/// death, while the D03 route remains the sole owner of service-binding lifecycle.
pub struct NativeBackupTransportConnectionAdapter {
    generation: u64,
    user_id: i32,
    component: ComponentName,
    facts: Arc<dyn BackupTransportServiceFactsSource>,
    route: Arc<NativeSystemServiceActiveServicesRoute>,
    handler: Arc<dyn Executor>,
    wire_factory: Arc<dyn GeneratedIBackupTransportWireFactory>,
    timeouts: Arc<dyn BackupTransportTimeoutsSource>,
    state: Mutex<ConnectionState>,
}

/// Backup's connection factory over the one D03 ActiveServices route.
///
/// The positive generation is process-wide for this connector and is never reused during its
/// `system_server` lifetime.  It composes the same Package resolver, D03 route, Backup Handler,
/// typed-AIDL decoder, and DeviceConfig deadlines into each independent lease without sharing
/// transport authority between leases.
pub struct NativeBackupTransportServiceConnector {
    facts: Arc<dyn BackupTransportServiceFactsSource>,
    route: Arc<NativeSystemServiceActiveServicesRoute>,
    handler: Arc<dyn Executor>,
    wire_factory: Arc<dyn GeneratedIBackupTransportWireFactory>,
    timeouts: Arc<dyn BackupTransportTimeoutsSource>,
    next_generation: Mutex<u64>,
}

struct NativeBackupTransportLease {
    component: String,
    connection: Arc<NativeBackupTransportConnectionAdapter>,
}

impl NativeBackupTransportServiceConnector {
    /// Creates the production connector with the supplied Package, D03, Handler, and DeviceConfig
    /// authorities.
    ///
    /// The connector installs the generated typed-AIDL decoder and allocates a never-reused
    /// connection generation; it does not own transport registry state or introduce an executor.
    pub fn new(
        facts: Arc<dyn BackupTransportServiceFactsSource>,
        route: Arc<NativeSystemServiceActiveServicesRoute>,
        handler: Arc<dyn Executor>,
        timeouts: Arc<dyn BackupTransportTimeoutsSource>,
    ) -> Arc<Self> {
        Arc::new(Self {
            facts,
            route,
            handler,
            wire_factory: Arc::new(GeneratedNativeBackupTransportWireFactory),
            timeouts,
            next_generation: Mutex::new(1),
        })
    }

    fn allocate_generation(&self) -> Result<u64, String> {
        let mut next = lock_unpoisoned(&self.next_generation);
        if *next == 0 || *next > i64::MAX as u64 {
            return Err("Native Backup transport connection generation exhausted".to_owned());
        }
        let generation = *next;
        *next += 1;
        Ok(generation)
    }
}

impl BackupTransportServiceConnector for NativeBackupTransportServiceConnector {
    fn create_connection(
        &self,
        user_id: i32,
        component: &str,
    ) -> Result<Arc<dyn BackupTransportConnectionLease>, String> {
        let component_identity = component.to_owned();
        let component = ComponentName::unflatten(component)
            .ok_or_else(|| format!("invalid Backup transport component {component}"))?;
        let generation = self.allocate_generation()?;
        let connection = NativeBackupTransportConnectionAdapter::new(
            generation,
            user_id,
            component,
            NativeBackupTransportConnectionDependencies {
                facts: Arc::clone(&self.facts),
                route: Arc::clone(&self.route),
                handler: Arc::clone(&self.handler),
                wire_factory: Arc::clone(&self.wire_factory),
                timeouts: Arc::clone(&self.timeouts),
            },
        )
        .map_err(|error| error.to_string())?;
        Ok(Arc::new(NativeBackupTransportLease {
            component: component_identity,
            connection,
        }))
    }
}

impl BackupTransportConnectionLease for NativeBackupTransportLease {
    fn user_id(&self) -> i32 {
        self.connection.user_id()
    }

    fn component(&self) -> String {
        self.component.clone()
    }

    fn generation(&self) -> u64 {
        self.connection.generation()
    }

    fn connect_async(
        self: Arc<Self>,
        callback: BackupTransportConnectCallback,
    ) -> Result<(), String> {
        NativeBackupTransportConnectionAdapter::connect_async(
            &self.connection,
            Box::new(move |result| {
                callback(
                    result
                        .map(|client| client as Arc<dyn IBackupTransportNativeClient>)
                        .map_err(|error| error.to_string()),
                )
            }),
        );
        Ok(())
    }

    fn disconnect(&self) -> Result<(), String> {
        self.connection.unbind()
    }
}

impl NativeBackupTransportConnectionAdapter {
    /// Creates one positive, explicit API-34 transport connection generation.
    ///
    /// `dependencies` is deliberately required as one complete owner wiring set: Package resolves
    /// trust facts, D03 owns service binding, the existing Backup Handler serializes callbacks and
    /// loss, the factory decodes typed AIDL, and DeviceConfig supplies timeouts.  Invalid
    /// generations, users, or components are rejected before any bind occurs.
    pub fn new(
        generation: u64,
        user_id: i32,
        component: ComponentName,
        dependencies: NativeBackupTransportConnectionDependencies,
    ) -> Result<Arc<Self>, BackupTransportConnectError> {
        signed_connection_generation(generation)?;
        if user_id < 0 {
            return Err(BackupTransportConnectError::InvalidRequest(format!(
                "Backup transport user {user_id} is invalid"
            )));
        }
        if component.package_name().is_empty() || component.class_name().is_empty() {
            return Err(BackupTransportConnectError::InvalidRequest(
                "Backup transport component must be explicit".to_owned(),
            ));
        }
        let NativeBackupTransportConnectionDependencies {
            facts,
            route,
            handler,
            wire_factory,
            timeouts,
        } = dependencies;
        Ok(Arc::new(Self {
            generation,
            user_id,
            component,
            facts,
            route,
            handler,
            wire_factory,
            timeouts,
            state: Mutex::new(ConnectionState {
                phase: ConnectionPhase::Idle,
                client: None,
                endpoint: None,
                death: None,
                listeners: Vec::new(),
            }),
        }))
    }

    /// Returns this lease's positive generation, unique for the connector lifetime.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the exact Android user used for this service binding.
    pub fn user_id(&self) -> i32 {
        self.user_id
    }

    /// Returns the explicit transport component validated against Package/SystemConfig facts.
    pub fn component(&self) -> &ComponentName {
        &self.component
    }

    /// Starts or joins this generation's asynchronous D03 service bind.
    ///
    /// The listener is retained once and receives either the same-generation typed client or a
    /// terminal resolution/bind/death error on the injected Backup Handler.  A dead generation is
    /// never rebound, so no callback can attach an in-flight restore to a replacement process.
    pub fn connect_async(self: &Arc<Self>, listener: ConnectionListener) {
        let action = {
            let mut state = lock_unpoisoned(&self.state);
            match state.phase {
                ConnectionPhase::Unusable => {
                    drop(state);
                    self.notify(listener, Err(BackupTransportConnectError::Unusable));
                    return;
                }
                ConnectionPhase::Connected => {
                    let result = state.client.as_ref().cloned().ok_or_else(|| {
                        BackupTransportConnectError::InvalidBinder(
                            "connected generation lost its client".to_owned(),
                        )
                    });
                    drop(state);
                    self.notify(listener, result);
                    return;
                }
                ConnectionPhase::Binding => {
                    state.listeners.push(listener);
                    return;
                }
                ConnectionPhase::Idle => {
                    state.phase = ConnectionPhase::Binding;
                    state.listeners.push(listener);
                    true
                }
            }
        };
        if action {
            self.begin_bind();
        }
    }

    fn begin_bind(self: &Arc<Self>) {
        let resolved =
            self.facts
                .resolve_transport_host(self.user_id, &self.component, TRANSPORT_HOST_ACTION);
        let facts = match resolved {
            Ok(Some(facts)) => facts,
            Ok(None) => {
                self.fail_binding(BackupTransportConnectError::NotResolved, false);
                return;
            }
            Err(error) => {
                self.fail_binding(BackupTransportConnectError::InvalidRequest(error), false);
                return;
            }
        };
        if facts.user_id != self.user_id
            || facts.component != self.component
            || facts.resolved_action != TRANSPORT_HOST_ACTION
        {
            self.fail_binding(BackupTransportConnectError::NotResolved, false);
            return;
        }
        if !facts.allowlisted_component {
            self.fail_binding(BackupTransportConnectError::NotAllowlisted, false);
            return;
        }
        if !facts.privileged_package {
            self.fail_binding(BackupTransportConnectError::NotPrivileged, false);
            return;
        }
        let callbacks: Arc<dyn NativeSystemServiceBindingCallbacks> = Arc::new(RouteCallbacks {
            connection: Arc::downgrade(self),
        });
        let request = NativeSystemServiceBindingRequest {
            connection_id: self.generation,
            component: self.component.clone(),
            user_id: self.user_id,
            auto_create: true,
        };
        match self.route.bind(request, callbacks) {
            Ok(true) => {}
            Ok(false) => self.fail_binding(BackupTransportConnectError::BindRejected, false),
            Err(error) => {
                self.fail_binding(BackupTransportConnectError::InvalidRequest(error), false)
            }
        }
    }

    /// Terminally disposes this generation's D03 binding, Binder death recipient, and listeners.
    ///
    /// It cannot affect another lease for the same component/user.  Pending listeners observe a
    /// bind rejection on the existing Handler; the caller's PFDs remain caller-owned because no
    /// descriptor is closed by connection teardown.
    pub fn unbind(&self) -> Result<(), String> {
        let (client, mut endpoint, mut death, listeners) = {
            let mut state = lock_unpoisoned(&self.state);
            if state.phase == ConnectionPhase::Unusable {
                return Ok(());
            }
            if state.phase == ConnectionPhase::Idle {
                // Even a lease with no currently published endpoint is disposed exactly once;
                // otherwise a stale caller could rebind the same D03 generation later.
                state.phase = ConnectionPhase::Unusable;
                return Ok(());
            }
            // A D03 lease disposal is terminal for this exact carrier/generation. A later Backup
            // request must allocate a new lease rather than rebind this one with a fresh marker.
            state.phase = ConnectionPhase::Unusable;
            let client = state.client.take();
            (
                client,
                state.endpoint.take(),
                state.death.take(),
                std::mem::take(&mut state.listeners),
            )
        };
        if let Some(client) = client {
            // A disposed lease has no API-34 route by which a late pass can be completed. Send
            // its one-shot explicit terminal carrier before releasing D03's Binder binding so
            // stale IDs cannot be used by a caller still holding the old client Arc.
            client.dispose();
        }
        if let (Some(endpoint), Some(death)) = (&mut endpoint, &mut death) {
            let _ = endpoint.unlink_to_death(death);
        }
        for listener in listeners {
            self.notify(listener, Err(BackupTransportConnectError::BindRejected));
        }
        self.route.unbind(self.generation)
    }

    fn connected(self: &Arc<Self>, component: &ComponentName, endpoint: &SpIBinder) {
        if component != &self.component {
            self.become_unusable(BackupTransportConnectError::InvalidBinder(
                "ActiveServices returned a different component".to_owned(),
            ));
            return;
        }
        let carrier = match transport_connection_carrier(self.generation) {
            Ok(carrier) => carrier,
            Err(error) => {
                self.become_unusable(error);
                return;
            }
        };
        let wire = match self.wire_factory.decode_binder(endpoint, carrier) {
            Ok(wire) => wire,
            Err(error) => {
                self.become_unusable(BackupTransportConnectError::InvalidBinder(
                    error.to_string(),
                ));
                return;
            }
        };
        let weak = Arc::downgrade(self);
        let terminal_notifier: Arc<dyn Fn(BackupTransportConnectError) + Send + Sync> =
            Arc::new(move |error| {
                if let Some(connection) = weak.upgrade() {
                    connection.post_loss(error);
                }
            });
        let client = NativeBackupTransportBinderClient::new(
            wire,
            Arc::clone(&self.timeouts),
            self.generation,
            Arc::clone(&terminal_notifier),
        );
        let mut linked_endpoint = endpoint.clone();
        let mut death = if linked_endpoint.is_remote() {
            let notifier = Arc::clone(&terminal_notifier);
            let mut death =
                DeathRecipient::new(move || notifier(BackupTransportConnectError::BinderDied));
            if let Err(error) = linked_endpoint.link_to_death(&mut death) {
                self.become_unusable(BackupTransportConnectError::InvalidBinder(format!(
                    "linkToDeath failed: {error}"
                )));
                return;
            }
            Some(death)
        } else {
            None
        };
        let listeners = {
            let mut state = lock_unpoisoned(&self.state);
            if state.phase != ConnectionPhase::Binding {
                drop(state);
                if let Some(mut death) = death.take() {
                    let _ = linked_endpoint.unlink_to_death(&mut death);
                }
                let _ = self.route.unbind(self.generation);
                return;
            }
            state.phase = ConnectionPhase::Connected;
            state.client = Some(Arc::clone(&client));
            state.endpoint = Some(linked_endpoint);
            state.death = death;
            std::mem::take(&mut state.listeners)
        };
        for listener in listeners {
            self.notify(listener, Ok(Arc::clone(&client)));
        }
    }

    fn post_loss(self: &Arc<Self>, error: BackupTransportConnectError) {
        let weak = Arc::downgrade(self);
        if self
            .handler
            .execute(Box::new(move || {
                if let Some(connection) = weak.upgrade() {
                    connection.become_unusable(error);
                }
            }))
            .is_err()
        {
            self.become_unusable(BackupTransportConnectError::HandlerExiting);
        }
    }

    fn fail_binding(&self, error: BackupTransportConnectError, unbind: bool) {
        let listeners = {
            let mut state = lock_unpoisoned(&self.state);
            if state.phase != ConnectionPhase::Binding {
                return;
            }
            state.phase = ConnectionPhase::Idle;
            std::mem::take(&mut state.listeners)
        };
        if unbind {
            let _ = self.route.unbind(self.generation);
        }
        for listener in listeners {
            self.notify(listener, Err(error.clone()));
        }
    }

    fn become_unusable(&self, error: BackupTransportConnectError) {
        let (client, mut endpoint, mut death, listeners, should_unbind) = {
            let mut state = lock_unpoisoned(&self.state);
            if state.phase == ConnectionPhase::Unusable {
                return;
            }
            let should_unbind = state.phase == ConnectionPhase::Binding
                || state.phase == ConnectionPhase::Connected;
            state.phase = ConnectionPhase::Unusable;
            (
                state.client.take(),
                state.endpoint.take(),
                state.death.take(),
                std::mem::take(&mut state.listeners),
                should_unbind,
            )
        };
        if let Some(client) = client {
            client.become_unusable();
        }
        if let (Some(endpoint), Some(death)) = (&mut endpoint, &mut death) {
            let _ = endpoint.unlink_to_death(death);
        }
        if should_unbind {
            let _ = self.route.unbind(self.generation);
        }
        for listener in listeners {
            self.notify(listener, Err(error.clone()));
        }
    }

    fn notify(
        &self,
        listener: ConnectionListener,
        result: Result<Arc<NativeBackupTransportBinderClient>, BackupTransportConnectError>,
    ) {
        if self
            .handler
            .execute(Box::new(move || listener(result)))
            .is_err()
        {
            // The only observable result after the owner Handler exits is service-resource
            // cleanup; callers cannot be re-entered on an arbitrary thread.
            self.become_unusable(BackupTransportConnectError::HandlerExiting);
        }
    }
}

struct RouteCallbacks {
    connection: Weak<NativeBackupTransportConnectionAdapter>,
}

impl NativeSystemServiceBindingCallbacks for RouteCallbacks {
    fn on_service_connected(&self, component: &ComponentName, endpoint: &SpIBinder) {
        let Some(connection) = self.connection.upgrade() else {
            return;
        };
        let component = component.clone();
        let endpoint = endpoint.clone();
        let weak = Arc::downgrade(&connection);
        if connection
            .handler
            .execute(Box::new(move || {
                if let Some(connection) = weak.upgrade() {
                    connection.connected(&component, &endpoint);
                }
            }))
            .is_err()
        {
            connection.become_unusable(BackupTransportConnectError::HandlerExiting);
        }
    }

    fn on_service_disconnected(&self, _component: &ComponentName) {
        if let Some(connection) = self.connection.upgrade() {
            connection.post_loss(BackupTransportConnectError::BinderDied);
        }
    }

    fn on_binding_died(&self, _component: &ComponentName) {
        if let Some(connection) = self.connection.upgrade() {
            connection.post_loss(BackupTransportConnectError::BinderDied);
        }
    }

    fn on_null_binding(&self, _component: &ComponentName) {
        if let Some(connection) = self.connection.upgrade() {
            connection.post_loss(BackupTransportConnectError::InvalidBinder(
                "transport published a null binding".to_owned(),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_completion_is_exactly_once_and_timeout_is_terminal() {
        let completion = PendingCompletion::new();
        assert!(completion.complete(Ok::<_, String>(7)));
        assert!(!completion.complete(Ok(8)));
        assert_eq!(completion.wait(Duration::from_millis(1)), Ok(7));

        let timed_out = PendingCompletion::<i32>::new();
        assert_eq!(
            timed_out.wait(Duration::from_millis(0)),
            Err(PendingCompletionError::TimedOut)
        );
    }

    #[test]
    fn cancellation_wakes_waiter_without_transport_success() {
        let completion = PendingCompletion::<i32>::new();
        completion.cancel();
        assert_eq!(
            completion.wait(Duration::from_secs(1)),
            Err(PendingCompletionError::Cancelled)
        );
    }

    #[test]
    fn connection_generation_is_a_positive_signed_aidl_long() {
        assert_eq!(signed_connection_generation(1), Ok(1));
        assert_eq!(signed_connection_generation(i64::MAX as u64), Ok(i64::MAX));
        assert!(signed_connection_generation(0).is_err());
        assert!(signed_connection_generation(i64::MAX as u64 + 1).is_err());
    }

    #[test]
    fn terminal_marker_claim_is_one_shot() {
        let claimed = AtomicBool::new(false);
        assert!(claim_terminal_retirement(&claimed));
        assert!(!claim_terminal_retirement(&claimed));
    }

    #[test]
    fn only_uncertain_non_death_wire_failures_retire_the_connection() {
        assert!(
            BackupTransportWireError::Transaction("binder status".to_owned())
                .leaves_endpoint_state_uncertain()
        );
        assert!(
            !BackupTransportWireError::InvalidParcelable("local request".to_owned())
                .leaves_endpoint_state_uncertain()
        );
        assert!(
            !BackupTransportWireError::LocalState("local session".to_owned())
                .leaves_endpoint_state_uncertain()
        );
    }

    #[test]
    fn api34_transport_host_action_is_exact() {
        assert_eq!(TRANSPORT_HOST_ACTION, "android.backup.TRANSPORT_HOST");
    }

    #[test]
    fn full_stream_uses_distinct_ids_and_finish_consumes_only_its_pass() {
        let mut state = BackupPassState::default();
        state.begin_full(7, 101, 202).unwrap();
        state.complete_full_start(7, 101, 202, true).unwrap();

        let pass = state
            .begin_full_step(7, 202, BackupPassOperation::SendFull)
            .unwrap();
        assert_eq!(pass, 101);
        state
            .complete_full_step(7, 101, 202, BackupPassOperation::SendFull)
            .unwrap();

        state.begin_finish(7, 101).unwrap();
        state.finish_terminal(7, 101).unwrap();
        assert!(state.begin_finish(7, 101).is_err());
        assert!(
            state.begin_full(7, 303, 303).is_err(),
            "full and pass IDs must never be merged"
        );
    }

    #[test]
    fn cancel_retires_its_linked_pass_before_any_later_finish() {
        let mut state = BackupPassState::default();
        state.begin_full(9, 301, 302).unwrap();
        state.complete_full_start(9, 301, 302, true).unwrap();
        let pass = state
            .begin_full_step(9, 302, BackupPassOperation::CancelFull)
            .unwrap();
        state.cancel_terminal(9, pass, 302).unwrap();

        assert!(state.begin_finish(9, 301).is_err());
        assert!(state
            .begin_full_step(9, 302, BackupPassOperation::SendFull)
            .is_err());
    }

    #[test]
    fn key_value_finish_rules_match_the_two_api34_call_paths() {
        let mut state = BackupPassState::default();
        state
            .begin_generic(4, 41, BackupPassOperation::Initialize)
            .unwrap();
        state
            .complete_generic(4, 41, BackupPassOperation::Initialize, true)
            .unwrap();
        state
            .begin_generic(4, 41, BackupPassOperation::KeyValue)
            .unwrap();
        assert!(key_value_keeps_pass_open(
            KeyValueBackupFinishRule::UnlessTransportErrorOrNotInitialized,
            -1002
        ));
        state
            .complete_generic(4, 41, BackupPassOperation::KeyValue, true)
            .unwrap();
        state.begin_finish(4, 41).unwrap();
        state.finish_terminal(4, 41).unwrap();

        state
            .begin_generic(4, 42, BackupPassOperation::KeyValue)
            .unwrap();
        assert!(!key_value_keeps_pass_open(
            KeyValueBackupFinishRule::OnTransportOk,
            TRANSPORT_ERROR
        ));
        state
            .complete_generic(4, 42, BackupPassOperation::KeyValue, false)
            .unwrap();
        assert!(state.begin_finish(4, 42).is_err());
    }

    #[test]
    fn stale_generation_and_terminal_retirement_fail_closed() {
        let mut state = BackupPassState::default();
        state
            .begin_generic(51, 501, BackupPassOperation::Clear)
            .unwrap();
        state
            .complete_generic(51, 501, BackupPassOperation::Clear, true)
            .unwrap();
        assert!(state.begin_finish(52, 501).is_err());

        // A Binder death or callback timeout clears the only active correlation. A late old ID
        // cannot be finished on this client or attached to a replacement generation.
        state.retire();
        assert!(state.begin_finish(51, 501).is_err());
        assert!(state
            .begin_full_step(52, 501, BackupPassOperation::CheckFull)
            .is_err());
    }
}
