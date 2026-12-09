// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/backup/java/com/android/server/backup/OperationStorage.java
// Copyright (C) 2021 The Android Open Source Project

//! Per-user Native owner for API-34 Backup `OperationStorage`.
//!
//! This owner has no thread. Timeouts and task completions use the existing per-user Backup
//! Handler; synchronous waits are rejected on that Handler at runtime. All external owners are
//! mandatory constructor inputs and no default/no-op production path exists.
//!
//! ADB backup/restore confirmation tokens are not agent operations in API 34. They remain in the
//! per-user confirmation registry consumed by `acknowledgeAdbBackupOrRestore`; this owner neither
//! duplicates nor absorbs that separate authority.

#![allow(missing_docs)]

mod model;

pub use model::*;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

const MAX_TOKEN_ALLOCATION_ATTEMPTS: usize = 4096;
const MAX_AIDL_GENERATION: u64 = i64::MAX as u64;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum OwnerLifecycle {
    Ready,
    Stopped,
}

struct PendingCallbacks {
    task: Option<Arc<dyn BackupRestoreTask>>,
    terminal: Option<OperationTerminalCallback>,
}

enum CellState {
    Pending(PendingCallbacks),
    Terminal {
        report: OperationTerminal,
        wait_consumed: bool,
    },
    Detached,
}

struct OperationCell {
    key: OperationKey,
    owner_operation_id: u64,
    operation_type: OperationType,
    package_names: BTreeSet<String>,
    connection_generation: Option<u64>,
    expected_agent: Option<ExpectedAgentIdentity>,
    cleanup: CleanupPolicy,
    timeout: Option<TimeoutMessage>,
    state: Mutex<CellState>,
    state_changed: Condvar,
}

struct OwnerState {
    lifecycle: OwnerLifecycle,
    next_ordinal: u8,
    next_generation: u64,
    operations: BTreeMap<i32, Arc<OperationCell>>,
    tokens_by_package: BTreeMap<String, BTreeSet<i32>>,
    tokens_by_owner: BTreeMap<u64, BTreeSet<i32>>,
}

struct Shared {
    user_id: i32,
    clock: Arc<dyn UptimeClock>,
    random: Arc<dyn TokenRandom>,
    handler: Arc<dyn BackupHandler>,
    wait_threads: Arc<dyn BlockingWaitThreadPolicy>,
    agent_identity: Arc<dyn AgentIdentityAuthority>,
    owner: Mutex<OwnerState>,
}

/// The single shared OperationStorage instance constructed for one `UserBackupManagerService`.
#[derive(Clone)]
pub struct OperationStorage {
    shared: Arc<Shared>,
}

/// Stable lease carried by Backup core or the AMS agent adapter. The map may be drained at user
/// stop while a blocking lease still observes its terminal `UserStopped` result.
#[derive(Clone)]
pub struct OperationLease {
    storage: OperationStorage,
    cell: Arc<OperationCell>,
}

struct Dispatches {
    timeout: Option<TimeoutMessage>,
    actions: Vec<Box<dyn FnOnce() + Send + 'static>>,
}

impl OperationStorage {
    pub fn new(
        user_id: i32,
        dependencies: OperationStorageDependencies,
    ) -> Result<Self, OperationError> {
        if user_id < 0 {
            return Err(OperationError::InvalidUser(user_id));
        }
        Ok(Self {
            shared: Arc::new(Shared {
                user_id,
                clock: dependencies.clock,
                random: dependencies.random,
                handler: dependencies.handler,
                wait_threads: dependencies.wait_threads,
                agent_identity: dependencies.agent_identity,
                owner: Mutex::new(OwnerState {
                    lifecycle: OwnerLifecycle::Ready,
                    next_ordinal: 0,
                    next_generation: 0,
                    operations: BTreeMap::new(),
                    tokens_by_package: BTreeMap::new(),
                    tokens_by_owner: BTreeMap::new(),
                }),
            }),
        })
    }

    pub fn user_id(&self) -> i32 {
        self.shared.user_id
    }

    pub fn is_ready(&self) -> bool {
        lock_unpoisoned(&self.shared.owner).lifecycle == OwnerLifecycle::Ready
    }

    /// Register an API-34 Backup core task. Duplicate package names are folded like a Java Set.
    pub fn register_task(
        &self,
        spec: OperationSpec,
        task: Option<Arc<dyn BackupRestoreTask>>,
    ) -> Result<OperationLease, OperationError> {
        self.register(spec, task, None, None)
    }

    /// Register an asynchronous app-agent operation. Terminal delivery is exactly once on the
    /// existing Backup Handler.
    pub fn begin_agent_async(
        &self,
        spec: AgentOperationSpec,
        terminal: OperationTerminalCallback,
    ) -> Result<OperationLease, OperationError> {
        let (operation, expected) = self.prepare_agent_spec(spec)?;
        self.register(operation, None, Some(terminal), Some(expected))
    }

    /// Register an app-agent operation whose feeder/stream thread performs the synchronous wait.
    pub fn begin_agent_blocking(
        &self,
        spec: AgentOperationSpec,
    ) -> Result<OperationLease, OperationError> {
        let (operation, expected) = self.prepare_agent_spec(spec)?;
        self.register(operation, None, None, Some(expected))
    }

    fn prepare_agent_spec(
        &self,
        spec: AgentOperationSpec,
    ) -> Result<(OperationSpec, ExpectedAgentIdentity), OperationError> {
        if spec.owner_operation_id == 0
            || spec.package_name.is_empty()
            || spec.connection_generation == 0
            || spec.connection_generation > MAX_AIDL_GENERATION
            || !spec.operation_type.has_timeout()
            || spec.timeout_millis == 0
        {
            return Err(OperationError::InvalidSpec(
                "invalid app-agent operation identity, type, or timeout",
            ));
        }
        let expected = self.shared.agent_identity.resolve_expected_agent(
            self.shared.user_id,
            &spec.package_name,
            spec.connection_generation,
        )?;
        if expected.pid <= 0
            || expected.process_start_sequence == 0
            || expected.process_start_sequence > MAX_AIDL_GENERATION
        {
            return Err(OperationError::InvalidSpec(
                "AMS returned an invalid app-agent process identity",
            ));
        }
        Ok((
            OperationSpec {
                owner_operation_id: spec.owner_operation_id,
                initial_state: OperationState::Pending,
                operation_type: spec.operation_type,
                package_names: vec![spec.package_name],
                connection_generation: Some(spec.connection_generation),
                timeout_millis: Some(spec.timeout_millis),
                cleanup: CleanupPolicy::StorageRemoves,
            },
            expected,
        ))
    }

    fn validate_spec(spec: &OperationSpec) -> Result<(), OperationError> {
        if spec.owner_operation_id == 0 {
            return Err(OperationError::InvalidSpec(
                "owner operation id must be nonzero",
            ));
        }
        if spec.package_names.iter().any(|package| package.is_empty()) {
            return Err(OperationError::InvalidSpec(
                "package names must be nonempty",
            ));
        }
        match (spec.operation_type.has_timeout(), spec.timeout_millis) {
            (true, Some(timeout)) if timeout > 0 => {}
            (true, _) => {
                return Err(OperationError::InvalidSpec(
                    "wait operations require a nonzero timeout",
                ))
            }
            (false, None) => {}
            (false, Some(_)) => {
                return Err(OperationError::InvalidSpec(
                    "whole-backup operations cannot own an agent timeout",
                ))
            }
        }
        if let Some(generation) = spec.connection_generation {
            if generation == 0 || generation > MAX_AIDL_GENERATION {
                return Err(OperationError::InvalidSpec(
                    "connection generation is outside the AIDL long range",
                ));
            }
        }
        Ok(())
    }

    fn register(
        &self,
        spec: OperationSpec,
        task: Option<Arc<dyn BackupRestoreTask>>,
        terminal: Option<OperationTerminalCallback>,
        expected_agent: Option<ExpectedAgentIdentity>,
    ) -> Result<OperationLease, OperationError> {
        Self::validate_spec(&spec)?;
        if task.is_some() && terminal.is_some() {
            return Err(OperationError::InvalidSpec(
                "one operation cannot have both task and terminal callbacks",
            ));
        }
        if spec.cleanup == CleanupPolicy::CallbackRemoves && task.is_none() {
            return Err(OperationError::InvalidSpec(
                "CallbackRemoves requires a BackupRestoreTask",
            ));
        }
        if spec.cleanup == CleanupPolicy::WaiterRemoves && terminal.is_some() {
            return Err(OperationError::InvalidSpec(
                "a blocking operation cannot own an asynchronous terminal callback",
            ));
        }
        if spec.initial_state != OperationState::Pending && terminal.is_some() {
            return Err(OperationError::InvalidSpec(
                "an asynchronous terminal registration must start pending",
            ));
        }
        if expected_agent.is_some() != spec.connection_generation.is_some() {
            return Err(OperationError::InvalidSpec(
                "agent identity and connection generation must be supplied together",
            ));
        }

        let deadline = match spec.initial_state {
            OperationState::Pending => match spec.timeout_millis {
                Some(timeout) => Some(
                    self.shared
                        .clock
                        .uptime_millis()?
                        .checked_add(timeout)
                        .ok_or(OperationError::InvalidSpec("timeout deadline overflow"))?,
                ),
                None => None,
            },
            OperationState::Acknowledged | OperationState::Cancelled => None,
        };

        let package_names: BTreeSet<String> = spec.package_names.into_iter().collect();
        let (cell, timeout) = {
            let mut owner = lock_unpoisoned(&self.shared.owner);
            if owner.lifecycle != OwnerLifecycle::Ready {
                return Err(OperationError::OwnerStopped);
            }
            let key = self.allocate_key_locked(&mut owner)?;
            if owner.operations.contains_key(&key.token) {
                return Err(OperationError::DuplicateToken(key.token));
            }
            let timeout = deadline.map(|_| TimeoutMessage {
                user_id: self.shared.user_id,
                key,
                operation_type: spec.operation_type,
            });
            let state = match spec.initial_state {
                OperationState::Pending => CellState::Pending(PendingCallbacks { task, terminal }),
                OperationState::Acknowledged => CellState::Terminal {
                    report: OperationTerminal {
                        user_id: self.shared.user_id,
                        key,
                        cause: TerminalCause::AgentAcknowledged,
                        result: 0,
                    },
                    wait_consumed: false,
                },
                OperationState::Cancelled => CellState::Terminal {
                    report: OperationTerminal {
                        user_id: self.shared.user_id,
                        key,
                        cause: TerminalCause::Cancelled,
                        result: 0,
                    },
                    wait_consumed: false,
                },
            };
            let cell = Arc::new(OperationCell {
                key,
                owner_operation_id: spec.owner_operation_id,
                operation_type: spec.operation_type,
                package_names,
                connection_generation: spec.connection_generation,
                expected_agent,
                cleanup: spec.cleanup,
                timeout,
                state: Mutex::new(state),
                state_changed: Condvar::new(),
            });
            Self::insert_indexes_locked(&mut owner, &cell);
            (cell, timeout)
        };

        let lease = OperationLease {
            storage: self.clone(),
            cell: Arc::clone(&cell),
        };
        if let (Some(deadline), Some(message)) = (deadline, timeout) {
            if let Err(error) = self.shared.handler.schedule_timeout(deadline, message) {
                // User stop may have won after publication and already delivered UserStopped.
                // In that case registration has transferred terminal ownership and must return
                // the terminal lease rather than invite the caller to synthesize a second result.
                if Self::cell_is_terminal(&cell) {
                    return Ok(lease);
                }
                self.rollback_registration(&cell);
                return Err(error);
            }
            // An owner-local completion may race scheduling. A second exact removal prevents a
            // stale long-lived Handler message; generation checking also makes dispatch harmless.
            if !self.is_pending_exact(cell.key) {
                self.shared.handler.remove_timeout(message)?;
            }
        }

        Ok(lease)
    }

    fn allocate_key_locked(&self, owner: &mut OwnerState) -> Result<OperationKey, OperationError> {
        let generation = owner
            .next_generation
            .checked_add(1)
            .filter(|value| *value <= MAX_AIDL_GENERATION)
            .ok_or(OperationError::GenerationExhausted)?;
        for _ in 0..MAX_TOKEN_ALLOCATION_ATTEMPTS {
            owner.next_ordinal = owner.next_ordinal.wrapping_add(1);
            let random = self.shared.random.next_u32()? & 0x7fff_ff00;
            let token = (random | u32::from(owner.next_ordinal)) as i32;
            if token != 0 && !owner.operations.contains_key(&token) {
                owner.next_generation = generation;
                return Ok(OperationKey { token, generation });
            }
        }
        Err(OperationError::TokenAllocationExhausted)
    }

    fn insert_indexes_locked(owner: &mut OwnerState, cell: &Arc<OperationCell>) {
        owner.operations.insert(cell.key.token, Arc::clone(cell));
        owner
            .tokens_by_owner
            .entry(cell.owner_operation_id)
            .or_insert_with(BTreeSet::new)
            .insert(cell.key.token);
        for package in &cell.package_names {
            owner
                .tokens_by_package
                .entry(package.clone())
                .or_insert_with(BTreeSet::new)
                .insert(cell.key.token);
        }
    }

    fn remove_indexes_locked(owner: &mut OwnerState, cell: &OperationCell) {
        owner.operations.remove(&cell.key.token);
        if let Some(tokens) = owner.tokens_by_owner.get_mut(&cell.owner_operation_id) {
            tokens.remove(&cell.key.token);
            if tokens.is_empty() {
                owner.tokens_by_owner.remove(&cell.owner_operation_id);
            }
        }
        for package in &cell.package_names {
            if let Some(tokens) = owner.tokens_by_package.get_mut(package) {
                tokens.remove(&cell.key.token);
                if tokens.is_empty() {
                    owner.tokens_by_package.remove(package);
                }
            }
        }
    }

    fn rollback_registration(&self, cell: &Arc<OperationCell>) {
        let mut owner = lock_unpoisoned(&self.shared.owner);
        let current = owner.operations.get(&cell.key.token).cloned();
        if current.as_ref().map(Arc::as_ptr) != Some(Arc::as_ptr(cell)) {
            return;
        }
        {
            let mut state = lock_unpoisoned(&cell.state);
            if matches!(*state, CellState::Pending(_)) {
                *state = CellState::Detached;
                cell.state_changed.notify_all();
            }
        }
        Self::remove_indexes_locked(&mut owner, cell);
    }

    fn is_pending_exact(&self, key: OperationKey) -> bool {
        let owner = lock_unpoisoned(&self.shared.owner);
        let cell = match owner.operations.get(&key.token) {
            Some(cell) if cell.key == key => cell,
            _ => return false,
        };
        let pending = {
            let state = lock_unpoisoned(&cell.state);
            matches!(*state, CellState::Pending(_))
        };
        pending
    }

    fn cell_is_terminal(cell: &OperationCell) -> bool {
        matches!(*lock_unpoisoned(&cell.state), CellState::Terminal { .. })
    }

    pub fn num_operations(&self) -> usize {
        lock_unpoisoned(&self.shared.owner).operations.len()
    }

    pub fn is_backup_operation_in_progress(&self) -> bool {
        let owner = lock_unpoisoned(&self.shared.owner);
        owner.operations.values().any(|cell| {
            cell.operation_type == OperationType::Backup
                && matches!(*lock_unpoisoned(&cell.state), CellState::Pending(_))
        })
    }

    pub fn operation_tokens_for_package(&self, package_name: &str) -> BTreeSet<i32> {
        lock_unpoisoned(&self.shared.owner)
            .tokens_by_package
            .get(package_name)
            .cloned()
            .unwrap_or_default()
    }

    pub fn operation_tokens_for_type(&self, operation_type: OperationType) -> BTreeSet<i32> {
        let owner = lock_unpoisoned(&self.shared.owner);
        owner
            .operations
            .iter()
            .filter_map(|(token, cell)| {
                if cell.operation_type == operation_type {
                    Some(*token)
                } else {
                    None
                }
            })
            .collect()
    }

    pub fn operation_tokens_for_state(&self, requested: OperationState) -> BTreeSet<i32> {
        let owner = lock_unpoisoned(&self.shared.owner);
        owner
            .operations
            .iter()
            .filter_map(|(token, cell)| {
                let state = lock_unpoisoned(&cell.state);
                let actual = match &*state {
                    CellState::Pending(_) => Some(OperationState::Pending),
                    CellState::Terminal { report, .. } => Some(report.cause.state()),
                    CellState::Detached => None,
                };
                if actual == Some(requested) {
                    Some(*token)
                } else {
                    None
                }
            })
            .collect()
    }

    /// API-34 token lookup wait for mechanically migrated core call sites. A missing token is a
    /// fail-closed `false`, matching the Java implementation's initialized PENDING final state.
    pub fn wait_until_operation_complete(&self, token: i32) -> Result<bool, OperationError> {
        self.assert_wait_thread()?;
        let cell = lock_unpoisoned(&self.shared.owner)
            .operations
            .get(&token)
            .cloned();
        let cell = match cell {
            Some(cell) => cell,
            None => return Ok(false),
        };
        let terminal = self.wait_cell(&cell)?;
        self.remove_operation_exact(cell.key)?;
        Ok(terminal.cause.success())
    }

    fn assert_wait_thread(&self) -> Result<(), OperationError> {
        if self.shared.handler.is_current_thread()? {
            return Err(OperationError::BlockingWaitOnBackupHandler);
        }
        if self.shared.wait_threads.is_binder_thread()? {
            return Err(OperationError::BlockingWaitOnBinderThread);
        }
        Ok(())
    }

    fn wait_cell(&self, cell: &Arc<OperationCell>) -> Result<OperationTerminal, OperationError> {
        self.assert_wait_thread()?;
        let mut state = lock_unpoisoned(&cell.state);
        loop {
            match &mut *state {
                CellState::Pending(_) => {
                    state = cell
                        .state_changed
                        .wait(state)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                }
                CellState::Terminal {
                    report,
                    wait_consumed,
                } => {
                    if *wait_consumed {
                        return Err(OperationError::WaitAlreadyConsumed(cell.key));
                    }
                    *wait_consumed = true;
                    return Ok(*report);
                }
                CellState::Detached => {
                    return Err(OperationError::OperationDetached(cell.key));
                }
            }
        }
    }

    pub fn on_operation_complete(
        &self,
        key: OperationKey,
        result: i64,
    ) -> Result<bool, OperationError> {
        self.transition(key, TerminalCause::AgentAcknowledged, result, false)
    }

    /// Entry used by the typed app callback Binder. UID/PID are captured and the AMS process
    /// generation is revalidated before clearing Binder identity and entering the state machine.
    pub fn on_agent_operation_complete(
        &self,
        user_id: i32,
        key: OperationKey,
        result: i64,
    ) -> Result<bool, OperationError> {
        if user_id != self.shared.user_id {
            return Err(OperationError::WrongUser {
                expected: self.shared.user_id,
                actual: user_id,
            });
        }
        let cell = match self.lookup_exact(key) {
            Ok(cell) => cell,
            Err(OperationError::OperationMissing(_)) => return Ok(false),
            Err(error) => return Err(error),
        };
        let expected = cell
            .expected_agent
            .as_ref()
            .ok_or(OperationError::AgentIdentityMismatch)?;
        let package_name = cell
            .package_names
            .iter()
            .next()
            .ok_or(OperationError::AgentIdentityMismatch)?;
        let connection_generation = cell
            .connection_generation
            .ok_or(OperationError::AgentIdentityMismatch)?;
        let calling = self.shared.agent_identity.calling_identity()?;
        if calling.uid != expected.uid || calling.pid != expected.pid {
            return Err(OperationError::AgentIdentityMismatch);
        }
        if !self.shared.agent_identity.is_expected_agent_current(
            self.shared.user_id,
            package_name,
            connection_generation,
            expected,
        )? {
            return Err(OperationError::AgentIdentityMismatch);
        }
        let mut accepted = false;
        self.shared
            .agent_identity
            .with_cleared_calling_identity(&mut || {
                accepted = self.on_operation_complete(key, result)?;
                Ok(())
            })?;
        Ok(accepted)
    }

    pub fn cancel_operation(
        &self,
        key: OperationKey,
        cancel_all: bool,
        cause: TerminalCause,
    ) -> Result<bool, OperationError> {
        if cause == TerminalCause::AgentAcknowledged {
            return Err(OperationError::InvalidSpec(
                "cancel_operation cannot acknowledge an operation",
            ));
        }
        self.transition(key, cause, 0, cancel_all)
    }

    /// Called only by the existing Backup Handler when its typed timeout message becomes due.
    pub fn handle_timeout(&self, message: TimeoutMessage) -> Result<bool, OperationError> {
        if message.user_id != self.shared.user_id {
            return Err(OperationError::WrongUser {
                expected: self.shared.user_id,
                actual: message.user_id,
            });
        }
        if !self.shared.handler.is_current_thread()? {
            return Err(OperationError::WrongTimeoutThread);
        }
        let cell = match self.lookup_exact(message.key) {
            Ok(cell) => cell,
            Err(OperationError::OperationMissing(_)) => return Ok(false),
            Err(error) => return Err(error),
        };
        if cell.operation_type != message.operation_type || cell.timeout != Some(message) {
            return Ok(false);
        }
        self.transition(message.key, TerminalCause::TimedOut, 0, false)
    }

    fn transition(
        &self,
        key: OperationKey,
        cause: TerminalCause,
        result: i64,
        cancel_all: bool,
    ) -> Result<bool, OperationError> {
        let dispatches = {
            let mut owner = lock_unpoisoned(&self.shared.owner);
            let cell = match owner.operations.get(&key.token).cloned() {
                Some(cell) if cell.key == key => cell,
                _ => return Ok(false),
            };
            let mut state = lock_unpoisoned(&cell.state);
            let callbacks = match std::mem::replace(&mut *state, CellState::Detached) {
                CellState::Pending(callbacks) => callbacks,
                previous @ CellState::Terminal { .. } | previous @ CellState::Detached => {
                    *state = previous;
                    return Ok(false);
                }
            };
            let report = OperationTerminal {
                user_id: self.shared.user_id,
                key,
                cause,
                result,
            };
            *state = CellState::Terminal {
                report,
                wait_consumed: false,
            };
            cell.state_changed.notify_all();

            if cell.cleanup == CleanupPolicy::StorageRemoves {
                Self::remove_indexes_locked(&mut owner, &cell);
            }

            let mut dispatches = Dispatches {
                timeout: cell.timeout,
                actions: Vec::new(),
            };
            if let Some(task) = callbacks.task {
                if cause == TerminalCause::AgentAcknowledged {
                    dispatches.actions.push(Box::new(move || {
                        task.operation_complete(result);
                    }));
                } else {
                    dispatches.actions.push(Box::new(move || {
                        task.handle_cancel(cancel_all);
                    }));
                }
            }
            if let Some(terminal) = callbacks.terminal {
                dispatches.actions.push(Box::new(move || terminal(report)));
            }
            dispatches
        };
        self.dispatch_outside_lock(dispatches)?;
        Ok(true)
    }

    fn dispatch_outside_lock(&self, dispatches: Dispatches) -> Result<(), OperationError> {
        let mut first_error = None;
        if let Some(timeout) = dispatches.timeout {
            if let Err(error) = self.shared.handler.remove_timeout(timeout) {
                first_error = Some(error);
            }
        }
        for action in dispatches.actions {
            if let Err(error) = self.shared.handler.post(action) {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn lookup_exact(&self, key: OperationKey) -> Result<Arc<OperationCell>, OperationError> {
        match lock_unpoisoned(&self.shared.owner)
            .operations
            .get(&key.token)
            .cloned()
        {
            Some(cell) if cell.key == key => Ok(cell),
            _ => Err(OperationError::OperationMissing(key)),
        }
    }

    pub fn remove_operation(&self, token: i32) -> Result<bool, OperationError> {
        let key = match lock_unpoisoned(&self.shared.owner).operations.get(&token) {
            Some(cell) => cell.key,
            None => return Ok(false),
        };
        self.remove_operation_exact(key)
    }

    /// Generation-safe removal used by Native consumers. The token-only method above exists only
    /// for mechanically migrated API-34 owner paths.
    pub fn remove_operation_exact(&self, key: OperationKey) -> Result<bool, OperationError> {
        let timeout = {
            let mut owner = lock_unpoisoned(&self.shared.owner);
            let cell = match owner.operations.get(&key.token).cloned() {
                Some(cell) if cell.key == key => cell,
                _ => return Ok(false),
            };
            {
                let mut state = lock_unpoisoned(&cell.state);
                if matches!(*state, CellState::Pending(_)) {
                    *state = CellState::Detached;
                    cell.state_changed.notify_all();
                }
            }
            Self::remove_indexes_locked(&mut owner, &cell);
            cell.timeout
        };
        if let Some(timeout) = timeout {
            self.shared.handler.remove_timeout(timeout)?;
        }
        Ok(true)
    }

    pub fn cancel_owner_operation(
        &self,
        owner_operation_id: u64,
        connection_generation: Option<u64>,
        cause: TerminalCause,
    ) -> Result<usize, OperationError> {
        let cells: Vec<Arc<OperationCell>> = {
            let owner = lock_unpoisoned(&self.shared.owner);
            owner
                .tokens_by_owner
                .get(&owner_operation_id)
                .into_iter()
                .flat_map(|tokens| tokens.iter())
                .filter_map(|token| owner.operations.get(token))
                .filter(|cell| {
                    connection_generation.is_none()
                        || cell.connection_generation == connection_generation
                })
                .cloned()
                .collect()
        };
        self.cancel_cells(cells, cause, Self::cancel_all_for_cause(cause))
    }

    pub fn cancel_package_operations(
        &self,
        package_name: &str,
        connection_generation: Option<u64>,
        cause: TerminalCause,
    ) -> Result<usize, OperationError> {
        let cells: Vec<Arc<OperationCell>> = {
            let owner = lock_unpoisoned(&self.shared.owner);
            owner
                .tokens_by_package
                .get(package_name)
                .into_iter()
                .flat_map(|tokens| tokens.iter())
                .filter_map(|token| owner.operations.get(token))
                .filter(|cell| {
                    connection_generation.is_none()
                        || cell.connection_generation == connection_generation
                })
                .cloned()
                .collect()
        };
        self.cancel_cells(cells, cause, Self::cancel_all_for_cause(cause))
    }

    pub fn cancel_all_backups(&self) -> Result<usize, OperationError> {
        let cells: Vec<Arc<OperationCell>> = {
            let owner = lock_unpoisoned(&self.shared.owner);
            owner
                .operations
                .values()
                .filter(|cell| cell.operation_type == OperationType::Backup)
                .cloned()
                .collect()
        };
        self.cancel_cells(cells, TerminalCause::Cancelled, true)
    }

    fn cancel_cells(
        &self,
        cells: Vec<Arc<OperationCell>>,
        cause: TerminalCause,
        cancel_all: bool,
    ) -> Result<usize, OperationError> {
        let mut accepted = 0;
        let mut first_error = None;
        for cell in cells {
            match self.cancel_operation(cell.key, cancel_all, cause) {
                Ok(true) => accepted += 1,
                Ok(false) => {}
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(accepted),
        }
    }

    pub(crate) fn cancel_all_for_cause(cause: TerminalCause) -> bool {
        cause == TerminalCause::BinderDied
            || cause == TerminalCause::ProcessDied
            || cause == TerminalCause::UserStopped
    }

    /// Drains this user's authority before the owner Backup Handler is stopped. No new operation
    /// can register after this point. Every pending cell becomes `UserStopped`, waiters wake, all
    /// indexes/timeouts are released, and callbacks are posted in stable token order.
    pub fn stop_user(&self) -> Result<usize, OperationError> {
        let (dispatches, pending_count) = {
            let mut owner = lock_unpoisoned(&self.shared.owner);
            if owner.lifecycle == OwnerLifecycle::Stopped {
                return Ok(0);
            }
            owner.lifecycle = OwnerLifecycle::Stopped;
            let cells: Vec<Arc<OperationCell>> = owner.operations.values().cloned().collect();
            let mut all_dispatches = Vec::new();
            let mut pending_count = 0;
            for cell in &cells {
                let mut state = lock_unpoisoned(&cell.state);
                if let CellState::Pending(_) = &*state {
                    let callbacks = match std::mem::replace(&mut *state, CellState::Detached) {
                        CellState::Pending(callbacks) => callbacks,
                        previous => {
                            *state = previous;
                            continue;
                        }
                    };
                    let report = OperationTerminal {
                        user_id: self.shared.user_id,
                        key: cell.key,
                        cause: TerminalCause::UserStopped,
                        result: 0,
                    };
                    *state = CellState::Terminal {
                        report,
                        wait_consumed: false,
                    };
                    cell.state_changed.notify_all();
                    let mut actions: Vec<Box<dyn FnOnce() + Send + 'static>> = Vec::new();
                    if let Some(task) = callbacks.task {
                        actions.push(Box::new(move || task.handle_cancel(true)));
                    }
                    if let Some(terminal) = callbacks.terminal {
                        actions.push(Box::new(move || terminal(report)));
                    }
                    all_dispatches.push(Dispatches {
                        timeout: cell.timeout,
                        actions,
                    });
                    pending_count += 1;
                } else if cell.timeout.is_some() {
                    all_dispatches.push(Dispatches {
                        timeout: cell.timeout,
                        actions: Vec::new(),
                    });
                }
            }
            owner.operations.clear();
            owner.tokens_by_package.clear();
            owner.tokens_by_owner.clear();
            (all_dispatches, pending_count)
        };

        let mut first_error = None;
        for dispatch in dispatches {
            if let Err(error) = self.dispatch_outside_lock(dispatch) {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(pending_count),
        }
    }
}

impl OperationLease {
    pub fn key(&self) -> OperationKey {
        self.cell.key
    }

    pub fn wire_token(&self) -> i32 {
        self.cell.key.token
    }

    pub fn operation_generation(&self) -> u64 {
        self.cell.key.generation
    }

    pub fn wait(&self) -> Result<OperationTerminal, OperationError> {
        let report = self.storage.wait_cell(&self.cell)?;
        let _ = self.storage.remove_operation_exact(self.cell.key)?;
        Ok(report)
    }

    pub fn cancel(&self, cause: TerminalCause, cancel_all: bool) -> Result<bool, OperationError> {
        self.storage
            .cancel_operation(self.cell.key, cancel_all, cause)
    }

    /// Narrow typed-AIDL callback seam. The generated Binder stub passes the three wire fields
    /// here; no Rust ABI crosses the process boundary.
    pub fn operation_complete_from_agent(
        &self,
        target_user_id: i32,
        wire_token: i32,
        operation_generation: u64,
        result: i64,
    ) -> Result<bool, OperationError> {
        if wire_token != self.cell.key.token || operation_generation != self.cell.key.generation {
            return Ok(false);
        }
        self.storage
            .on_agent_operation_complete(target_user_id, self.cell.key, result)
    }
}

#[cfg(test)]
mod tests;
