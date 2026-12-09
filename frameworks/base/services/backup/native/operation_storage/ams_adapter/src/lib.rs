// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/backup/java/com/android/server/backup/OperationStorage.java
// Copyright (C) 2021 The Android Open Source Project

//! Zero-state composition bridge from the frozen AMS backup-agent adapter to the one real
//! per-user Backup OperationStorage. The wrapper owns no token map, Handler, thread, or policy.
//!
//! The generated `INativeBackupAgentOperationCallback` Binder stub wraps the returned
//! `BackupAgentOperationCallback`. Binder wire fields remain `(user, i32 token, i64 generation,
//! i64 result)`; this module exposes no Rust ABI to the application process.

use native_backup_ams_agent_adapter::{
    BackupAgentOperationCallback, BackupAgentOperationKind, BackupOperationSpec,
    BackupOperationTerminal, BackupOperationTerminalCallback, BackupRestoreOperationAuthority,
    BackupRestoreOperationLease, OperationTerminalCause,
};
use native_backup_operation_storage::{
    AgentOperationSpec, OperationError, OperationLease, OperationStorage, OperationTerminal,
    OperationType, TerminalCause,
};
use std::sync::Arc;

fn local_cause(cause: OperationTerminalCause) -> TerminalCause {
    match cause {
        OperationTerminalCause::AgentAcknowledged => TerminalCause::AgentAcknowledged,
        OperationTerminalCause::AgentInvocationFailed => TerminalCause::AgentInvocationFailed,
        OperationTerminalCause::TimedOut => TerminalCause::TimedOut,
        OperationTerminalCause::BinderDied => TerminalCause::BinderDied,
        OperationTerminalCause::ProcessDied => TerminalCause::ProcessDied,
        OperationTerminalCause::UserStopped => TerminalCause::UserStopped,
        OperationTerminalCause::Cancelled => TerminalCause::Cancelled,
    }
}

fn adapter_cause(cause: TerminalCause) -> OperationTerminalCause {
    match cause {
        TerminalCause::AgentAcknowledged => OperationTerminalCause::AgentAcknowledged,
        TerminalCause::AgentInvocationFailed => OperationTerminalCause::AgentInvocationFailed,
        TerminalCause::TimedOut => OperationTerminalCause::TimedOut,
        TerminalCause::BinderDied => OperationTerminalCause::BinderDied,
        TerminalCause::ProcessDied => OperationTerminalCause::ProcessDied,
        TerminalCause::UserStopped => OperationTerminalCause::UserStopped,
        TerminalCause::Cancelled => OperationTerminalCause::Cancelled,
    }
}

fn adapter_terminal(report: OperationTerminal) -> BackupOperationTerminal {
    BackupOperationTerminal {
        wire_token: report.key.token,
        operation_generation: report.key.generation,
        cause: adapter_cause(report.cause),
        result: report.result,
    }
}

fn agent_spec(spec: BackupOperationSpec) -> AgentOperationSpec {
    let operation_type = match spec.operation_kind {
        BackupAgentOperationKind::BackupWait => OperationType::BackupWait,
        BackupAgentOperationKind::RestoreWait => OperationType::RestoreWait,
    };
    AgentOperationSpec {
        owner_operation_id: spec.owner_operation_id,
        package_name: spec.package_name,
        connection_generation: spec.connection_generation,
        operation_type,
        timeout_millis: spec.timeout_millis,
    }
}

/// Local newtype required by Rust's coherence rules. Every method delegates to the shared lease.
#[derive(Clone)]
pub struct AmsOperationLease {
    lease: OperationLease,
}

impl BackupAgentOperationCallback for AmsOperationLease {
    fn operation_complete(
        &self,
        target_user_id: i32,
        wire_token: i32,
        operation_generation: u64,
        result: i64,
    ) -> Result<(), String> {
        self.lease
            .operation_complete_from_agent(target_user_id, wire_token, operation_generation, result)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

impl BackupRestoreOperationLease for AmsOperationLease {
    fn wire_token(&self) -> i32 {
        self.lease.wire_token()
    }

    fn operation_generation(&self) -> u64 {
        self.lease.operation_generation()
    }

    fn callback_endpoint(&self) -> Arc<dyn BackupAgentOperationCallback> {
        Arc::new(self.clone())
    }

    fn cancel(&self, cause: OperationTerminalCause) -> Result<(), String> {
        let local = local_cause(cause);
        self.lease
            .cancel(local, cancel_all_for_cause(local))
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn wait(&self) -> Result<BackupOperationTerminal, String> {
        self.lease
            .wait()
            .map(adapter_terminal)
            .map_err(|error| error.to_string())
    }
}

fn cancel_all_for_cause(cause: TerminalCause) -> bool {
    cause == TerminalCause::BinderDied
        || cause == TerminalCause::ProcessDied
        || cause == TerminalCause::UserStopped
}

/// Zero-state trait bridge injected into `NativeBackupAgentEffectsAdapter`. Cloning this value
/// clones only the handle to the same per-user OperationStorage.
#[derive(Clone)]
pub struct AmsOperationStorageAdapter {
    storage: OperationStorage,
}

impl AmsOperationStorageAdapter {
    /// Constructs a zero-state AMS trait bridge by cloning the handle to the same per-user
    /// `OperationStorage`. The bridge never copies the token map: token/generation leases remain
    /// Backup-owned, while AMS-provided identity and Binder/process-death events continue through
    /// the shared authority's existing validation and cancellation paths.
    pub fn new(storage: OperationStorage) -> Self {
        Self { storage }
    }
}

impl BackupRestoreOperationAuthority for AmsOperationStorageAdapter {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
        if user_id != self.storage.user_id() {
            return Ok(false);
        }
        Ok(self.storage.is_ready())
    }

    fn begin_async(
        &self,
        spec: BackupOperationSpec,
        terminal: BackupOperationTerminalCallback,
    ) -> Result<Arc<dyn BackupRestoreOperationLease>, String> {
        if spec.user_id != self.storage.user_id() {
            return Err(OperationError::WrongUser {
                expected: self.storage.user_id(),
                actual: spec.user_id,
            }
            .to_string());
        }
        self.storage
            .begin_agent_async(
                agent_spec(spec),
                Box::new(move |report| terminal(adapter_terminal(report))),
            )
            .map(|lease| {
                Arc::new(AmsOperationLease { lease }) as Arc<dyn BackupRestoreOperationLease>
            })
            .map_err(|error| error.to_string())
    }

    fn begin_blocking(
        &self,
        spec: BackupOperationSpec,
    ) -> Result<Arc<dyn BackupRestoreOperationLease>, String> {
        if spec.user_id != self.storage.user_id() {
            return Err(OperationError::WrongUser {
                expected: self.storage.user_id(),
                actual: spec.user_id,
            }
            .to_string());
        }
        self.storage
            .begin_agent_blocking(agent_spec(spec))
            .map(|lease| {
                Arc::new(AmsOperationLease { lease }) as Arc<dyn BackupRestoreOperationLease>
            })
            .map_err(|error| error.to_string())
    }

    fn cancel_owner_operation(
        &self,
        user_id: i32,
        owner_operation_id: u64,
        connection_generation: Option<u64>,
        cause: OperationTerminalCause,
    ) -> Result<(), String> {
        if user_id != self.storage.user_id() {
            return Err(OperationError::WrongUser {
                expected: self.storage.user_id(),
                actual: user_id,
            }
            .to_string());
        }
        self.storage
            .cancel_owner_operation(
                owner_operation_id,
                connection_generation,
                local_cause(cause),
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn cancel_package_operations(
        &self,
        user_id: i32,
        package_name: &str,
        connection_generation: u64,
        cause: OperationTerminalCause,
    ) -> Result<(), String> {
        if user_id != self.storage.user_id() {
            return Err(OperationError::WrongUser {
                expected: self.storage.user_id(),
                actual: user_id,
            }
            .to_string());
        }
        self.storage
            .cancel_package_operations(
                package_name,
                Some(connection_generation),
                local_cause(cause),
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn stop_user(&self, user_id: i32) -> Result<(), String> {
        if user_id != self.storage.user_id() {
            return Err(OperationError::WrongUser {
                expected: self.storage.user_id(),
                actual: user_id,
            }
            .to_string());
        }
        self.storage
            .stop_user()
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}
