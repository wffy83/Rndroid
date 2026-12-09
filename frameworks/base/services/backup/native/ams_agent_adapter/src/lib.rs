// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Backup-owned adapter for API-34 AMS/ApplicationThread restore-agent effects.
//!
//! The adapter contains only operation- and connection-scoped coordination. Package remains the
//! identity/policy authority, AMS remains the process/backup-target/OOM authority, Backup
//! `OperationStorage` remains the token/timeout authority, and ActivityThread remains the
//! application agent owner.
//! Every external owner is mandatory at construction; there is no default-success path.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_backup_ams_agent_adapter;
#[cfg(not(native_services_image))]
extern crate native_backup;

mod model;

pub use native_framework::native_backup_agent_framework::app_host::*;
pub use model::*;

use binder::{ParcelFileDescriptor, SpIBinder};
use crate::native_backup::{
    BackupAgentRestoreCallback, BackupAgentRestoreRequest, BackupAgentRestoreTerminal,
    BackupFullRestoreAgentEffects, BackupKeyValueStageFilter, BackupRestoreAgentRuntime,
    BackupRestoreStageCleanup, FullRestoreFileCallback, FullRestoreFileMetadata,
    FullRestoreFileTerminal, FullRestoreFileType, KeyValueRestoreStage,
};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

const SYSTEM_UID: u32 = 1_000;
const SYSTEM_PROCESS_NAME: &str = "system";

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn validate_operation_lease(lease: &dyn BackupRestoreOperationLease) -> Result<(), String> {
    if lease.wire_token() <= 0
        || lease.operation_generation() == 0
        || lease.operation_generation() > i64::MAX as u64
    {
        return Err("Backup OperationStorage returned an invalid app wire identity".to_owned());
    }
    Ok(())
}

/// Current owner facts that are intentionally absent from Backup's eligibility snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentRestorePolicyFacts {
    pub package: AgentPackageFacts,
    /// Exact current excluded-key list passed to `doRestoreWithExcludedKeys` after Backup has
    /// removed those entities from the staged stream.
    pub excluded_restore_keys: Vec<String>,
    /// `false` for restore-at-install/single-package restore; `true` for the full-system queue.
    pub full_system_restore: bool,
}

/// Immutable Backup-core identity cut for one app-agent backup operation.
///
/// Package/eligibility authority resolves the live facts again immediately before binding.  The
/// core snapshot prevents a package or UID substitution between task selection and dispatch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupAgentBackupRequest {
    /// Backup-owned task/operation identifier; never a Binder token or connection generation.
    pub owner_operation_id: u64,
    pub user_id: i32,
    pub package_name: String,
    pub package_uid: u32,
    pub backup_destination: AgentBackupDestination,
}

impl BackupAgentBackupRequest {
    fn validate(&self) -> Result<(), String> {
        if self.owner_operation_id == 0
            || self.user_id < 0
            || self.package_name.is_empty()
            || self.package_uid > i32::MAX as u32
        {
            return Err("Backup agent backup request identity is invalid".to_owned());
        }
        Ok(())
    }
}

/// Current Package/eligibility facts consumed immediately before an app-agent backup bind.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentBackupPolicyFacts {
    pub package: AgentPackageFacts,
    /// API-34 incremental/key-value eligibility after Package/User/backup policy checks.
    pub key_value_eligible: bool,
    /// API-34 full-backup eligibility after Package/User/backup policy checks.
    pub full_backup_eligible: bool,
}

/// Package and Backup policy facts queried immediately before every backup-agent bind.
pub trait BackupAgentBackupFactsSource: Send + Sync + 'static {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    fn resolve_agent_backup_facts(
        &self,
        request: &BackupAgentBackupRequest,
    ) -> Result<AgentBackupPolicyFacts, String>;
}

/// One exact caller-selected timeout from a generation-bound BackupConfig snapshot.
///
/// This adapter deliberately has no backup timeout defaults: KeyValueBackupTask, full preflight,
/// full stream, shared-storage, and quota-notification callers carry their own selected deadline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupAgentOperationDeadline {
    pub config_generation: u64,
    pub timeout_millis: u64,
}

impl BackupAgentOperationDeadline {
    fn validate(self) -> Result<(), String> {
        if self.config_generation == 0 || self.timeout_millis == 0 {
            return Err(
                "Backup agent operation requires a generation-bound nonzero timeout".to_owned(),
            );
        }
        Ok(())
    }
}

/// Exactly-once result forwarded from the shared Backup OperationStorage/Handler.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupAgentBackupTerminal {
    pub config_generation: u64,
    pub connection_generation: u64,
    pub operation_generation: u64,
    pub result: i64,
    pub cause: OperationTerminalCause,
}

pub type BackupAgentBackupCallback = Box<dyn FnOnce(BackupAgentBackupTerminal) + Send + 'static>;

/// Package and Backup policy facts queried immediately before every agent bind.
pub trait BackupAgentRestoreFactsSource: Send + Sync + 'static {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    fn resolve_agent_restore_facts(
        &self,
        request: &BackupAgentRestoreRequest,
    ) -> Result<AgentRestorePolicyFacts, String>;
}

/// Live `Settings.Global.BACKUP_AGENT_TIMEOUT_PARAMETERS` projection.
pub trait BackupAgentTimeoutSource: Send + Sync + 'static {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;
    fn restore_agent_timeout_millis(&self, package_uid: u32) -> Result<u64, String>;
    fn restore_finished_timeout_millis(&self) -> Result<u64, String>;
}

/// Sorted app-agent descriptors produced by Backup's API-34 `KeyValueAdbRestoreEngine` owner.
pub struct PreparedAdbKeyValueRestore {
    pub data: ParcelFileDescriptor,
    pub new_state: ParcelFileDescriptor,
    pub cleanup: Box<dyn BackupRestoreStageCleanup>,
}

pub type PreparedAdbKeyValueRestoreCallback =
    Box<dyn FnOnce(Result<PreparedAdbKeyValueRestore, String>) + Send + 'static>;

/// Required input transferred to Backup's API-34 ADB key/value staging owner.
pub struct BackupAdbKeyValueRestorePrepareInput {
    pub user_id: i32,
    pub owner_operation_id: u64,
    pub package_name: String,
    pub size: u64,
    pub file_type: FullRestoreFileType,
    pub mode: u64,
    pub modified_time_seconds: u64,
    pub input: ParcelFileDescriptor,
    pub terminal: PreparedAdbKeyValueRestoreCallback,
}

/// Backup-owned ADB key/value tar extraction and lexical-key sorting seam.
///
/// Its implementation owns the exact per-user Backup data paths and the API-34 transient
/// `restore-key-value-runner` execution slot. The adapter never parses/copies those bytes and does
/// not create a replacement thread. `Ok` transfers the input descriptor and guarantees one
/// callback; `Err` occurs before ownership transfer.
pub trait BackupAdbKeyValueRestoreStager: Send + Sync + 'static {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    fn start_prepare(&self, input: BackupAdbKeyValueRestorePrepareInput) -> Result<(), String>;

    fn stop_user(&self, user_id: i32) -> Result<(), String>;
}

/// Immediate AMS acceptance of one asynchronous bind.
///
/// Every field is copied from the one current `ProcessRecord`/`BackupRecord` publication. The
/// application-thread Binder is the canonical Binder retained by that ProcessRecord, not an
/// endpoint supplied by Backup or by the app-agent callback.
#[derive(Clone)]
pub struct ActivityManagerAgentBindAcceptance {
    pub spec: AgentBindSpec,
    pub package_generation: u64,
    pub process_id: i32,
    pub process_uid: u32,
    pub process_name: String,
    pub process_package_names: Vec<String>,
    pub process_start_sequence: u64,
    pub process_attached: bool,
    pub application_thread: SpIBinder,
}

impl ActivityManagerAgentBindAcceptance {
    fn validate_for(&self, request: &AgentBindRequest) -> Result<(), String> {
        self.spec.validate()?;
        if !self.spec.matches_request(request) {
            return Err("AMS accepted a Backup agent bind for another request".to_owned());
        }
        if self.package_generation == 0
            || self.package_generation > i64::MAX as u64
            || self.process_id <= 0
            || !self.process_attached
            || self.process_uid != self.spec.package.package_uid
            || self.process_name != self.spec.package.process_name
            || !self
                .process_package_names
                .iter()
                .any(|package| package == &self.spec.package.package_name)
        {
            return Err("AMS returned a stale or unattached Backup agent process".to_owned());
        }
        if self.process_start_sequence == 0 {
            let own_pid = i32::try_from(std::process::id())
                .map_err(|_| "system_server PID exceeds Android int".to_owned())?;
            if self.process_uid != SYSTEM_UID
                || self.spec.package.package_uid != SYSTEM_UID
                || self.process_name != SYSTEM_PROCESS_NAME
                || self.process_id != own_pid
            {
                return Err(
                    "Only the canonical attached system ProcessRecord may use startSeq zero"
                        .to_owned(),
                );
            }
        }
        Ok(())
    }
}

/// One AMS-owned binding to its current per-user `BackupRecord` target after create callback.
pub struct ActivityManagerAgentBinding {
    pub spec: AgentBindSpec,
    pub package_generation: u64,
    pub process_id: i32,
    pub process_uid: u32,
    pub process_name: String,
    pub process_package_names: Vec<String>,
    pub process_start_sequence: u64,
    pub application_thread: SpIBinder,
    pub endpoint: Arc<dyn NativeBackupAgentEndpoint>,
}

impl ActivityManagerAgentBinding {
    fn from_acceptance(
        acceptance: ActivityManagerAgentBindAcceptance,
        endpoint: Arc<dyn NativeBackupAgentEndpoint>,
    ) -> Self {
        Self {
            spec: acceptance.spec,
            package_generation: acceptance.package_generation,
            process_id: acceptance.process_id,
            process_uid: acceptance.process_uid,
            process_name: acceptance.process_name,
            process_package_names: acceptance.process_package_names,
            process_start_sequence: acceptance.process_start_sequence,
            application_thread: acceptance.application_thread,
            endpoint,
        }
    }
}

/// Generation-bound Backup capability retained by AMS's current BackupRecord.
///
/// AMS invokes these methods only after validating the ActivityThread caller against its current
/// PID, UID, startSeq, package generation and canonical application-thread Binder. Implementations
/// must still correlate the generation/package/user with the immediate acceptance before exposing
/// the agent endpoint to a Backup task.
pub trait ActivityManagerBackupAgentConnectionCallback: Send + Sync + 'static {
    fn agent_created(
        &self,
        connection_generation: u64,
        target_user_id: i32,
        package_name: &str,
        application_thread: SpIBinder,
        endpoint: Arc<dyn NativeBackupAgentEndpoint>,
    );

    fn agent_create_failed(
        &self,
        connection_generation: u64,
        target_user_id: i32,
        package_name: &str,
        application_thread: SpIBinder,
        detail: String,
    );

    fn agent_disconnected(
        &self,
        connection_generation: u64,
        target_user_id: i32,
        package_name: &str,
        application_thread: SpIBinder,
    );
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AgentTeardownPolicy {
    /// Destroy/unbind without a package-process kill. This covers incremental backup and
    /// single-package restore-at-install paths that retain their ordinary host process.
    UnbindOnly,
    /// Destroy/unbind and kill the Package/AMS-authorized non-core full backup/restore target.
    KillNonCore,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClearDataReason {
    BeforeRestoreKeepSystemState,
    AfterFailedRestore,
}

/// AMS owner seam. Its implementation must use the one real AMS lock/ProcessRecord/BackupRecord,
/// not an adapter-side process table.
pub trait ActivityManagerBackupAgentAuthority: Send + Sync + 'static {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    /// Performs the AMS-owned permission, Package, process, BackupRecord, OOM and canonical
    /// ActivityThread create publication, then returns immediately. AMS never waits for create and
    /// never accepts a timeout parameter; all three terminal callbacks are asynchronous.
    fn begin_bind(
        &self,
        request: AgentBindRequest,
        callback: Arc<dyn ActivityManagerBackupAgentConnectionCallback>,
    ) -> Result<ActivityManagerAgentBindAcceptance, String>;

    /// API-34 bind failure/timeout cleanup. AMS clears its current per-user target and the global
    /// JobScheduler backing-UID authority; Backup invokes this only after leaving its connect lock.
    fn clear_pending_backup(&self, user_id: i32) -> Result<(), String>;

    /// Routes through API-34 `clearApplicationUserData`, including force-stop, Package clear,
    /// keep-system-state effects, completion observer, and the 30-second Backup wait.
    fn clear_application_user_data_for_restore(
        &self,
        facts: &AgentRestorePolicyFacts,
        reason: ClearDataReason,
        timeout_millis: u64,
    ) -> Result<(), String>;

    /// Under AMS ownership: reset full-backup/restricted bookkeeping, update OOM, schedule
    /// ActivityThread destroy, remove backing UID, delete the exact backup target, then optionally
    /// kill by process-name/UID outside the lock.
    fn teardown_backup_agent(
        &self,
        binding: Arc<ActivityManagerAgentBinding>,
        policy: AgentTeardownPolicy,
    ) -> Result<(), String>;

    /// Cancels AMS's exact current target and process bookkeeping for a stopped user.
    fn stop_user(&self, user_id: i32) -> Result<(), String>;
}

/// Cancellation handle for one bind timeout posted on the existing per-user Backup Handler.
pub trait BackupAgentBindTimeoutHandle: Send + Sync + 'static {
    fn cancel(&self);
}

/// Existing per-user Backup Handler seam used only by Handler-owned asynchronous bind consumers.
///
/// Worker-owned key/value/full paths use the API-34 ten-second connect-lock wait directly. This
/// seam creates no thread: production posts both continuations and delayed timeout messages on the
/// one Backup Handler that already owns the restore state machine.
pub trait BackupAgentBindScheduler: Send + Sync + 'static {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    fn post(&self, user_id: i32, task: Box<dyn FnOnce() + Send + 'static>) -> Result<(), String>;

    fn post_delayed(
        &self,
        user_id: i32,
        delay_millis: u64,
        task: Box<dyn FnOnce() + Send + 'static>,
    ) -> Result<Arc<dyn BackupAgentBindTimeoutHandle>, String>;
}

type AgentBindTerminal = Box<dyn FnOnce(PendingAgentBindResult) + Send + 'static>;

enum PendingAgentBindEvent {
    Created {
        connection_generation: u64,
        application_thread: SpIBinder,
        endpoint: Arc<dyn NativeBackupAgentEndpoint>,
    },
    Failed {
        connection_generation: u64,
        application_thread: SpIBinder,
        detail: String,
    },
    Disconnected {
        connection_generation: u64,
        application_thread: SpIBinder,
    },
}

#[derive(Clone)]
enum PendingAgentBindResult {
    Connected(Arc<ActivityManagerAgentBinding>),
    Failed { detail: String, timed_out: bool },
}

impl PendingAgentBindResult {
    fn into_result(self) -> Result<Arc<ActivityManagerAgentBinding>, String> {
        match self {
            Self::Connected(binding) => Ok(binding),
            Self::Failed { detail, .. } => Err(detail),
        }
    }

    fn failed(&self) -> bool {
        matches!(self, Self::Failed { .. })
    }
}

struct PendingAgentBindState {
    acceptance: Option<ActivityManagerAgentBindAcceptance>,
    event: Option<PendingAgentBindEvent>,
    result: Option<PendingAgentBindResult>,
    terminal: Option<AgentBindTerminal>,
    timeout: Option<Arc<dyn BackupAgentBindTimeoutHandle>>,
    pending_disconnect_generation: Option<u64>,
    pending_disconnect_application_thread: Option<SpIBinder>,
    disconnect_dispatched: bool,
}

/// Backup-owned equivalent of API-34's `mAgentConnectLock` state for one generation.
///
/// The capability is constructed before calling AMS, so an already-attached process cannot race
/// an early create callback past the pending state. It is never stored in AMS except as the exact
/// generation-bound callback capability.
struct PendingAgentBind {
    request: AgentBindRequest,
    owner_operation_id: u64,
    activity_manager: Arc<dyn ActivityManagerBackupAgentAuthority>,
    scheduler: Option<Arc<dyn BackupAgentBindScheduler>>,
    adapter: Weak<NativeBackupAgentEffectsAdapter>,
    state: Mutex<PendingAgentBindState>,
    connected: Condvar,
}

impl PendingAgentBind {
    fn new_blocking(
        request: AgentBindRequest,
        owner_operation_id: u64,
        activity_manager: Arc<dyn ActivityManagerBackupAgentAuthority>,
        adapter: Weak<NativeBackupAgentEffectsAdapter>,
    ) -> Arc<Self> {
        Arc::new(Self {
            request,
            owner_operation_id,
            activity_manager,
            scheduler: None,
            adapter,
            state: Mutex::new(PendingAgentBindState {
                acceptance: None,
                event: None,
                result: None,
                terminal: None,
                timeout: None,
                pending_disconnect_generation: None,
                pending_disconnect_application_thread: None,
                disconnect_dispatched: false,
            }),
            connected: Condvar::new(),
        })
    }

    fn new_async(
        request: AgentBindRequest,
        owner_operation_id: u64,
        activity_manager: Arc<dyn ActivityManagerBackupAgentAuthority>,
        scheduler: Arc<dyn BackupAgentBindScheduler>,
        adapter: Weak<NativeBackupAgentEffectsAdapter>,
        terminal: AgentBindTerminal,
    ) -> Arc<Self> {
        Arc::new(Self {
            request,
            owner_operation_id,
            activity_manager,
            scheduler: Some(scheduler),
            adapter,
            state: Mutex::new(PendingAgentBindState {
                acceptance: None,
                event: None,
                result: None,
                terminal: Some(terminal),
                timeout: None,
                pending_disconnect_generation: None,
                pending_disconnect_application_thread: None,
                disconnect_dispatched: false,
            }),
            connected: Condvar::new(),
        })
    }

    fn callback_identity_matches(
        &self,
        connection_generation: u64,
        target_user_id: i32,
        package_name: &str,
    ) -> bool {
        connection_generation != 0
            && connection_generation <= i64::MAX as u64
            && target_user_id == self.request.package.target_user_id
            && package_name == self.request.package.package_name
    }

    fn resolve_locked(&self, state: &mut PendingAgentBindState) {
        if state.result.is_some() {
            return;
        }
        let (Some(acceptance), Some(event)) = (state.acceptance.clone(), state.event.take()) else {
            return;
        };
        let (event_generation, event_application_thread) = match &event {
            PendingAgentBindEvent::Created {
                connection_generation,
                application_thread,
                ..
            }
            | PendingAgentBindEvent::Failed {
                connection_generation,
                application_thread,
                ..
            }
            | PendingAgentBindEvent::Disconnected {
                connection_generation,
                application_thread,
            } => (*connection_generation, application_thread),
        };
        if event_generation != acceptance.spec.connection_generation
            || event_application_thread != &acceptance.application_thread
        {
            // A stale callback may race the immediate acceptance. It does not terminalize or
            // occupy the current generation's one callback slot.
            return;
        }
        let result = match event {
            PendingAgentBindEvent::Created { endpoint, .. } => {
                PendingAgentBindResult::Connected(Arc::new(
                    ActivityManagerAgentBinding::from_acceptance(acceptance, endpoint),
                ))
            }
            PendingAgentBindEvent::Failed { detail, .. } => PendingAgentBindResult::Failed {
                detail,
                timed_out: false,
            },
            PendingAgentBindEvent::Disconnected { .. } => PendingAgentBindResult::Failed {
                detail: format!(
                    "Backup agent {} disconnected while binding",
                    self.request.package.package_name
                ),
                timed_out: false,
            },
        };
        state.result = Some(result);
    }

    fn publish_acceptance(
        self: &Arc<Self>,
        acceptance: ActivityManagerAgentBindAcceptance,
    ) -> Result<(), String> {
        acceptance.validate_for(&self.request)?;
        let timeout_to_cancel = {
            let mut state = lock_unpoisoned(&self.state);
            if state.acceptance.is_some() {
                return Err("AMS published duplicate Backup bind acceptance".to_owned());
            }
            state.acceptance = Some(acceptance);
            self.resolve_locked(&mut state);
            if state.result.is_some() {
                state.timeout.take()
            } else {
                None
            }
        };
        if let Some(timeout) = timeout_to_cancel {
            timeout.cancel();
        }
        self.dispatch_accepted_disconnect();
        self.connected.notify_all();
        self.dispatch_async_terminal();
        Ok(())
    }

    fn fail_pending(self: &Arc<Self>, detail: String) {
        {
            let mut state = lock_unpoisoned(&self.state);
            if state.result.is_some() {
                return;
            }
            state.result = Some(PendingAgentBindResult::Failed {
                detail,
                timed_out: false,
            });
            self.connected.notify_all();
        }
        self.dispatch_async_terminal();
    }

    fn arm_async_timeout(self: &Arc<Self>) -> Result<(), String> {
        let scheduler = self
            .scheduler
            .as_ref()
            .ok_or_else(|| "blocking Backup bind cannot arm a Handler timeout".to_owned())?
            .clone();
        if lock_unpoisoned(&self.state).result.is_some() {
            return Ok(());
        }
        let weak = Arc::downgrade(self);
        let handle = scheduler.post_delayed(
            self.request.package.target_user_id,
            BIND_TIMEOUT_MILLIS,
            Box::new(move || {
                if let Some(pending) = weak.upgrade() {
                    pending.timeout_on_backup_handler();
                }
            }),
        )?;
        let cancel = {
            let mut state = lock_unpoisoned(&self.state);
            if state.result.is_some() {
                true
            } else {
                state.timeout = Some(handle.clone());
                false
            }
        };
        if cancel {
            handle.cancel();
        }
        Ok(())
    }

    fn timeout_on_backup_handler(self: &Arc<Self>) {
        let terminal = {
            let mut state = lock_unpoisoned(&self.state);
            if state.result.is_some() {
                return;
            }
            state.result = Some(PendingAgentBindResult::Failed {
                detail: format!(
                    "Timeout waiting for Backup agent {}",
                    self.request.package.package_name
                ),
                timed_out: true,
            });
            let _ = state.timeout.take();
            self.connected.notify_all();
            let result = state.result.clone().expect("bind timeout result");
            state.terminal.take().map(|terminal| (terminal, result))
        };
        let _ = self
            .activity_manager
            .clear_pending_backup(self.request.package.target_user_id);
        if let Some(adapter) = self.adapter.upgrade() {
            adapter.remove_pending_bind(self.request.package.target_user_id, self);
        }
        if let Some((terminal, result)) = terminal {
            terminal(result);
        }
    }

    fn wait_for_worker(&self) -> Result<Arc<ActivityManagerAgentBinding>, String> {
        let deadline = Instant::now() + Duration::from_millis(BIND_TIMEOUT_MILLIS);
        let result = {
            let mut state = lock_unpoisoned(&self.state);
            loop {
                if let Some(result) = state.result.clone() {
                    break result;
                }
                let now = Instant::now();
                if now >= deadline {
                    let result = PendingAgentBindResult::Failed {
                        detail: format!(
                            "Timeout waiting for Backup agent {}",
                            self.request.package.package_name
                        ),
                        timed_out: true,
                    };
                    state.result = Some(result.clone());
                    break result;
                }
                let remaining = deadline.saturating_duration_since(now);
                let waited = self
                    .connected
                    .wait_timeout(state, remaining)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state = waited.0;
            }
        };
        let result = result.into_result();
        if let Some(adapter) = self.adapter.upgrade() {
            adapter.remove_pending_bind(self.request.package.target_user_id, self);
        }
        if result.is_err() {
            self.activity_manager
                .clear_pending_backup(self.request.package.target_user_id)?;
        }
        result
    }

    fn dispatch_async_terminal(self: &Arc<Self>) {
        let Some(scheduler) = self.scheduler.as_ref().cloned() else {
            return;
        };
        let delivery = {
            let mut state = lock_unpoisoned(&self.state);
            let (Some(result), Some(terminal)) = (state.result.clone(), state.terminal.take()) else {
                return;
            };
            let timeout = state.timeout.take();
            (result, terminal, timeout)
        };
        if let Some(timeout) = delivery.2 {
            timeout.cancel();
        }
        if let Some(adapter) = self.adapter.upgrade() {
            adapter.remove_pending_bind(self.request.package.target_user_id, self);
        }
        let activity_manager = Arc::clone(&self.activity_manager);
        let user_id = self.request.package.target_user_id;
        let post_result = scheduler.post(
            user_id,
            Box::new(move || {
                if delivery.0.failed() {
                    let _ = activity_manager.clear_pending_backup(user_id);
                }
                (delivery.1)(delivery.0);
            }),
        );
        if post_result.is_err() {
            let _ = self.activity_manager.clear_pending_backup(user_id);
        }
    }

    fn receive_event(self: &Arc<Self>, event: PendingAgentBindEvent) {
        let timeout_to_cancel = {
            let mut state = lock_unpoisoned(&self.state);
            if state.result.is_some() || state.event.is_some() {
                return;
            }
            state.event = Some(event);
            self.resolve_locked(&mut state);
            self.connected.notify_all();
            if state.result.is_some() {
                state.timeout.take()
            } else {
                None
            }
        };
        if let Some(timeout) = timeout_to_cancel {
            timeout.cancel();
        }
        self.dispatch_async_terminal();
    }

    fn receive_disconnect(
        self: &Arc<Self>,
        connection_generation: u64,
        target_user_id: i32,
        package_name: &str,
        application_thread: SpIBinder,
    ) {
        let timeout_to_cancel = {
            let mut state = lock_unpoisoned(&self.state);
            state.pending_disconnect_generation = Some(connection_generation);
            state.pending_disconnect_application_thread = Some(application_thread.clone());
            if state.result.is_none() && state.event.is_none() {
                state.event = Some(PendingAgentBindEvent::Disconnected {
                    connection_generation,
                    application_thread: application_thread.clone(),
                });
                self.resolve_locked(&mut state);
            }
            if state.result.is_some() {
                state.timeout.take()
            } else {
                None
            }
        };
        // API 34 starts its exact temporary cancellation thread before waking the connect waiter.
        self.dispatch_disconnect(
            target_user_id,
            package_name,
            connection_generation,
            application_thread,
        );
        if let Some(timeout) = timeout_to_cancel {
            timeout.cancel();
        }
        self.connected.notify_all();
        self.dispatch_async_terminal();
    }

    fn cancel_from_backup(self: &Arc<Self>, detail: &str) {
        let timeout_to_cancel = {
            let mut state = lock_unpoisoned(&self.state);
            if state.result.is_some() {
                return;
            }
            state.result = Some(PendingAgentBindResult::Failed {
                detail: detail.to_owned(),
                timed_out: false,
            });
            state.timeout.take()
        };
        if let Some(timeout) = timeout_to_cancel {
            timeout.cancel();
        }
        self.connected.notify_all();
        self.dispatch_async_terminal();
    }

    fn dispatch_disconnect(
        self: &Arc<Self>,
        user_id: i32,
        package_name: &str,
        generation: u64,
        application_thread: SpIBinder,
    ) {
        {
            let mut state = lock_unpoisoned(&self.state);
            state.pending_disconnect_generation = Some(generation);
            state.pending_disconnect_application_thread = Some(application_thread.clone());
            if state.disconnect_dispatched
                || state
                    .acceptance
                    .as_ref()
                    .map(|acceptance| acceptance.spec.connection_generation)
                    != Some(generation)
                || state
                    .acceptance
                    .as_ref()
                    .map(|acceptance| &acceptance.application_thread)
                    != Some(&application_thread)
            {
                return;
            }
            state.disconnect_dispatched = true;
        }
        let adapter = self.adapter.clone();
        let package_name = package_name.to_owned();
        let _ = std::thread::Builder::new()
            .name("agent-disconnected".to_owned())
            .spawn(move || {
                if let Some(adapter) = adapter.upgrade() {
                    let _ = adapter.agent_died(user_id, &package_name, generation, false);
                }
            });
    }

    fn dispatch_accepted_disconnect(self: &Arc<Self>) {
        let pending = {
            let state = lock_unpoisoned(&self.state);
            state.pending_disconnect_generation.zip(
                state
                    .pending_disconnect_application_thread
                    .as_ref()
                    .cloned(),
            )
        };
        if let Some((generation, application_thread)) = pending {
            self.dispatch_disconnect(
                self.request.package.target_user_id,
                &self.request.package.package_name,
                generation,
                application_thread,
            );
        }
    }
}

struct PendingAgentBindCallback {
    pending: Arc<PendingAgentBind>,
}

impl ActivityManagerBackupAgentConnectionCallback for PendingAgentBindCallback {
    fn agent_created(
        &self,
        connection_generation: u64,
        target_user_id: i32,
        package_name: &str,
        application_thread: SpIBinder,
        endpoint: Arc<dyn NativeBackupAgentEndpoint>,
    ) {
        let pending = &self.pending;
        if !pending.callback_identity_matches(connection_generation, target_user_id, package_name) {
            return;
        }
        pending.receive_event(PendingAgentBindEvent::Created {
            connection_generation,
            application_thread,
            endpoint,
        });
    }

    fn agent_create_failed(
        &self,
        connection_generation: u64,
        target_user_id: i32,
        package_name: &str,
        application_thread: SpIBinder,
        detail: String,
    ) {
        let pending = &self.pending;
        if pending.callback_identity_matches(connection_generation, target_user_id, package_name) {
            pending.receive_event(PendingAgentBindEvent::Failed {
                connection_generation,
                application_thread,
                detail,
            });
        }
    }

    fn agent_disconnected(
        &self,
        connection_generation: u64,
        target_user_id: i32,
        package_name: &str,
        application_thread: SpIBinder,
    ) {
        let pending = &self.pending;
        if !pending.callback_identity_matches(connection_generation, target_user_id, package_name) {
            return;
        }
        pending.receive_disconnect(
            connection_generation,
            target_user_id,
            package_name,
            application_thread,
        );
    }
}

/// Backup `OperationStorage` terminal. Generation is adapter wire hardening; the operation token
/// remains the API-34 random signed int exposed to the app.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupOperationTerminal {
    pub wire_token: i32,
    pub operation_generation: u64,
    pub cause: OperationTerminalCause,
    /// Exact callback result retained by OperationStorage. This is `RESULT_ERROR` for failed
    /// key/value/quota calls, zero for full stream completion, and the measured signed-long size
    /// for `doMeasureFullBackup()`; it must not be reconstructed from the terminal cause.
    pub result: i64,
}

pub type BackupOperationTerminalCallback =
    Box<dyn FnOnce(BackupOperationTerminal) + Send + 'static>;

/// Registration returned by the real per-user Backup `OperationStorage`/Handler authority.
pub trait BackupRestoreOperationLease:
    BackupAgentOperationCallback + Send + Sync + 'static
{
    fn wire_token(&self) -> i32;
    fn operation_generation(&self) -> u64;

    /// Typed callback Binder passed to the app endpoint. Its stub captures calling UID/PID before
    /// clearing identity, matches the bound package UID and AMS process generation, and only then
    /// enters OperationStorage. This explicit accessor also avoids Rust trait-object upcasting,
    /// unavailable in the product's Rust 1.68 toolchain.
    fn callback_endpoint(&self) -> Arc<dyn BackupAgentOperationCallback>;

    /// Transitions only the exact pending token and, for an asynchronous registration, schedules
    /// its terminal callback exactly once. Implementations retain TIMEOUT long enough for a
    /// synchronous waiter and reject an ACK after timeout or a duplicate ACK.
    fn cancel(&self, cause: OperationTerminalCause) -> Result<(), String>;

    /// Used by full-file/restore-finished feeder threads, never Backup's Handler or Binder pool.
    fn wait(&self) -> Result<BackupOperationTerminal, String>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackupAgentOperationKind {
    /// Waiting for an app agent callback while performing backup.
    BackupWait,
    /// Waiting for an app agent callback while performing restore.
    RestoreWait,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupOperationSpec {
    pub owner_operation_id: u64,
    pub user_id: i32,
    pub package_name: String,
    pub connection_generation: u64,
    /// API-34 `OperationStorage.OpType` for this agent wait. Whole-task `BACKUP` operations are
    /// registered directly by Backup core and therefore are deliberately absent from this type.
    pub operation_kind: BackupAgentOperationKind,
    pub timeout_millis: u64,
}

/// Backup-owned operation/token/timeout authority. It attaches no thread: timeout messages use
/// the existing per-user Backup Handler, and process/Binder death is delivered through AMS.
/// Implementations must preserve `BackupOperationSpec::operation_kind` exactly when registering
/// the wait; substituting a fixed kind would route timeouts to the wrong API-34 Handler message.
pub trait BackupRestoreOperationAuthority: Send + Sync + 'static {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    fn begin_async(
        &self,
        spec: BackupOperationSpec,
        terminal: BackupOperationTerminalCallback,
    ) -> Result<Arc<dyn BackupRestoreOperationLease>, String>;

    fn begin_blocking(
        &self,
        spec: BackupOperationSpec,
    ) -> Result<Arc<dyn BackupRestoreOperationLease>, String>;

    fn cancel_owner_operation(
        &self,
        user_id: i32,
        owner_operation_id: u64,
        connection_generation: Option<u64>,
        cause: OperationTerminalCause,
    ) -> Result<(), String>;

    /// API-34 `agentDisconnected`: cancels every token currently associated with this exact
    /// package/connection generation. The adapter invokes this from API-34's one-off
    /// `agent-disconnected` thread, after the connect-lock terminal is published and outside AMS.
    fn cancel_package_operations(
        &self,
        user_id: i32,
        package_name: &str,
        connection_generation: u64,
        cause: OperationTerminalCause,
    ) -> Result<(), String>;

    fn stop_user(&self, user_id: i32) -> Result<(), String>;
}

/// Descriptor and transport facts for API-34 `IBackupAgent.doBackup`.
///
/// The caller transfers all three descriptors to this invocation.  A real Binder facade must dup
/// its inbound descriptors before constructing this value on a same-process dispatch; the backup
/// task retains separately owned state/stage descriptors for its own cleanup transaction.
pub struct AgentKeyValueBackupInput {
    pub old_state: ParcelFileDescriptor,
    pub data: ParcelFileDescriptor,
    pub new_state: ParcelFileDescriptor,
    pub quota_bytes: i64,
    pub transport_flags: i32,
}

/// Descriptor and transport facts for API-34 `IBackupAgent.doFullBackup`.
pub struct AgentFullBackupInput {
    pub data: ParcelFileDescriptor,
    pub quota_bytes: i64,
    pub transport_flags: i32,
}

/// Transport facts for API-34 `IBackupAgent.doMeasureFullBackup`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AgentMeasureFullBackupInput {
    pub quota_bytes: i64,
    pub transport_flags: i32,
}

/// Transport facts for API-34 `IBackupAgent.doQuotaExceeded`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AgentQuotaExceededInput {
    pub backup_data_bytes: i64,
    pub quota_bytes: i64,
}

/// One exact AMS-issued app-agent binding retained by a Core backup task.
///
/// This is a lease over the existing AMS target and OperationStorage, not a registry or a source
/// of connection identities.  Callers must finish or cancel it in their task finally path.
pub trait BackupAgentBackupSession: Send + Sync + 'static {
    fn connection_generation(&self) -> u64;

    fn start_key_value_backup(
        &self,
        deadline: BackupAgentOperationDeadline,
        input: AgentKeyValueBackupInput,
        terminal: BackupAgentBackupCallback,
    ) -> Result<(), String>;

    fn start_full_backup_measure(
        &self,
        deadline: BackupAgentOperationDeadline,
        input: AgentMeasureFullBackupInput,
        terminal: BackupAgentBackupCallback,
    ) -> Result<(), String>;

    fn start_full_backup(
        &self,
        deadline: BackupAgentOperationDeadline,
        input: AgentFullBackupInput,
        terminal: BackupAgentBackupCallback,
    ) -> Result<(), String>;

    fn start_quota_exceeded(
        &self,
        deadline: BackupAgentOperationDeadline,
        input: AgentQuotaExceededInput,
        terminal: BackupAgentBackupCallback,
    ) -> Result<(), String>;

    /// Ends a successful task after its final agent wait.  Any still-pending exact operation is
    /// terminally cancelled before AMS unbind/kill, so a late callback cannot target a new task.
    fn finish(&self) -> Result<(), String>;

    /// Terminal cancellation path for transport failure, task cancellation, or caller teardown.
    fn cancel(&self) -> Result<(), String>;
}

/// Backup-side API-34 agent facet consumed by future key/value and full task state machines.
///
/// All methods are mandatory and return only real AMS/Package/OperationStorage-backed leases.
/// There is no fallback agent, optional dependency, or synthetic task completion path.
pub trait BackupAgentBackupRuntime: Send + Sync + 'static {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    fn bind_key_value_backup_agent(
        &self,
        request: BackupAgentBackupRequest,
    ) -> Result<Arc<dyn BackupAgentBackupSession>, String>;

    fn bind_full_backup_agent(
        &self,
        request: BackupAgentBackupRequest,
    ) -> Result<Arc<dyn BackupAgentBackupSession>, String>;

    /// Cancels only the exact Backup-owned pending connect latch. A worker blocked in the fixed
    /// ten-second wait wakes and performs API-34 clearPendingBackup before returning failure.
    fn cancel_pending_agent_bind(
        &self,
        user_id: i32,
        owner_operation_id: u64,
    ) -> Result<(), String>;
}

/// Mandatory production dependencies. No constructor creates a manager, Handler, executor or
/// replacement state authority.
pub struct NativeBackupAgentAdapterDependencies {
    pub facts: Arc<dyn BackupAgentRestoreFactsSource>,
    pub backup_facts: Arc<dyn BackupAgentBackupFactsSource>,
    pub timeouts: Arc<dyn BackupAgentTimeoutSource>,
    pub activity_manager: Arc<dyn ActivityManagerBackupAgentAuthority>,
    pub bind_scheduler: Arc<dyn BackupAgentBindScheduler>,
    pub operations: Arc<dyn BackupRestoreOperationAuthority>,
    pub adb_key_value: Arc<dyn BackupAdbKeyValueRestoreStager>,
}

struct FullAgentSession {
    facts: AgentRestorePolicyFacts,
    binding: Arc<ActivityManagerAgentBinding>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum BackupAgentSessionKind {
    KeyValue,
    Full,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct BackupAgentSessionKey {
    user_id: i32,
    owner_operation_id: u64,
}

/// Operation-scoped lease retained only so AMS death/user-stop can retire the exact live binding.
/// It neither allocates nor resolves an agent identity; those remain AMS/OperationStorage-owned.
pub struct NativeBackupAgentBackupSession {
    adapter: Weak<NativeBackupAgentEffectsAdapter>,
    key: BackupAgentSessionKey,
    kind: BackupAgentSessionKind,
    facts: AgentBackupPolicyFacts,
    binding: Arc<ActivityManagerAgentBinding>,
    teardown_policy: AgentTeardownPolicy,
    closed: AtomicBool,
}

/// The one Backup-side adapter consumed by KV restore and `NativeFullStreamRestoreRuntime`.
pub struct NativeBackupAgentEffectsAdapter {
    self_weak: Weak<Self>,
    facts: Arc<dyn BackupAgentRestoreFactsSource>,
    backup_facts: Arc<dyn BackupAgentBackupFactsSource>,
    timeouts: Arc<dyn BackupAgentTimeoutSource>,
    activity_manager: Arc<dyn ActivityManagerBackupAgentAuthority>,
    bind_scheduler: Arc<dyn BackupAgentBindScheduler>,
    operations: Arc<dyn BackupRestoreOperationAuthority>,
    adb_key_value: Arc<dyn BackupAdbKeyValueRestoreStager>,
    /// API-34 UBMS has one pending connect slot per user. These are Backup-owned latches only;
    /// ProcessRecord/BackupRecord state remains exclusively in AMS.
    pending_binds: Mutex<BTreeMap<i32, Arc<PendingAgentBind>>>,
    /// Binding leases only; AMS remains the process/target authority and Backup remains the token
    /// authority. Key is the owning unified restore operation, not UID or process name.
    full_sessions: Mutex<BTreeMap<(i32, u64), FullAgentSession>>,
    /// Exact Core-owned backup session leases. This bounded, one-entry-per-owner-operation
    /// cleanup index follows a live AMS binding; it is not a second agent/process registry.
    backup_sessions: Mutex<BTreeMap<BackupAgentSessionKey, Arc<NativeBackupAgentBackupSession>>>,
}

impl NativeBackupAgentEffectsAdapter {
    pub fn new(dependencies: NativeBackupAgentAdapterDependencies) -> Arc<Self> {
        Arc::new_cyclic(|self_weak| Self {
            self_weak: self_weak.clone(),
            facts: dependencies.facts,
            backup_facts: dependencies.backup_facts,
            timeouts: dependencies.timeouts,
            activity_manager: dependencies.activity_manager,
            bind_scheduler: dependencies.bind_scheduler,
            operations: dependencies.operations,
            adb_key_value: dependencies.adb_key_value,
            pending_binds: Mutex::new(BTreeMap::new()),
            full_sessions: Mutex::new(BTreeMap::new()),
            backup_sessions: Mutex::new(BTreeMap::new()),
        })
    }

    fn validate_request(
        &self,
        request: &BackupAgentRestoreRequest,
    ) -> Result<AgentRestorePolicyFacts, String> {
        if request.operation_id == 0 || request.user_id < 0 {
            return Err("Backup agent request has an invalid owner operation".to_owned());
        }
        if request.package.user_id != request.user_id
            || request.package.package_name.is_empty()
            || request.source.version_code > i64::MAX as u64
        {
            return Err("Backup agent request identity/source facts are invalid".to_owned());
        }
        let facts = self.facts.resolve_agent_restore_facts(request)?;
        facts.package.validate_for_agent(request.user_id)?;
        if facts.package.package_name != request.package.package_name
            || facts.package.package_uid != request.package.uid
            || facts.package.backup_agent_name != request.package.backup_agent_name
        {
            return Err("live agent Package identity changed since eligibility check".to_owned());
        }
        Ok(facts)
    }

    fn register_pending_bind(&self, pending: Arc<PendingAgentBind>) -> Result<(), String> {
        if pending.owner_operation_id == 0 {
            return Err("Backup bind owner operation is invalid".to_owned());
        }
        let user_id = pending.request.package.target_user_id;
        let mut bindings = lock_unpoisoned(&self.pending_binds);
        if bindings.contains_key(&user_id) {
            return Err(format!(
                "Backup user {user_id} already has a pending agent connection"
            ));
        }
        bindings.insert(user_id, pending);
        Ok(())
    }

    fn remove_pending_bind(&self, user_id: i32, pending: &PendingAgentBind) {
        let mut bindings = lock_unpoisoned(&self.pending_binds);
        if bindings
            .get(&user_id)
            .map(|current| std::ptr::eq(current.as_ref(), pending))
            .unwrap_or(false)
        {
            bindings.remove(&user_id);
        }
    }

    fn take_pending_bind(
        &self,
        user_id: i32,
        owner_operation_id: Option<u64>,
    ) -> Option<Arc<PendingAgentBind>> {
        let mut bindings = lock_unpoisoned(&self.pending_binds);
        let matches = bindings
            .get(&user_id)
            .map(|pending| {
                owner_operation_id
                    .map(|owner| pending.owner_operation_id == owner)
                    .unwrap_or(true)
            })
            .unwrap_or(false);
        if matches {
            bindings.remove(&user_id)
        } else {
            None
        }
    }

    /// API-34 worker path. The only wait is Backup-owned and begins after AMS's immediate
    /// acceptance; AMS main, Binder threads and Backup's Handler never enter this method.
    fn bind_agent_blocking(
        &self,
        bind_request: AgentBindRequest,
        owner_operation_id: u64,
    ) -> Result<Arc<ActivityManagerAgentBinding>, String> {
        bind_request.validate()?;
        let pending = PendingAgentBind::new_blocking(
            bind_request.clone(),
            owner_operation_id,
            Arc::clone(&self.activity_manager),
            self.self_weak.clone(),
        );
        self.register_pending_bind(Arc::clone(&pending))?;
        // Publish the pending capability before entering AMS so an existing attached process can
        // report create on its main Handler before begin_bind returns.
        let callback: Arc<dyn ActivityManagerBackupAgentConnectionCallback> =
            Arc::new(PendingAgentBindCallback {
                pending: Arc::clone(&pending),
            });
        let acceptance = match self.activity_manager.begin_bind(bind_request, callback) {
            Ok(acceptance) => acceptance,
            Err(error) => {
                self.remove_pending_bind(pending.request.package.target_user_id, &pending);
                let _ = self
                    .activity_manager
                    .clear_pending_backup(pending.request.package.target_user_id);
                return Err(error);
            }
        };
        if let Err(error) = pending.publish_acceptance(acceptance) {
            self.remove_pending_bind(pending.request.package.target_user_id, &pending);
            let _ = self
                .activity_manager
                .clear_pending_backup(pending.request.package.target_user_id);
            return Err(error);
        }
        pending.wait_for_worker()
    }

    /// Backup-Handler state-machine path. Completion and the fixed ten-second timeout are posted
    /// back onto that same Handler; the initiating Handler turn returns after AMS acceptance.
    fn bind_agent_async(
        &self,
        bind_request: AgentBindRequest,
        owner_operation_id: u64,
        terminal: AgentBindTerminal,
    ) -> Result<(), String> {
        bind_request.validate()?;
        let pending = PendingAgentBind::new_async(
            bind_request.clone(),
            owner_operation_id,
            Arc::clone(&self.activity_manager),
            Arc::clone(&self.bind_scheduler),
            self.self_weak.clone(),
            terminal,
        );
        self.register_pending_bind(Arc::clone(&pending))?;
        let callback: Arc<dyn ActivityManagerBackupAgentConnectionCallback> =
            Arc::new(PendingAgentBindCallback {
                pending: Arc::clone(&pending),
            });
        let acceptance = match self.activity_manager.begin_bind(bind_request, callback) {
            Ok(acceptance) => acceptance,
            Err(error) => {
                self.remove_pending_bind(pending.request.package.target_user_id, &pending);
                let _ = self
                    .activity_manager
                    .clear_pending_backup(pending.request.package.target_user_id);
                return Err(error);
            }
        };
        if let Err(error) = pending.publish_acceptance(acceptance) {
            self.remove_pending_bind(pending.request.package.target_user_id, &pending);
            let _ = self
                .activity_manager
                .clear_pending_backup(pending.request.package.target_user_id);
            return Err(error);
        }
        if let Err(error) = pending.arm_async_timeout() {
            pending.fail_pending(error);
        }
        Ok(())
    }

    fn bind_restore_blocking(
        &self,
        request: &BackupAgentRestoreRequest,
        facts: AgentRestorePolicyFacts,
        mode: AgentOperationMode,
    ) -> Result<Arc<ActivityManagerAgentBinding>, String> {
        let destination = match request.backup_destination {
            crate::native_backup::BackupDestination::Cloud => AgentBackupDestination::Cloud,
            crate::native_backup::BackupDestination::DeviceTransfer => {
                AgentBackupDestination::DeviceTransfer
            }
        };
        self.bind_agent_blocking(
            AgentBindRequest {
                package: facts.package,
                mode,
                destination,
            },
            request.operation_id,
        )
    }

    fn timeout_for(&self, facts: &AgentRestorePolicyFacts) -> Result<u64, String> {
        let timeout = self
            .timeouts
            .restore_agent_timeout_millis(facts.package.package_uid)?;
        if timeout == 0 {
            return Err("Backup restore-agent timeout must be nonzero".to_owned());
        }
        Ok(timeout)
    }

    fn teardown_policy(
        facts: &AgentRestorePolicyFacts,
        mode: AgentOperationMode,
    ) -> AgentTeardownPolicy {
        let should_kill = facts.full_system_restore
            && !facts.package.core_uid
            && (mode == AgentOperationMode::FullRestore || facts.package.kill_after_restore);
        if should_kill {
            AgentTeardownPolicy::KillNonCore
        } else {
            AgentTeardownPolicy::UnbindOnly
        }
    }

    fn clear_after_failure(&self, facts: &AgentRestorePolicyFacts) -> Result<(), String> {
        // API 34 checks FLAG_ALLOW_CLEAR_USER_DATA for pre-Q and the dedicated failed-restore flag
        // for Q+, in the Package-backed clear owner. The AMS seam receives the authoritative
        // decision and must skip, not report false success, when policy disallows clearing.
        self.activity_manager
            .clear_application_user_data_for_restore(
                facts,
                ClearDataReason::AfterFailedRestore,
                CLEAR_DATA_TIMEOUT_MILLIS,
            )
    }

    fn get_or_bind_full_session(
        &self,
        request: &BackupAgentRestoreRequest,
        mode: AgentOperationMode,
    ) -> Result<Arc<ActivityManagerAgentBinding>, String> {
        let key = (request.user_id, request.operation_id);
        if let Some(binding) = lock_unpoisoned(&self.full_sessions)
            .get(&key)
            .map(|session| Arc::clone(&session.binding))
        {
            if binding.spec.package.package_name != request.package.package_name
                || binding.spec.mode != mode
            {
                return Err(
                    "full restore attempted to reuse an agent for another target/mode".to_owned(),
                );
            }
            return Ok(binding);
        }
        let facts = self.validate_request(request)?;
        let binding = self.bind_restore_blocking(request, facts.clone(), mode)?;
        let mut sessions = lock_unpoisoned(&self.full_sessions);
        if sessions.contains_key(&key) {
            drop(sessions);
            let _ = self
                .activity_manager
                .teardown_backup_agent(binding, AgentTeardownPolicy::UnbindOnly);
            return Err("full restore raced duplicate agent binding".to_owned());
        }
        sessions.insert(
            key,
            FullAgentSession {
                facts,
                binding: Arc::clone(&binding),
            },
        );
        Ok(binding)
    }

    fn abort_full_session(&self, user_id: i32, operation_id: u64) -> Result<(), String> {
        let session = lock_unpoisoned(&self.full_sessions).remove(&(user_id, operation_id));
        if let Some(session) = session {
            self.activity_manager.teardown_backup_agent(
                session.binding,
                Self::teardown_policy(&session.facts, AgentOperationMode::FullRestore),
            )?;
        }
        Ok(())
    }

    fn validate_backup_request(
        &self,
        request: &BackupAgentBackupRequest,
        mode: AgentOperationMode,
    ) -> Result<AgentBackupPolicyFacts, String> {
        request.validate()?;
        if !mode.is_backup() {
            return Err("Backup agent bind received a non-backup mode".to_owned());
        }
        let facts = self.backup_facts.resolve_agent_backup_facts(request)?;
        facts.package.validate_for_agent(request.user_id)?;
        if facts.package.package_name != request.package_name
            || facts.package.package_uid != request.package_uid
        {
            return Err(
                "live agent Package identity changed since backup eligibility check".to_owned(),
            );
        }
        let eligible = match mode {
            AgentOperationMode::KeyValueBackup => facts.key_value_eligible,
            AgentOperationMode::FullBackup => facts.full_backup_eligible,
            AgentOperationMode::KeyValueRestore | AgentOperationMode::FullRestore => false,
        };
        if !eligible {
            return Err(format!(
                "Backup agent package {} is no longer eligible for {:?}",
                request.package_name, mode
            ));
        }
        Ok(facts)
    }

    fn backup_session_kind(mode: AgentOperationMode) -> Result<BackupAgentSessionKind, String> {
        match mode {
            AgentOperationMode::KeyValueBackup => Ok(BackupAgentSessionKind::KeyValue),
            AgentOperationMode::FullBackup => Ok(BackupAgentSessionKind::Full),
            AgentOperationMode::KeyValueRestore | AgentOperationMode::FullRestore => {
                Err("Backup session cannot use a restore bind mode".to_owned())
            }
        }
    }

    fn backup_teardown_policy(
        facts: &AgentBackupPolicyFacts,
        mode: AgentOperationMode,
    ) -> AgentTeardownPolicy {
        if mode == AgentOperationMode::FullBackup && facts.package.kill_after_backup {
            AgentTeardownPolicy::KillNonCore
        } else {
            AgentTeardownPolicy::UnbindOnly
        }
    }

    fn open_backup_session(
        &self,
        request: BackupAgentBackupRequest,
        mode: AgentOperationMode,
    ) -> Result<Arc<NativeBackupAgentBackupSession>, String> {
        if !self.is_backup_user_ready(request.user_id)? {
            return Err(format!(
                "Backup user {} is not ready for agent backup",
                request.user_id
            ));
        }
        let facts = self.validate_backup_request(&request, mode)?;
        let kind = Self::backup_session_kind(mode)?;
        let key = BackupAgentSessionKey {
            user_id: request.user_id,
            owner_operation_id: request.owner_operation_id,
        };
        let binding = self.bind_agent_blocking(
            AgentBindRequest {
                package: facts.package.clone(),
                mode,
                destination: request.backup_destination,
            },
            request.owner_operation_id,
        )?;
        let teardown_policy = Self::backup_teardown_policy(&facts, mode);
        let session = Arc::new(NativeBackupAgentBackupSession {
            adapter: self.self_weak.clone(),
            key: key.clone(),
            kind,
            facts,
            teardown_policy,
            binding: Arc::clone(&binding),
            closed: AtomicBool::new(false),
        });
        let mut sessions = lock_unpoisoned(&self.backup_sessions);
        if sessions.contains_key(&key) {
            drop(sessions);
            let _ = self
                .activity_manager
                .teardown_backup_agent(binding, AgentTeardownPolicy::UnbindOnly);
            return Err("Backup agent session raced a duplicate owner operation".to_owned());
        }
        sessions.insert(key, Arc::clone(&session));
        Ok(session)
    }

    fn is_backup_user_ready(&self, user_id: i32) -> Result<bool, String> {
        Ok(self.backup_facts.is_user_ready(user_id)?
            && self.timeouts.is_user_ready(user_id)?
            && self.activity_manager.is_user_ready(user_id)?
            && self.bind_scheduler.is_user_ready(user_id)?
            && self.operations.is_user_ready(user_id)?)
    }

    fn remove_backup_session(
        &self,
        key: &BackupAgentSessionKey,
        connection_generation: u64,
    ) -> Option<Arc<NativeBackupAgentBackupSession>> {
        let mut sessions = lock_unpoisoned(&self.backup_sessions);
        let generation_matches = sessions
            .get(key)
            .map(|session| session.binding.spec.connection_generation == connection_generation)
            .unwrap_or(false);
        if generation_matches {
            sessions.remove(key)
        } else {
            None
        }
    }

    fn take_backup_sessions_matching(
        &self,
        mut matches: impl FnMut(&NativeBackupAgentBackupSession) -> bool,
    ) -> Vec<Arc<NativeBackupAgentBackupSession>> {
        let mut sessions = lock_unpoisoned(&self.backup_sessions);
        let keys = sessions
            .iter()
            .filter_map(|(key, session)| matches(session).then(|| key.clone()))
            .collect::<Vec<_>>();
        keys.into_iter()
            .filter_map(|key| {
                let session = sessions.remove(&key)?;
                // Publish terminal state while the cleanup index is still locked. A concurrent
                // backup start either sees this state and fails, or registered its wait before
                // the caller below cancels the exact package/generation operation set.
                session.closed.store(true, Ordering::Release);
                Some(session)
            })
            .collect()
    }

    fn start_adb_key_value_restore_file(
        &self,
        request: &BackupAgentRestoreRequest,
        metadata: FullRestoreFileMetadata,
        input: ParcelFileDescriptor,
        terminal: FullRestoreFileCallback,
    ) -> Result<(), String> {
        let binding =
            self.get_or_bind_full_session(request, AgentOperationMode::KeyValueRestore)?;
        let facts = self.validate_request(request)?;
        let run = Arc::new(AdbKeyValueRun {
            adapter: self.self_weak.clone(),
            request: request.clone(),
            facts,
            binding,
            cleanup: Mutex::new(None),
            terminal: Mutex::new(Some(terminal)),
            gate: ExactlyOnceTerminalGate::new(),
        });
        let weak = Arc::downgrade(&run);
        let start = self
            .adb_key_value
            .start_prepare(BackupAdbKeyValueRestorePrepareInput {
                user_id: request.user_id,
                owner_operation_id: request.operation_id,
                package_name: request.package.package_name.clone(),
                size: metadata.size,
                file_type: metadata.file_type,
                mode: metadata.mode,
                modified_time_seconds: metadata.modified_time_seconds,
                input,
                terminal: Box::new(move |prepared| {
                    if let Some(run) = weak.upgrade() {
                        run.prepared(prepared);
                    }
                }),
            });
        if let Err(error) = start {
            // Stager rejected before taking the descriptor/callback. Undo the preparatory bind;
            // the caller still owns its synchronous error path and receives no terminal callback.
            lock_unpoisoned(&run.terminal).take();
            let _ = self.abort_full_session(request.user_id, request.operation_id);
            return Err(error);
        }
        Ok(())
    }

    /// AMS calls this outside its global lock after validating the dying process PID/start-seq.
    /// OperationStorage rejects a stale generation, posts the one terminal on Backup's Handler,
    /// and every exact backup/restore binding lease is removed before a later operation can rebind.
    pub fn agent_died(
        &self,
        user_id: i32,
        package_name: &str,
        connection_generation: u64,
        binder_only: bool,
    ) -> Result<(), String> {
        if user_id < 0
            || package_name.is_empty()
            || connection_generation == 0
            || connection_generation > i64::MAX as u64
        {
            return Err("Backup agent death identity is invalid".to_owned());
        }
        let cause = if binder_only {
            OperationTerminalCause::BinderDied
        } else {
            OperationTerminalCause::ProcessDied
        };
        // Retire backup leases before cancelling OperationStorage. This closes the race where a
        // caller could otherwise register a new BackupWait after package cancellation but before
        // its session observed the agent death.
        let backup_sessions = self.take_backup_sessions_matching(|session| {
            session.key.user_id == user_id
                && session.facts.package.package_name == package_name
                && session.binding.spec.connection_generation == connection_generation
        });
        let operation_result = self.operations.cancel_package_operations(
            user_id,
            package_name,
            connection_generation,
            cause,
        );
        let sessions = {
            let mut sessions = lock_unpoisoned(&self.full_sessions);
            let keys = sessions
                .iter()
                .filter(|((owner_user, _), session)| {
                    *owner_user == user_id
                        && session.facts.package.package_name == package_name
                        && session.binding.spec.connection_generation == connection_generation
                })
                .map(|(key, _)| *key)
                .collect::<Vec<_>>();
            keys.into_iter()
                .filter_map(|key| sessions.remove(&key))
                .collect::<Vec<_>>()
        };
        for session in sessions {
            let _ = self
                .activity_manager
                .teardown_backup_agent(session.binding, AgentTeardownPolicy::UnbindOnly);
        }
        for session in backup_sessions {
            let _ = self
                .activity_manager
                .teardown_backup_agent(Arc::clone(&session.binding), session.teardown_policy);
        }
        operation_result?;
        Ok(())
    }
}

impl NativeBackupAgentBackupSession {
    fn ensure_open(&self) -> Result<(), String> {
        if self.closed.load(Ordering::Acquire) {
            return Err(format!(
                "Backup agent session {}#{} is terminal",
                self.facts.package.package_name, self.binding.spec.connection_generation
            ));
        }
        Ok(())
    }

    fn begin_backup_wait(
        &self,
        deadline: BackupAgentOperationDeadline,
        terminal: BackupAgentBackupCallback,
    ) -> Result<Arc<dyn BackupRestoreOperationLease>, String> {
        self.ensure_open()?;
        deadline.validate()?;
        let adapter = self
            .adapter
            .upgrade()
            .ok_or_else(|| "Backup agent adapter was destroyed".to_owned())?;
        let user_id = self.key.user_id;
        let owner_operation_id = self.key.owner_operation_id;
        let package_name = self.facts.package.package_name.clone();
        let connection_generation = self.binding.spec.connection_generation;
        let config_generation = deadline.config_generation;
        let lease = adapter.operations.begin_async(
            BackupOperationSpec {
                owner_operation_id,
                user_id,
                package_name,
                connection_generation,
                operation_kind: BackupAgentOperationKind::BackupWait,
                timeout_millis: deadline.timeout_millis,
            },
            Box::new(move |report| {
                terminal(BackupAgentBackupTerminal {
                    config_generation,
                    connection_generation,
                    operation_generation: report.operation_generation,
                    result: report.result,
                    cause: report.cause,
                });
            }),
        )?;
        if let Err(error) = validate_operation_lease(lease.as_ref()) {
            // OperationStorage owns the callback after registration.  Retire it before returning
            // and fail closed so the caller cannot dispatch an uncorrelated Binder operation.
            let _ = lease.cancel(OperationTerminalCause::Cancelled);
            return Err(error);
        }
        Ok(lease)
    }

    fn terminally_close(&self, cause: OperationTerminalCause) -> Result<(), String> {
        if self
            .closed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err("Backup agent session was already terminal".to_owned());
        }
        let adapter = self
            .adapter
            .upgrade()
            .ok_or_else(|| "Backup agent adapter was destroyed".to_owned())?;
        let removed =
            adapter.remove_backup_session(&self.key, self.binding.spec.connection_generation);
        if removed.is_none() {
            return Err("Backup agent session was superseded or retired by AMS".to_owned());
        }
        // Cancel before unbind/kill. This makes a late callback terminal in OperationStorage even
        // when Binder death arrives after the explicit task-finally path.
        let cancel_result = adapter.operations.cancel_owner_operation(
            self.key.user_id,
            self.key.owner_operation_id,
            Some(self.binding.spec.connection_generation),
            cause,
        );
        let teardown_result = adapter
            .activity_manager
            .teardown_backup_agent(Arc::clone(&self.binding), self.teardown_policy);
        cancel_result?;
        teardown_result
    }
}

impl BackupAgentBackupSession for NativeBackupAgentBackupSession {
    fn connection_generation(&self) -> u64 {
        self.binding.spec.connection_generation
    }

    fn start_key_value_backup(
        &self,
        deadline: BackupAgentOperationDeadline,
        input: AgentKeyValueBackupInput,
        terminal: BackupAgentBackupCallback,
    ) -> Result<(), String> {
        if self.kind != BackupAgentSessionKind::KeyValue {
            return Err("full-backup agent session cannot run key/value backup".to_owned());
        }
        let lease = self.begin_backup_wait(deadline, terminal)?;
        if let Err(error) = self.ensure_open() {
            let _ = lease.cancel(OperationTerminalCause::Cancelled);
            return Err(error);
        }
        let call = AgentKeyValueBackupCall {
            connection_generation: self.binding.spec.connection_generation,
            operation_generation: lease.operation_generation(),
            target_user_id: self.key.user_id,
            wire_token: lease.wire_token(),
            old_state: input.old_state,
            data: input.data,
            new_state: input.new_state,
            quota_bytes: input.quota_bytes,
            transport_flags: input.transport_flags,
            callback: lease.callback_endpoint(),
        };
        if let Err(error) = self.binding.endpoint.do_backup(call) {
            let _ = lease.cancel(OperationTerminalCause::AgentInvocationFailed);
            return Err(error);
        }
        Ok(())
    }

    fn start_full_backup_measure(
        &self,
        deadline: BackupAgentOperationDeadline,
        input: AgentMeasureFullBackupInput,
        terminal: BackupAgentBackupCallback,
    ) -> Result<(), String> {
        if self.kind != BackupAgentSessionKind::Full {
            return Err("key/value agent session cannot run full-backup preflight".to_owned());
        }
        let lease = self.begin_backup_wait(deadline, terminal)?;
        if let Err(error) = self.ensure_open() {
            let _ = lease.cancel(OperationTerminalCause::Cancelled);
            return Err(error);
        }
        let call = AgentMeasureFullBackupCall {
            connection_generation: self.binding.spec.connection_generation,
            operation_generation: lease.operation_generation(),
            target_user_id: self.key.user_id,
            wire_token: lease.wire_token(),
            quota_bytes: input.quota_bytes,
            transport_flags: input.transport_flags,
            callback: lease.callback_endpoint(),
        };
        if let Err(error) = self.binding.endpoint.do_measure_full_backup(call) {
            let _ = lease.cancel(OperationTerminalCause::AgentInvocationFailed);
            return Err(error);
        }
        Ok(())
    }

    fn start_full_backup(
        &self,
        deadline: BackupAgentOperationDeadline,
        input: AgentFullBackupInput,
        terminal: BackupAgentBackupCallback,
    ) -> Result<(), String> {
        if self.kind != BackupAgentSessionKind::Full {
            return Err("key/value agent session cannot run full backup".to_owned());
        }
        let lease = self.begin_backup_wait(deadline, terminal)?;
        if let Err(error) = self.ensure_open() {
            let _ = lease.cancel(OperationTerminalCause::Cancelled);
            return Err(error);
        }
        let call = AgentFullBackupCall {
            connection_generation: self.binding.spec.connection_generation,
            operation_generation: lease.operation_generation(),
            target_user_id: self.key.user_id,
            wire_token: lease.wire_token(),
            data: input.data,
            quota_bytes: input.quota_bytes,
            transport_flags: input.transport_flags,
            callback: lease.callback_endpoint(),
        };
        if let Err(error) = self.binding.endpoint.do_full_backup(call) {
            let _ = lease.cancel(OperationTerminalCause::AgentInvocationFailed);
            return Err(error);
        }
        Ok(())
    }

    fn start_quota_exceeded(
        &self,
        deadline: BackupAgentOperationDeadline,
        input: AgentQuotaExceededInput,
        terminal: BackupAgentBackupCallback,
    ) -> Result<(), String> {
        let lease = self.begin_backup_wait(deadline, terminal)?;
        if let Err(error) = self.ensure_open() {
            let _ = lease.cancel(OperationTerminalCause::Cancelled);
            return Err(error);
        }
        let call = AgentQuotaExceededCall {
            connection_generation: self.binding.spec.connection_generation,
            operation_generation: lease.operation_generation(),
            target_user_id: self.key.user_id,
            wire_token: lease.wire_token(),
            backup_data_bytes: input.backup_data_bytes,
            quota_bytes: input.quota_bytes,
            callback: lease.callback_endpoint(),
        };
        if let Err(error) = self.binding.endpoint.do_quota_exceeded(call) {
            let _ = lease.cancel(OperationTerminalCause::AgentInvocationFailed);
            return Err(error);
        }
        Ok(())
    }

    fn finish(&self) -> Result<(), String> {
        self.terminally_close(OperationTerminalCause::Cancelled)
    }

    fn cancel(&self) -> Result<(), String> {
        self.terminally_close(OperationTerminalCause::Cancelled)
    }
}

impl BackupAgentBackupRuntime for NativeBackupAgentEffectsAdapter {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
        self.is_backup_user_ready(user_id)
    }

    fn bind_key_value_backup_agent(
        &self,
        request: BackupAgentBackupRequest,
    ) -> Result<Arc<dyn BackupAgentBackupSession>, String> {
        self.open_backup_session(request, AgentOperationMode::KeyValueBackup)
            .map(|session| -> Arc<dyn BackupAgentBackupSession> { session })
    }

    fn bind_full_backup_agent(
        &self,
        request: BackupAgentBackupRequest,
    ) -> Result<Arc<dyn BackupAgentBackupSession>, String> {
        self.open_backup_session(request, AgentOperationMode::FullBackup)
            .map(|session| -> Arc<dyn BackupAgentBackupSession> { session })
    }

    fn cancel_pending_agent_bind(
        &self,
        user_id: i32,
        owner_operation_id: u64,
    ) -> Result<(), String> {
        if user_id < 0 || owner_operation_id == 0 {
            return Err("Backup pending-bind cancellation identity is invalid".to_owned());
        }
        if let Some(pending) = self.take_pending_bind(user_id, Some(owner_operation_id)) {
            pending.cancel_from_backup("Backup owner operation cancelled while binding agent");
        }
        Ok(())
    }
}

struct KeyValueRun {
    adapter: Weak<NativeBackupAgentEffectsAdapter>,
    request: BackupAgentRestoreRequest,
    facts: AgentRestorePolicyFacts,
    binding: Arc<ActivityManagerAgentBinding>,
    stage_cleanup: Mutex<Option<Box<dyn BackupKeyValueStageFilter>>>,
    terminal: Mutex<Option<BackupAgentRestoreCallback>>,
    gate: ExactlyOnceTerminalGate,
}

impl KeyValueRun {
    fn start(self: &Arc<Self>, stage: KeyValueRestoreStage) -> Result<(), String> {
        let adapter = self
            .adapter
            .upgrade()
            .ok_or_else(|| "Backup agent adapter was destroyed".to_owned())?;
        let KeyValueRestoreStage {
            transport_output,
            agent_input,
            agent_new_state,
            filter,
            widget_data,
        } = stage;
        drop(transport_output);
        if widget_data.is_some() {
            return Err("Backup adapter received unclaimed widget metadata".to_owned());
        }
        *lock_unpoisoned(&self.stage_cleanup) = Some(filter);
        let timeout = adapter.timeout_for(&self.facts)?;
        let weak = Arc::downgrade(self);
        let lease = adapter.operations.begin_async(
            BackupOperationSpec {
                owner_operation_id: self.request.operation_id,
                user_id: self.request.user_id,
                package_name: self.request.package.package_name.clone(),
                connection_generation: self.binding.spec.connection_generation,
                operation_kind: BackupAgentOperationKind::RestoreWait,
                timeout_millis: timeout,
            },
            Box::new(move |terminal| {
                if let Some(run) = weak.upgrade() {
                    run.restore_terminal(terminal);
                }
            }),
        )?;
        if let Err(error) = validate_operation_lease(lease.as_ref()) {
            let _ = lease.cancel(OperationTerminalCause::Cancelled);
            // Registration already transferred terminal ownership to OperationStorage.
            let _ = error;
            return Ok(());
        }
        let call = AgentKeyValueRestoreCall {
            connection_generation: self.binding.spec.connection_generation,
            operation_generation: lease.operation_generation(),
            wire_token: lease.wire_token(),
            source_version_code: self.request.source.version_code,
            data: agent_input,
            new_state: agent_new_state,
            excluded_keys: self.facts.excluded_restore_keys.clone(),
            callback: lease.callback_endpoint(),
        };
        if let Err(error) = self.binding.endpoint.do_restore(call) {
            let _ = lease.cancel(OperationTerminalCause::AgentInvocationFailed);
            self.finish_failure(OperationTerminalCause::AgentInvocationFailed);
            let _ = error;
        }
        Ok(())
    }

    fn restore_terminal(self: Arc<Self>, terminal: BackupOperationTerminal) {
        if terminal.cause.success() {
            if self.start_restore_finished().is_err() {
                self.finish_failure(OperationTerminalCause::AgentInvocationFailed);
            }
        } else {
            self.finish_failure(terminal.cause);
        }
    }

    fn start_restore_finished(self: &Arc<Self>) -> Result<(), String> {
        let adapter = self
            .adapter
            .upgrade()
            .ok_or_else(|| "Backup agent adapter was destroyed".to_owned())?;
        let timeout = adapter.timeouts.restore_finished_timeout_millis()?;
        if timeout == 0 {
            return Err("Backup restore-finished timeout must be nonzero".to_owned());
        }
        let weak = Arc::downgrade(self);
        let lease = adapter.operations.begin_async(
            BackupOperationSpec {
                owner_operation_id: self.request.operation_id,
                user_id: self.request.user_id,
                package_name: self.request.package.package_name.clone(),
                connection_generation: self.binding.spec.connection_generation,
                operation_kind: BackupAgentOperationKind::RestoreWait,
                timeout_millis: timeout,
            },
            Box::new(move |terminal| {
                if let Some(run) = weak.upgrade() {
                    if terminal.cause.success() {
                        run.finish_success();
                    } else {
                        run.finish_failure(terminal.cause);
                    }
                }
            }),
        )?;
        if let Err(error) = validate_operation_lease(lease.as_ref()) {
            let _ = lease.cancel(OperationTerminalCause::Cancelled);
            return Err(error);
        }
        let call = AgentRestoreFinishedCall {
            connection_generation: self.binding.spec.connection_generation,
            operation_generation: lease.operation_generation(),
            wire_token: lease.wire_token(),
            callback: lease.callback_endpoint(),
        };
        if let Err(error) = self.binding.endpoint.do_restore_finished(call) {
            let _ = lease.cancel(OperationTerminalCause::AgentInvocationFailed);
            return Err(error);
        }
        Ok(())
    }

    fn finish_success(&self) {
        if !self.gate.accept(OperationTerminalCause::AgentAcknowledged) {
            return;
        }
        let adapter = self.adapter.upgrade();
        let cleanup_ok = adapter
            .as_ref()
            .map(|adapter| {
                adapter
                    .activity_manager
                    .teardown_backup_agent(
                        Arc::clone(&self.binding),
                        NativeBackupAgentEffectsAdapter::teardown_policy(
                            &self.facts,
                            AgentOperationMode::KeyValueRestore,
                        ),
                    )
                    .is_ok()
            })
            .unwrap_or(false);
        lock_unpoisoned(&self.stage_cleanup).take();
        if let Some(terminal) = lock_unpoisoned(&self.terminal).take() {
            terminal(BackupAgentRestoreTerminal {
                did_launch: true,
                success: cleanup_ok,
                timed_out: false,
                transport_failed: false,
                failure_cleanup_complete: cleanup_ok,
            });
        }
    }

    fn finish_failure(&self, cause: OperationTerminalCause) {
        if !self.gate.accept(cause) {
            return;
        }
        let cleanup_ok = self
            .adapter
            .upgrade()
            .map(|adapter| {
                let clear_ok = adapter.clear_after_failure(&self.facts).is_ok();
                let teardown_ok = adapter
                    .activity_manager
                    .teardown_backup_agent(
                        Arc::clone(&self.binding),
                        NativeBackupAgentEffectsAdapter::teardown_policy(
                            &self.facts,
                            AgentOperationMode::KeyValueRestore,
                        ),
                    )
                    .is_ok();
                clear_ok && teardown_ok
            })
            .unwrap_or(false);
        lock_unpoisoned(&self.stage_cleanup).take();
        if let Some(terminal) = lock_unpoisoned(&self.terminal).take() {
            terminal(BackupAgentRestoreTerminal {
                did_launch: true,
                success: false,
                timed_out: cause.timed_out(),
                transport_failed: false,
                failure_cleanup_complete: cleanup_ok,
            });
        }
    }
}

struct AdbKeyValueRun {
    adapter: Weak<NativeBackupAgentEffectsAdapter>,
    request: BackupAgentRestoreRequest,
    facts: AgentRestorePolicyFacts,
    binding: Arc<ActivityManagerAgentBinding>,
    cleanup: Mutex<Option<Box<dyn BackupRestoreStageCleanup>>>,
    terminal: Mutex<Option<FullRestoreFileCallback>>,
    gate: ExactlyOnceTerminalGate,
}

impl AdbKeyValueRun {
    fn prepared(self: Arc<Self>, prepared: Result<PreparedAdbKeyValueRestore, String>) {
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(_) => {
                self.finish(OperationTerminalCause::AgentInvocationFailed);
                return;
            }
        };
        let Some(adapter) = self.adapter.upgrade() else {
            self.finish(OperationTerminalCause::Cancelled);
            return;
        };
        let PreparedAdbKeyValueRestore {
            data,
            new_state,
            cleanup,
        } = prepared;
        *lock_unpoisoned(&self.cleanup) = Some(cleanup);
        let timeout = match adapter.timeout_for(&self.facts) {
            Ok(timeout) => timeout,
            Err(_) => {
                self.finish(OperationTerminalCause::AgentInvocationFailed);
                return;
            }
        };
        let weak = Arc::downgrade(&self);
        let lease = match adapter.operations.begin_async(
            BackupOperationSpec {
                owner_operation_id: self.request.operation_id,
                user_id: self.request.user_id,
                package_name: self.request.package.package_name.clone(),
                connection_generation: self.binding.spec.connection_generation,
                operation_kind: BackupAgentOperationKind::RestoreWait,
                timeout_millis: timeout,
            },
            Box::new(move |terminal| {
                if let Some(run) = weak.upgrade() {
                    run.finish(terminal.cause);
                }
            }),
        ) {
            Ok(lease) => lease,
            Err(_) => {
                self.finish(OperationTerminalCause::AgentInvocationFailed);
                return;
            }
        };
        if validate_operation_lease(lease.as_ref()).is_err() {
            let _ = lease.cancel(OperationTerminalCause::Cancelled);
            return;
        }
        let call = AgentKeyValueRestoreCall {
            connection_generation: self.binding.spec.connection_generation,
            operation_generation: lease.operation_generation(),
            wire_token: lease.wire_token(),
            source_version_code: self.request.source.version_code,
            data,
            new_state,
            // API-34 KeyValueAdbRestoreEngine calls doRestore(), not the excluded-key overload.
            excluded_keys: Vec::new(),
            callback: lease.callback_endpoint(),
        };
        if self.binding.endpoint.do_restore(call).is_err() {
            let _ = lease.cancel(OperationTerminalCause::AgentInvocationFailed);
        }
    }

    fn finish(&self, cause: OperationTerminalCause) {
        if !self.gate.accept(cause) {
            return;
        }
        lock_unpoisoned(&self.cleanup).take();
        if !cause.success() {
            if let Some(adapter) = self.adapter.upgrade() {
                let _ = adapter.abort_full_session(self.request.user_id, self.request.operation_id);
            }
        }
        if let Some(terminal) = lock_unpoisoned(&self.terminal).take() {
            terminal(FullRestoreFileTerminal {
                success: cause.success(),
                timed_out: cause.timed_out(),
            });
        }
    }
}

impl BackupRestoreAgentRuntime for NativeBackupAgentEffectsAdapter {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
        Ok(self.facts.is_user_ready(user_id)?
            && self.timeouts.is_user_ready(user_id)?
            && self.activity_manager.is_user_ready(user_id)?
            && self.bind_scheduler.is_user_ready(user_id)?
            && self.operations.is_user_ready(user_id)?
            && self.adb_key_value.is_user_ready(user_id)?)
    }

    fn start_key_value_restore(
        &self,
        request: BackupAgentRestoreRequest,
        stage: KeyValueRestoreStage,
        terminal: BackupAgentRestoreCallback,
    ) -> Result<(), String> {
        let facts = self.validate_request(&request)?;
        if facts.package.backup_agent_name.is_none() {
            return Err(format!(
                "key/value restore target {} has no declared agent",
                facts.package.package_name
            ));
        }
        let destination = match request.backup_destination {
            crate::native_backup::BackupDestination::Cloud => AgentBackupDestination::Cloud,
            crate::native_backup::BackupDestination::DeviceTransfer => {
                AgentBackupDestination::DeviceTransfer
            }
        };
        let bind_request = AgentBindRequest {
            package: facts.package.clone(),
            mode: AgentOperationMode::KeyValueRestore,
            destination,
        };
        let adapter = self.self_weak.clone();
        self.bind_agent_async(
            bind_request,
            request.operation_id,
            Box::new(move |result| match result {
                PendingAgentBindResult::Connected(binding) => {
                    let run = Arc::new(KeyValueRun {
                        adapter,
                        request,
                        facts,
                        binding,
                        stage_cleanup: Mutex::new(None),
                        terminal: Mutex::new(Some(terminal)),
                        gate: ExactlyOnceTerminalGate::new(),
                    });
                    if run.start(stage).is_err() {
                        run.finish_failure(OperationTerminalCause::AgentInvocationFailed);
                    }
                }
                PendingAgentBindResult::Failed { timed_out, .. } => {
                    drop(stage);
                    terminal(BackupAgentRestoreTerminal {
                        did_launch: false,
                        success: false,
                        timed_out,
                        transport_failed: false,
                        failure_cleanup_complete: true,
                    });
                }
            }),
        )
    }

    fn stop_user(&self, user_id: i32) -> Result<(), String> {
        if let Some(pending) = self.take_pending_bind(user_id, None) {
            pending.cancel_from_backup("Backup user stopped while binding agent");
        }
        // As in `agent_died`, terminalize exact backup leases before OperationStorage removes the
        // user. A concurrent start is then either rejected or included in the subsequent stop.
        let backup_sessions =
            self.take_backup_sessions_matching(|session| session.key.user_id == user_id);
        let operation_result = self.operations.stop_user(user_id);
        let adb_result = self.adb_key_value.stop_user(user_id);
        let sessions = {
            let mut sessions = lock_unpoisoned(&self.full_sessions);
            let keys = sessions
                .keys()
                .filter(|(owner_user, _)| *owner_user == user_id)
                .copied()
                .collect::<Vec<_>>();
            keys.into_iter()
                .filter_map(|key| sessions.remove(&key))
                .collect::<Vec<_>>()
        };
        for session in sessions {
            let _ = self
                .activity_manager
                .teardown_backup_agent(session.binding, AgentTeardownPolicy::UnbindOnly);
        }
        for session in backup_sessions {
            let _ = self
                .activity_manager
                .teardown_backup_agent(Arc::clone(&session.binding), session.teardown_policy);
        }
        let ams_result = self.activity_manager.stop_user(user_id);
        operation_result?;
        adb_result?;
        ams_result
    }
}

impl BackupFullRestoreAgentEffects for NativeBackupAgentEffectsAdapter {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
        <Self as BackupRestoreAgentRuntime>::is_user_ready(self, user_id)
    }

    fn clear_application_data_before_restore(
        &self,
        request: &BackupAgentRestoreRequest,
    ) -> Result<(), String> {
        let facts = self.validate_request(request)?;
        self.activity_manager
            .clear_application_user_data_for_restore(
                &facts,
                ClearDataReason::BeforeRestoreKeepSystemState,
                CLEAR_DATA_TIMEOUT_MILLIS,
            )
    }

    fn start_restore_file(
        &self,
        request: &BackupAgentRestoreRequest,
        metadata: FullRestoreFileMetadata,
        input: ParcelFileDescriptor,
        terminal: FullRestoreFileCallback,
    ) -> Result<(), String> {
        if metadata.package_name != request.package.package_name || metadata.domain == "obb" {
            return Err("Backup full-file agent routing target/domain is invalid".to_owned());
        }
        if metadata.size > i64::MAX as u64
            || metadata.mode > i64::MAX as u64
            || metadata.modified_time_seconds > i64::MAX as u64
        {
            return Err("Backup full-file metadata exceeds AIDL long range".to_owned());
        }
        if metadata.domain == "k" {
            return self.start_adb_key_value_restore_file(request, metadata, input, terminal);
        }
        let binding = self.get_or_bind_full_session(request, AgentOperationMode::FullRestore)?;
        let facts = self.validate_request(request)?;
        let timeout = self.timeout_for(&facts)?;
        let user_id = request.user_id;
        let operation_id = request.operation_id;
        let gate = Arc::new(ExactlyOnceTerminalGate::new());
        let callback_gate = Arc::clone(&gate);
        let weak = self.self_weak.clone();
        let lease = self.operations.begin_async(
            BackupOperationSpec {
                owner_operation_id: operation_id,
                user_id,
                package_name: request.package.package_name.clone(),
                connection_generation: binding.spec.connection_generation,
                operation_kind: BackupAgentOperationKind::RestoreWait,
                timeout_millis: timeout,
            },
            Box::new(move |report| {
                if !callback_gate.accept(report.cause) {
                    return;
                }
                if !report.cause.success() {
                    if let Some(adapter) = weak.upgrade() {
                        let _ = adapter.abort_full_session(user_id, operation_id);
                    }
                }
                terminal(FullRestoreFileTerminal {
                    success: report.cause.success(),
                    timed_out: report.cause.timed_out(),
                });
            }),
        )?;
        if let Err(error) = validate_operation_lease(lease.as_ref()) {
            let _ = lease.cancel(OperationTerminalCause::Cancelled);
            // Registration already owns the FullRestoreFile terminal callback.
            let _ = error;
            return Ok(());
        }
        let file_type = match metadata.file_type {
            FullRestoreFileType::File => 1,
            FullRestoreFileType::Directory => 2,
        };
        let call = AgentRestoreFileCall {
            connection_generation: binding.spec.connection_generation,
            operation_generation: lease.operation_generation(),
            wire_token: lease.wire_token(),
            data: input,
            size: metadata.size,
            file_type,
            domain: metadata.domain,
            path: metadata.path,
            mode: metadata.mode,
            modified_time_seconds: metadata.modified_time_seconds,
            callback: lease.callback_endpoint(),
        };
        if let Err(error) = binding.endpoint.do_restore_file(call) {
            let _ = lease.cancel(OperationTerminalCause::AgentInvocationFailed);
            // The endpoint accepted descriptor ownership before reporting dispatch failure. The
            // registered operation now owns exactly-once terminal delivery, so `Ok` is required.
            let _ = error;
        }
        Ok(())
    }

    fn prepare_restore_for_obb(&self, request: &BackupAgentRestoreRequest) -> Result<(), String> {
        // Deliberately only prepares the app agent. SharedStorageBackup owns OBB bytes and its
        // operation/FD lifecycle through the separate OBB effects interface.
        self.get_or_bind_full_session(request, AgentOperationMode::FullRestore)
            .map(|_| ())
    }

    fn finish_restore(&self, request: &BackupAgentRestoreRequest) -> Result<(), String> {
        let key = (request.user_id, request.operation_id);
        let session = lock_unpoisoned(&self.full_sessions)
            .remove(&key)
            .ok_or_else(|| "full restore has no prepared app agent".to_owned())?;
        let operation_result = (|| {
            let timeout = self.timeouts.restore_finished_timeout_millis()?;
            if timeout == 0 {
                return Err("Backup restore-finished timeout must be nonzero".to_owned());
            }
            let lease = self.operations.begin_blocking(BackupOperationSpec {
                owner_operation_id: request.operation_id,
                user_id: request.user_id,
                package_name: request.package.package_name.clone(),
                connection_generation: session.binding.spec.connection_generation,
                operation_kind: BackupAgentOperationKind::RestoreWait,
                timeout_millis: timeout,
            })?;
            if let Err(error) = validate_operation_lease(lease.as_ref()) {
                let _ = lease.cancel(OperationTerminalCause::Cancelled);
                return Err(error);
            }
            let call = AgentRestoreFinishedCall {
                connection_generation: session.binding.spec.connection_generation,
                operation_generation: lease.operation_generation(),
                wire_token: lease.wire_token(),
                callback: lease.callback_endpoint(),
            };
            let invocation = session.binding.endpoint.do_restore_finished(call);
            if invocation.is_err() {
                let _ = lease.cancel(OperationTerminalCause::AgentInvocationFailed);
            }
            let report = lease.wait()?;
            invocation?;
            if !report.cause.success() {
                return Err(format!(
                    "Backup restore-finished ended with {:?}",
                    report.cause
                ));
            }
            Ok(())
        })();
        let teardown = self.activity_manager.teardown_backup_agent(
            session.binding,
            Self::teardown_policy(&session.facts, AgentOperationMode::FullRestore),
        );
        operation_result?;
        teardown
    }

    fn clear_application_data_after_restore_failure(
        &self,
        request: &BackupAgentRestoreRequest,
    ) -> Result<(), String> {
        let facts = self.validate_request(request)?;
        self.clear_after_failure(&facts)
    }

    fn cancel_operation(&self, user_id: i32, operation_id: u64) -> Result<(), String> {
        if let Some(pending) = self.take_pending_bind(user_id, Some(operation_id)) {
            pending.cancel_from_backup("Backup owner operation cancelled while binding agent");
        }
        let operation_result = self.operations.cancel_owner_operation(
            user_id,
            operation_id,
            None,
            OperationTerminalCause::Cancelled,
        );
        let session_result = self.abort_full_session(user_id, operation_id);
        operation_result?;
        session_result
    }

    fn stop_user(&self, user_id: i32) -> Result<(), String> {
        <Self as BackupRestoreAgentRuntime>::stop_user(self, user_id)
    }
}
