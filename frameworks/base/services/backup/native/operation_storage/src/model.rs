// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/backup/java/com/android/server/backup/OperationStorage.java
// Copyright (C) 2021 The Android Open Source Project

//! Public, owner-local types for Backup's per-user operation authority.

use std::fmt;
use std::sync::Arc;

/// API-34 `OperationStorage.OpState` expressed without the Java `TIMEOUT` misnomer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OperationState {
    Pending,
    Acknowledged,
    Cancelled,
}

/// API-34 operation classes. `BackupWait` and `RestoreWait` own Handler timeouts; `Backup`
/// represents the multi-package backup task and never owns an agent timeout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OperationType {
    BackupWait,
    RestoreWait,
    Backup,
}

impl OperationType {
    pub fn has_timeout(self) -> bool {
        self == Self::BackupWait || self == Self::RestoreWait
    }
}

/// Why a pending operation entered the Native `Cancelled` state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalCause {
    AgentAcknowledged,
    AgentInvocationFailed,
    TimedOut,
    BinderDied,
    ProcessDied,
    UserStopped,
    Cancelled,
}

impl TerminalCause {
    pub fn state(self) -> OperationState {
        if self == Self::AgentAcknowledged {
            OperationState::Acknowledged
        } else {
            OperationState::Cancelled
        }
    }

    pub fn success(self) -> bool {
        self == Self::AgentAcknowledged
    }
}

/// Token plus the nonzero generation used to reject an ACK from an older occupant of the token.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct OperationKey {
    pub token: i32,
    pub generation: u64,
}

/// Typed event carried by the existing per-user Backup Handler.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TimeoutMessage {
    pub user_id: i32,
    pub key: OperationKey,
    pub operation_type: OperationType,
}

/// Result retained in a blocking lease even after user-stop removes the token from the owner map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OperationTerminal {
    pub user_id: i32,
    pub key: OperationKey,
    pub cause: TerminalCause,
    pub result: i64,
}

/// Exact AMS identity bound to an app-agent operation before its callback Binder is exported.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExpectedAgentIdentity {
    pub uid: u32,
    pub pid: i32,
    pub process_start_sequence: u64,
}

/// Binder identity captured before `clearCallingIdentity()`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CallingIdentity {
    pub uid: u32,
    pub pid: i32,
}

/// Removal responsibility used by the mechanically migrated Backup core paths.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CleanupPolicy {
    /// A synchronous waiter removes the token after observing its terminal state.
    WaiterRemoves,
    /// The API-34 `BackupRestoreTask` callback removes the operation.
    CallbackRemoves,
    /// OperationStorage removes indexes immediately after accepting the one terminal event.
    StorageRemoves,
}

/// Callback shape retained from API-34 `BackupRestoreTask`. Calls are always made on Backup's
/// existing Handler and never while an OperationStorage lock is held.
pub trait BackupRestoreTask: Send + Sync + 'static {
    fn operation_complete(&self, result: i64);
    fn handle_cancel(&self, cancel_all: bool);
}

/// Mandatory monotonic time authority. Production uses Android uptime.
pub trait UptimeClock: Send + Sync + 'static {
    fn uptime_millis(&self) -> Result<u64, OperationError>;
}

/// Mandatory cryptographically mature/random owner source. OperationStorage adds the API-34 low
/// byte ordinal and performs nonzero/collision checks.
pub trait TokenRandom: Send + Sync + 'static {
    fn next_u32(&self) -> Result<u32, OperationError>;
}

/// Mandatory bridge to the already-created per-user Backup Handler/Looper/MessageQueue.
/// Implementations must key removal by the complete typed message, not only by operation type.
pub trait BackupHandler: Send + Sync + 'static {
    fn schedule_timeout(
        &self,
        deadline_uptime_millis: u64,
        message: TimeoutMessage,
    ) -> Result<(), OperationError>;

    fn remove_timeout(&self, message: TimeoutMessage) -> Result<(), OperationError>;

    fn post(&self, task: Box<dyn FnOnce() + Send + 'static>) -> Result<(), OperationError>;

    /// This is a runtime identity check against the real Backup Handler thread.
    fn is_current_thread(&self) -> Result<bool, OperationError>;
}

/// Mandatory process-thread classifier for the other forbidden synchronous-wait context. Native
/// full-file/restore-finished feeder threads are allowed; Binder pool threads are not.
pub trait BlockingWaitThreadPolicy: Send + Sync + 'static {
    fn is_binder_thread(&self) -> Result<bool, OperationError>;
}

/// Mandatory AMS/Binder identity authority. It resolves the exact live process generation,
/// captures UID/PID before identity clearing, revalidates PID reuse, and restores identity after
/// the supplied call returns.
pub trait AgentIdentityAuthority: Send + Sync + 'static {
    fn resolve_expected_agent(
        &self,
        user_id: i32,
        package_name: &str,
        connection_generation: u64,
    ) -> Result<ExpectedAgentIdentity, OperationError>;

    fn calling_identity(&self) -> Result<CallingIdentity, OperationError>;

    fn is_expected_agent_current(
        &self,
        user_id: i32,
        package_name: &str,
        connection_generation: u64,
        expected: &ExpectedAgentIdentity,
    ) -> Result<bool, OperationError>;

    fn with_cleared_calling_identity(
        &self,
        call: &mut dyn FnMut() -> Result<(), OperationError>,
    ) -> Result<(), OperationError>;
}

pub struct OperationStorageDependencies {
    pub clock: Arc<dyn UptimeClock>,
    pub random: Arc<dyn TokenRandom>,
    pub handler: Arc<dyn BackupHandler>,
    pub wait_threads: Arc<dyn BlockingWaitThreadPolicy>,
    pub agent_identity: Arc<dyn AgentIdentityAuthority>,
}

/// Common operation registration used by the Native Backup core.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OperationSpec {
    pub owner_operation_id: u64,
    pub initial_state: OperationState,
    pub operation_type: OperationType,
    pub package_names: Vec<String>,
    pub connection_generation: Option<u64>,
    pub timeout_millis: Option<u64>,
    pub cleanup: CleanupPolicy,
}

/// Narrow app-agent registration used by the AMS adapter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentOperationSpec {
    pub owner_operation_id: u64,
    pub package_name: String,
    pub connection_generation: u64,
    pub operation_type: OperationType,
    pub timeout_millis: u64,
}

pub type OperationTerminalCallback = Box<dyn FnOnce(OperationTerminal) + Send + 'static>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OperationError {
    InvalidUser(i32),
    WrongUser { expected: i32, actual: i32 },
    InvalidSpec(&'static str),
    OwnerStopped,
    TokenAllocationExhausted,
    GenerationExhausted,
    DuplicateToken(i32),
    OperationMissing(OperationKey),
    OperationDetached(OperationKey),
    WaitAlreadyConsumed(OperationKey),
    BlockingWaitOnBackupHandler,
    BlockingWaitOnBinderThread,
    WrongTimeoutThread,
    AgentIdentityMismatch,
    Clock(String),
    Random(String),
    Handler(String),
    Identity(String),
}

impl fmt::Display for OperationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?}", self)
    }
}

impl std::error::Error for OperationError {}
