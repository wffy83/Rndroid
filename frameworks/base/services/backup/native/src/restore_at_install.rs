// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 restore-at-install coordination owned by `BackupManagerService`.
//!
//! The transport/agent runtime below is deliberately a hard readiness dependency. It must run the
//! real `PerformUnifiedRestoreTask` closure (transport metadata, signature/version eligibility,
//! key/value or full-stream agent restore, timeout, failed-data cleanup, `finishRestore`, and
//! connection/wakelock release) before reporting a terminal result. Missing runtime is not the
//! AOSP "no current transport" skip case and therefore never completes a Package token.

use native_handler_runtime::{
    callback_failure_from_io, CallbackFailure, Handler, HandlerExecutor, HandlerThread,
    THREAD_PRIORITY_BACKGROUND,
};
/// Package-owned endpoint used after Backup terminal cleanup to finish a pending install token.
pub use crate::native_package_install_effects::PackageInstallPostRestoreCompletion;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::native_backup::metadata::BackupDestination;
use crate::native_backup::unified_restore::BackupHandlerRegistry;
use crate::native_backup::{
    BackupDataChangedCallerIdentity, BackupDataChangedDependencies, UserBackupDataChangedAuthority,
};

/// `PackageManager`'s install-time sentinel requesting Backup user-system routing.
pub const USER_ALL: i32 = -1;
/// Android's system-user identifier used when Package supplies [`USER_ALL`].
pub const USER_SYSTEM: i32 = 0;
/// Android system UID authorized to submit Package restore-at-install work.
pub const SYSTEM_UID: u32 = 1000;

const MAX_PENDING_OPERATIONS: usize = 16_384;
const MAX_PACKAGE_NAME_BYTES: usize = 255;
const MAX_TRANSPORT_ID_BYTES: usize = 4_096;

fn lock<'a, T>(mutex: &'a Mutex<T>, what: &str) -> Result<MutexGuard<'a, T>, String> {
    mutex
        .lock()
        .map_err(|_| format!("Native Backup {what} lock poisoned"))
}

// Existing Native diagnostics remain opaque; this does not declare a Throwable class.
fn construction_diagnostic(message: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}

/// Binder identity facts retained only for the duration of one entry call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupCallerIdentity {
    /// Full Binder calling UID captured before clearing calling identity.
    pub uid: u32,
    /// User associated with the Binder caller.
    pub user_id: i32,
    /// Whether the caller passed `INTERACT_ACROSS_USERS_FULL` enforcement.
    pub interact_across_users_full: bool,
}

impl BackupCallerIdentity {
    fn enforce_target_user(self, target_user: i32) -> Result<(), String> {
        if self.user_id != target_user && !self.interact_across_users_full {
            return Err(format!(
                "Backup caller uid {} lacks INTERACT_ACROSS_USERS_FULL for user {}",
                self.uid, target_user
            ));
        }
        Ok(())
    }
}

/// Backup-owned restore token facts loaded from the per-user ancestral token record and processed
/// packages journal.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserRestoreAtInstallFacts {
    /// Live `Settings.Secure.BACKUP_AUTO_RESTORE` policy for this Backup user.
    pub auto_restore: bool,
    /// Restore-set token inherited from the user's ancestral dataset.
    pub ancestral_restore_token: u64,
    /// Token of the current dataset, used only for packages present in that dataset journal.
    pub current_restore_token: u64,
    /// Package names recorded as present in the current restore dataset.
    pub current_dataset_packages: BTreeSet<String>,
    /// Destination type associated with the ancestral restore token.
    pub ancestral_backup_destination: BackupDestination,
    /// Whether restore policy excludes user-facing data for this user/destination.
    pub skip_user_facing_data: bool,
}

impl UserRestoreAtInstallFacts {
    fn restore_token_for(&self, package_name: &str) -> (u64, BackupDestination) {
        if self.current_restore_token != 0 && self.current_dataset_packages.contains(package_name) {
            (self.current_restore_token, BackupDestination::Cloud)
        } else {
            (
                self.ancestral_restore_token,
                if self.ancestral_backup_destination == BackupDestination::DeviceTransfer
                    && self.ancestral_restore_token != 0
                {
                    BackupDestination::DeviceTransfer
                } else {
                    BackupDestination::Cloud
                },
            )
        }
    }
}

/// Process-local identity of one acquired current transport connection. The real transport
/// runtime owns its Binder connection and wakelock until the unified task reaches `FINAL`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RestoreTransportIdentity {
    /// Flattened transport service component selected by the per-user `TransportManager`.
    pub component: String,
    /// Positive process-local connection/lease generation assigned by the service connector.
    pub connection_generation: u64,
}

/// Work handed to Backup's real transport/agent restore engine on the per-user Backup Handler.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RestoreAtInstallWork {
    /// Positive process-local Backup operation identifier.
    pub operation_id: u64,
    /// Concrete user whose Backup Handler and transport own the restore.
    pub user_id: i32,
    /// Freshly installed package selected for the single-package restore queue.
    pub package_name: String,
    /// Positive `PackageManager` running-install token completed after Backup reaches terminal state.
    pub package_install_token: i32,
    /// Selected ancestral or current transport restore-set token.
    pub restore_set_token: u64,
    /// Cloud or device-transfer policy applied to eligibility checks.
    pub backup_destination: BackupDestination,
    /// Whether eligibility must suppress user-facing data for this restore.
    pub skip_user_facing_data: bool,
    /// Exact acquired transport lease transferred to the unified restore runtime.
    pub transport: RestoreTransportIdentity,
}

/// Why the real unified restore task reached its terminal state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RestoreTerminalStatus {
    /// Transport, metadata, eligibility, agent data, and cleanup completed successfully.
    Complete,
    /// No nonzero restore-set token or package data was available.
    NoData,
    /// Auto-restore or eligibility policy intentionally skipped application data.
    PolicySkipped,
    /// Transport connection, protocol, metadata, or full-stream input failed.
    TransportFailure,
    /// The application agent or its data cleanup failed without a transport-fatal error.
    AgentFailure,
    /// Backup's operation timeout terminated agent or stream processing.
    TimedOut,
}

/// Terminal report from the complete Backup restore engine.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RestoreAtInstallTerminal {
    /// Operation identifier echoed from the accepted restore work.
    pub operation_id: u64,
    /// Exact transport generation whose session reached terminal cleanup.
    pub transport: RestoreTransportIdentity,
    /// Whether restore launched or bound the application process.
    pub did_launch: bool,
    /// Classified API-34 terminal outcome used for Backup accounting.
    pub status: RestoreTerminalStatus,
    /// Must be true before a failed/abandoned restore that launched an agent can release Package.
    /// It means AOSP's incoherent app-data cleanup and agent/transport resource teardown finished.
    pub failure_cleanup_complete: bool,
}

/// One-shot unified-restore completion executed on the same per-user Backup Handler.
pub type RestoreAtInstallTerminalCallback =
    Box<dyn FnOnce(RestoreAtInstallTerminal) + Send + 'static>;

/// Backup-internal dependency closure for Android 14's transport plus unified restore task.
///
/// This is not an optional effect sink: the per-user service is not reported ready until this
/// endpoint is attached. `start_restore` returning `Ok` transfers the acquired transport lease to
/// the runtime. Every terminal path must dispose it and finish/abort the transport session before
/// invoking the callback. If an agent was launched and restore failed, app-data cleanup must also
/// finish first. The terminal callback must run on the same per-user Backup Handler that accepted
/// `start_restore`; this preserves API-34's synchronous `finishPackageInstall` before the next
/// pending restore and the task-finished transport/wakelock release. `start_restore` may return an
/// error only before an agent is launched and before ownership of the transport lease transfers;
/// all later errors are terminal callback results with cleanup facts.
pub trait BackupRestoreAtInstallRuntime: Send + Sync + 'static {
    /// Reports whether all transport, metadata, agent, staging, and wakelock owners are ready.
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    /// Acquires the currently selected transport's process-local connection lease.
    ///
    /// `Ok(None)` is the AOSP selected-but-unregistered/no-live-transport skip case.
    fn acquire_current_transport(
        &self,
        user_id: i32,
    ) -> Result<Option<RestoreTransportIdentity>, String>;

    /// Releases a lease when policy/no-data handling skips before unified restore starts.
    fn release_unstarted_transport(
        &self,
        user_id: i32,
        transport: &RestoreTransportIdentity,
    ) -> Result<(), String>;

    /// Transfers work and its transport lease to the asynchronous unified restore task.
    fn start_restore(
        &self,
        work: RestoreAtInstallWork,
        terminal: RestoreAtInstallTerminalCallback,
    ) -> Result<(), String>;

    /// Per-user Backup service teardown. This releases live resources and drops tasks without
    /// replaying or completing Package tokens in a later service lifetime.
    fn stop_user(&self, user_id: i32) -> Result<(), String>;
}

/// Write-once readiness slot for the real transport and unified-restore runtime.
#[derive(Default)]
pub struct BackupRestoreAtInstallRuntimeSlot {
    runtime: Mutex<Option<Arc<dyn BackupRestoreAtInstallRuntime>>>,
}

impl BackupRestoreAtInstallRuntimeSlot {
    /// Attaches the process-wide runtime once; replacement would orphan live transport leases.
    pub fn attach(&self, runtime: Arc<dyn BackupRestoreAtInstallRuntime>) -> Result<(), String> {
        let mut slot = lock(&self.runtime, "restore runtime readiness")?;
        if slot.is_some() {
            return Err("Native Backup restore runtime was attached more than once".to_owned());
        }
        *slot = Some(runtime);
        Ok(())
    }

    fn get(&self) -> Result<Option<Arc<dyn BackupRestoreAtInstallRuntime>>, String> {
        Ok(lock(&self.runtime, "restore runtime readiness")?.clone())
    }

    /// Reports whether the runtime endpoint has been attached, without implying per-user readiness.
    pub fn is_ready(&self) -> Result<bool, String> {
        Ok(lock(&self.runtime, "restore runtime readiness")?.is_some())
    }

    fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
        let runtime = self.get()?;
        match runtime {
            Some(runtime) => runtime.is_user_ready(user_id),
            None => Ok(false),
        }
    }
}

/// Write-once slot for `PackageManager`'s post-restore token completion endpoint.
#[derive(Default)]
pub struct PackageInstallCompletionSlot {
    completion: Mutex<Option<Arc<dyn PackageInstallPostRestoreCompletion>>>,
}

impl PackageInstallCompletionSlot {
    /// Attaches the Package-owned completion endpoint once for this system-server lifetime.
    pub fn attach(
        &self,
        completion: Arc<dyn PackageInstallPostRestoreCompletion>,
    ) -> Result<(), String> {
        let mut slot = lock(&self.completion, "Package completion readiness")?;
        if slot.is_some() {
            return Err("Native Backup Package completion was attached more than once".to_owned());
        }
        *slot = Some(completion);
        Ok(())
    }

    fn get(&self) -> Result<Option<Arc<dyn PackageInstallPostRestoreCompletion>>, String> {
        Ok(lock(&self.completion, "Package completion readiness")?.clone())
    }

    /// Reports whether Package completion can be invoked on terminal restore paths.
    pub fn is_ready(&self) -> Result<bool, String> {
        Ok(lock(&self.completion, "Package completion readiness")?.is_some())
    }
}

/// Result of handing a positive Package install token to the per-user Backup authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RestoreAtInstallSubmission {
    /// Backup owns the positive Package token for this `system_server` lifetime and will complete
    /// it asynchronously on the per-user Backup Handler.
    Accepted {
        /// Positive process-local identifier of the queued restore operation.
        operation_id: u64,
    },
    /// There is no live per-user Backup authority. Package retains responsibility for POST_INSTALL.
    UserNotReady,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PendingPhase {
    Queued,
    InFlight,
    Completing,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct PendingInstallRestore {
    operation_id: u64,
    user_id: i32,
    package_name: String,
    package_install_token: i32,
    restore_set_token: u64,
    backup_destination: BackupDestination,
    skip_user_facing_data: bool,
    phase: PendingPhase,
    transport: Option<RestoreTransportIdentity>,
    did_launch: bool,
    terminal_status: Option<RestoreTerminalStatus>,
    runtime_in_progress: bool,
    completion_in_progress: bool,
}

impl PendingInstallRestore {
    fn work(&self) -> Result<RestoreAtInstallWork, String> {
        Ok(RestoreAtInstallWork {
            operation_id: self.operation_id,
            user_id: self.user_id,
            package_name: self.package_name.clone(),
            package_install_token: self.package_install_token,
            restore_set_token: self.restore_set_token,
            backup_destination: self.backup_destination,
            skip_user_facing_data: self.skip_user_facing_data,
            transport: self
                .transport
                .clone()
                .ok_or_else(|| "in-flight Backup restore has no transport identity".to_owned())?,
        })
    }
}

#[derive(Default)]
struct UserInstallRestoreState {
    lifecycle_ready: bool,
    facts: Option<UserRestoreAtInstallFacts>,
    next_operation_id: u64,
    pending: BTreeMap<u64, PendingInstallRestore>,
    package_tokens: BTreeMap<i32, u64>,
}

/// One Android 14 per-user `backup-$userId` `HandlerThread`. The top-level Backup service retains
/// only its executor; no install-specific thread is created.
struct OwnedBackupHandler {
    executor: HandlerExecutor,
    thread: Mutex<Option<HandlerThread>>,
}

impl OwnedBackupHandler {
    fn start(user_id: i32) -> Result<Self, CallbackFailure> {
        let thread = HandlerThread::start(format!("backup-{user_id}"), THREAD_PRIORITY_BACKGROUND)
            .map_err(callback_failure_from_io)?;
        let queue = thread.looper_queue();
        let handler = Handler::new_on_queue(queue.as_ref())?;
        let executor = HandlerExecutor::new(&handler);
        Ok(Self {
            executor,
            thread: Mutex::new(Some(thread)),
        })
    }

    fn execute(&self, task: impl FnOnce() + Send + 'static) -> Result<(), String> {
        self.executor
            .execute(task)
            .map_err(|error| format!("per-user Backup Handler rejected work: {error}"))
    }

    fn executor(&self) -> HandlerExecutor {
        self.executor.clone()
    }

    fn stop(&self) -> Result<(), String> {
        let thread = lock(&self.thread, "HandlerThread lifecycle")?.take();
        let Some(thread) = thread else { return Ok(()) };
        thread
            .quit(true)
            .map(|_| ()) // Original per-user shutdown does not return the Thread boolean.
            .map_err(|error| format!("quit per-user Backup HandlerThread: {error}"))
    }
}

// Field Drop releases only the existing Handler/Thread SDK references. AOSP has no implicit
// quit/join on construction failure or final reference release.

/// Per-user restore-at-install authority. All state transitions after Binder entry run on the
/// existing AOSP Backup Handler thread for this user.
pub struct UserBackupInstallRestoreAuthority {
    user_id: i32,
    state: Mutex<UserInstallRestoreState>,
    handler: OwnedBackupHandler,
    data_changed: Option<Arc<UserBackupDataChangedAuthority>>,
    runtime: Arc<BackupRestoreAtInstallRuntimeSlot>,
    package_completion: Arc<PackageInstallCompletionSlot>,
}

impl UserBackupInstallRestoreAuthority {
    /// Creates one per-user authority and its API-34 `backup-<user>` `HandlerThread`.
    pub fn new(
        user_id: i32,
        runtime: Arc<BackupRestoreAtInstallRuntimeSlot>,
        package_completion: Arc<PackageInstallCompletionSlot>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        Self::new_with_data_changed(user_id, runtime, package_completion, None)
    }

    fn new_with_data_changed(
        user_id: i32,
        runtime: Arc<BackupRestoreAtInstallRuntimeSlot>,
        package_completion: Arc<PackageInstallCompletionSlot>,
        data_changed_dependencies: Option<BackupDataChangedDependencies>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        if user_id < 0 {
            return Err(construction_diagnostic(format!("invalid concrete Backup user {user_id}")));
        }
        let data_changed = data_changed_dependencies
            .map(|dependencies| UserBackupDataChangedAuthority::new(user_id, dependencies))
            .transpose().map_err(construction_diagnostic)?;
        Ok(Arc::new(Self {
            user_id,
            state: Mutex::new(UserInstallRestoreState {
                lifecycle_ready: false,
                facts: None,
                next_operation_id: 1,
                pending: BTreeMap::new(),
                package_tokens: BTreeMap::new(),
            }),
            handler: OwnedBackupHandler::start(user_id)?,
            data_changed,
            runtime,
            package_completion,
        }))
    }

    /// Publishes or withdraws per-user Backup lifecycle readiness and restore-token facts.
    pub fn set_lifecycle_ready(
        &self,
        ready: bool,
        facts: Option<UserRestoreAtInstallFacts>,
    ) -> Result<(), String> {
        if ready && facts.is_none() {
            return Err("ready Backup user requires restore token facts".to_owned());
        }
        let mut state = lock(&self.state, "per-user restore state")?;
        state.lifecycle_ready = ready;
        state.facts = facts;
        Ok(())
    }

    /// Replaces live token/dataset policy facts for an already-ready Backup user.
    pub fn update_facts(&self, facts: UserRestoreAtInstallFacts) -> Result<(), String> {
        let mut state = lock(&self.state, "per-user restore state")?;
        if !state.lifecycle_ready {
            return Err(format!(
                "Backup user {} is not lifecycle-ready",
                self.user_id
            ));
        }
        state.facts = Some(facts);
        Ok(())
    }

    /// Reports combined lifecycle, runtime, and Package-completion readiness for this user.
    pub fn is_ready(&self) -> Result<bool, String> {
        let owner_ready = {
            let state = lock(&self.state, "per-user restore state")?;
            state.lifecycle_ready && state.facts.is_some()
        };
        Ok(owner_ready
            && self.runtime.is_user_ready(self.user_id)?
            && self.package_completion.is_ready()?)
    }

    fn submit(
        self: &Arc<Self>,
        package_name: &str,
        package_install_token: i32,
    ) -> Result<RestoreAtInstallSubmission, String> {
        validate_package_request(package_name, package_install_token)?;
        if !self.is_ready()? {
            return Ok(RestoreAtInstallSubmission::UserNotReady);
        }

        let operation_id = {
            let mut state = lock(&self.state, "per-user restore state")?;
            if let Some(operation_id) = state.package_tokens.get(&package_install_token).copied() {
                let existing = state.pending.get(&operation_id).ok_or_else(|| {
                    "Backup Package token index references missing operation".to_owned()
                })?;
                return Err(format!(
                    "Package install token {} is already bound to user {} package {}",
                    package_install_token, existing.user_id, existing.package_name
                ));
            }
            if state.pending.len() >= MAX_PENDING_OPERATIONS {
                return Err("Backup restore-at-install in-memory queue is full".to_owned());
            }
            let operation_id = allocate_operation_id(&mut state)?;
            let operation = PendingInstallRestore {
                operation_id,
                user_id: self.user_id,
                package_name: package_name.to_owned(),
                package_install_token,
                restore_set_token: 0,
                backup_destination: BackupDestination::Cloud,
                skip_user_facing_data: false,
                phase: PendingPhase::Queued,
                transport: None,
                did_launch: false,
                terminal_status: None,
                runtime_in_progress: false,
                completion_in_progress: false,
            };
            state.pending.insert(operation_id, operation);
            state
                .package_tokens
                .insert(package_install_token, operation_id);
            operation_id
        };

        if let Err(error) = self.post_drive(operation_id) {
            let mut state = lock(&self.state, "per-user restore state")?;
            if let Some(operation) = state.pending.remove(&operation_id) {
                state
                    .package_tokens
                    .remove(&operation.package_install_token);
            }
            return Err(error);
        }
        Ok(RestoreAtInstallSubmission::Accepted { operation_id })
    }

    /// Returns the number of process-local Package tokens awaiting terminal completion.
    pub fn pending_count(&self) -> Result<usize, String> {
        Ok(lock(&self.state, "per-user restore state")?.pending.len())
    }

    fn post_drive(self: &Arc<Self>, operation_id: u64) -> Result<(), String> {
        let authority = Arc::clone(self);
        self.handler
            .execute(move || authority.drive_on_handler(operation_id))
    }

    fn drive_on_handler(self: &Arc<Self>, operation_id: u64) {
        let phase = match lock(&self.state, "per-user restore state").and_then(|state| {
            state
                .pending
                .get(&operation_id)
                .map(|operation| operation.phase)
                .ok_or_else(|| format!("unknown Backup operation {operation_id}"))
        }) {
            Ok(phase) => phase,
            Err(_) => return,
        };
        let result = match phase {
            PendingPhase::Queued => self.start_on_handler(operation_id),
            PendingPhase::InFlight => Ok(()),
            PendingPhase::Completing => Ok(()),
        };
        // Runtime failures are terminalized by `start_on_handler`; a live in-flight task owns its
        // callback. There is deliberately no restart/recovery path for this process-local table.
        let _ = result;
    }

    fn start_on_handler(self: &Arc<Self>, operation_id: u64) -> Result<(), String> {
        let runtime = self
            .runtime
            .get()?
            .ok_or_else(|| "Backup restore runtime is not attached".to_owned())?;
        let (package_name, facts) = {
            let state = lock(&self.state, "per-user restore state")?;
            let operation = state
                .pending
                .get(&operation_id)
                .ok_or_else(|| format!("unknown Backup operation {operation_id}"))?;
            let facts = state
                .facts
                .clone()
                .ok_or_else(|| format!("Backup user {} lost restore facts", self.user_id))?;
            (operation.package_name.clone(), facts)
        };

        // UserBackupManagerService obtains the current transport before evaluating auto-restore.
        let transport = match runtime.acquire_current_transport(self.user_id) {
            Ok(transport) => transport,
            Err(error) => {
                self.mark_completing_and_finish(
                    operation_id,
                    false,
                    RestoreTerminalStatus::TransportFailure,
                )?;
                return Err(error);
            }
        };
        let (restore_set_token, backup_destination) = facts.restore_token_for(&package_name);
        if restore_set_token == 0 || transport.is_none() || !facts.auto_restore {
            let release_error = if let Some(transport) = transport.as_ref() {
                runtime
                    .release_unstarted_transport(self.user_id, transport)
                    .err()
            } else {
                None
            };
            self.mark_completing_and_finish(
                operation_id,
                false,
                if restore_set_token == 0 {
                    RestoreTerminalStatus::NoData
                } else {
                    RestoreTerminalStatus::PolicySkipped
                },
            )?;
            if let Some(error) = release_error {
                return Err(error);
            }
            return Ok(());
        }
        let transport = transport.ok_or_else(|| {
            "Backup current transport disappeared after restore skip evaluation".to_owned()
        })?;
        if let Err(error) = validate_transport_identity(&transport) {
            let _ = runtime.release_unstarted_transport(self.user_id, &transport);
            self.mark_completing_and_finish(
                operation_id,
                false,
                RestoreTerminalStatus::TransportFailure,
            )?;
            return Err(error);
        }

        let work_result = (|| {
            let mut state = lock(&self.state, "per-user restore state")?;
            let operation = state
                .pending
                .get_mut(&operation_id)
                .ok_or_else(|| format!("unknown Backup operation {operation_id}"))?;
            if operation.phase != PendingPhase::Queued {
                return Err(format!("Backup operation {operation_id} was started twice"));
            }
            operation.restore_set_token = restore_set_token;
            operation.backup_destination = backup_destination;
            operation.skip_user_facing_data = facts.skip_user_facing_data;
            operation.transport = Some(transport.clone());
            operation.phase = PendingPhase::InFlight;
            operation.runtime_in_progress = true;
            operation.work()
        })();
        let work = match work_result {
            Ok(work) => work,
            Err(error) => {
                let _ = runtime.release_unstarted_transport(self.user_id, &transport);
                self.mark_completing_and_finish(
                    operation_id,
                    false,
                    RestoreTerminalStatus::TransportFailure,
                )?;
                return Err(error);
            }
        };

        let callback = self.terminal_callback(operation_id);
        if let Err(error) = runtime.start_restore(work, callback) {
            if let Ok(mut state) = self.state.lock() {
                if let Some(operation) = state.pending.get_mut(&operation_id) {
                    operation.runtime_in_progress = false;
                }
            }
            // Ownership did not transfer when start failed.
            let _ = runtime.release_unstarted_transport(self.user_id, &transport);
            self.mark_completing_and_finish(
                operation_id,
                false,
                RestoreTerminalStatus::TransportFailure,
            )?;
            return Err(error);
        }
        Ok(())
    }

    fn terminal_callback(self: &Arc<Self>, operation_id: u64) -> RestoreAtInstallTerminalCallback {
        let weak = Arc::downgrade(self);
        Box::new(move |terminal| {
            let Some(authority) = weak.upgrade() else { return };
            // The attached Native unified runtime is required to invoke terminal on this same
            // per-user Backup Handler. Keep Package completion synchronous here: API 34 performs
            // it inside `finalizeRestore()` before pending-restore promotion and listener cleanup.
            let _ = authority.accept_terminal_on_handler(operation_id, terminal);
        })
    }

    fn accept_terminal_on_handler(
        self: &Arc<Self>,
        operation_id: u64,
        terminal: RestoreAtInstallTerminal,
    ) -> Result<(), String> {
        if terminal.operation_id != operation_id {
            return Err(format!(
                "Backup terminal operation {} does not match {}",
                terminal.operation_id, operation_id
            ));
        }
        let mut state = lock(&self.state, "per-user restore state")?;
        let previous = state
            .pending
            .get(&operation_id)
            .ok_or_else(|| format!("late terminal for unknown Backup operation {operation_id}"))?;
        if previous.phase != PendingPhase::InFlight {
            return Err(format!(
                "duplicate terminal for Backup operation {operation_id}"
            ));
        }
        if previous.transport.as_ref() != Some(&terminal.transport) {
            return Err(format!(
                "Backup terminal transport does not match operation {operation_id}"
            ));
        }
        if terminal.did_launch
            && terminal.status != RestoreTerminalStatus::Complete
            && !terminal.failure_cleanup_complete
        {
            return Err(format!(
                "Backup operation {operation_id} launched an agent but failure cleanup is incomplete"
            ));
        }
        {
            let operation = state
                .pending
                .get_mut(&operation_id)
                .ok_or_else(|| format!("unknown Backup operation {operation_id}"))?;
            operation.phase = PendingPhase::Completing;
            operation.runtime_in_progress = false;
            operation.did_launch = terminal.did_launch;
            operation.terminal_status = Some(terminal.status);
        }
        drop(state);
        self.complete_on_handler(operation_id)
    }

    fn mark_completing_and_finish(
        self: &Arc<Self>,
        operation_id: u64,
        did_launch: bool,
        status: RestoreTerminalStatus,
    ) -> Result<(), String> {
        let mut state = lock(&self.state, "per-user restore state")?;
        state
            .pending
            .get(&operation_id)
            .ok_or_else(|| format!("unknown Backup operation {operation_id}"))?;
        {
            let operation = state
                .pending
                .get_mut(&operation_id)
                .ok_or_else(|| format!("unknown Backup operation {operation_id}"))?;
            operation.phase = PendingPhase::Completing;
            operation.runtime_in_progress = false;
            operation.did_launch = did_launch;
            operation.terminal_status = Some(status);
            operation.transport = None;
        }
        drop(state);
        self.complete_on_handler(operation_id)
    }

    fn complete_on_handler(self: &Arc<Self>, operation_id: u64) -> Result<(), String> {
        let completion = self
            .package_completion
            .get()?
            .ok_or_else(|| "Package install completion is not attached".to_owned())?;
        let (package_token, did_launch) = {
            let mut state = lock(&self.state, "per-user restore state")?;
            let operation = state
                .pending
                .get_mut(&operation_id)
                .ok_or_else(|| format!("unknown Backup operation {operation_id}"))?;
            if operation.phase != PendingPhase::Completing {
                return Err(format!(
                    "Backup operation {operation_id} is not ready for Package completion"
                ));
            }
            if operation.completion_in_progress {
                return Ok(());
            }
            operation.completion_in_progress = true;
            (operation.package_install_token, operation.did_launch)
        };

        if let Err(error) = completion.finish_package_install(package_token, did_launch) {
            if let Ok(mut state) = self.state.lock() {
                if let Some(operation) = state.pending.get_mut(&operation_id) {
                    operation.completion_in_progress = false;
                }
            }
            return Err(error);
        }

        let mut state = lock(&self.state, "per-user restore state")?;
        let operation = state
            .pending
            .remove(&operation_id)
            .ok_or_else(|| format!("completed Backup operation {operation_id} disappeared"))?;
        state
            .package_tokens
            .remove(&operation.package_install_token);
        Ok(())
    }

    /// Stops runtime resources and then quits the exact per-user Backup Handler without replay.
    pub fn stop(self: &Arc<Self>) -> Result<(), String> {
        // API 34 BackupHandler stop drops its remaining messages. There is no per-install journal
        // and no replay into a later per-user service instance.
        let runtime_error = self
            .runtime
            .get()?
            .and_then(|runtime| runtime.stop_user(self.user_id).err());
        let handler_result = self.handler.stop();
        if let Some(error) = runtime_error {
            let _ = handler_result;
            return Err(error);
        }
        handler_result
    }
}

fn allocate_operation_id(state: &mut UserInstallRestoreState) -> Result<u64, String> {
    let start = state.next_operation_id.max(1);
    let mut candidate = start;
    loop {
        if !state.pending.contains_key(&candidate) {
            state.next_operation_id = if candidate == u64::MAX {
                1
            } else {
                candidate + 1
            };
            return Ok(candidate);
        }
        candidate = if candidate == u64::MAX {
            1
        } else {
            candidate + 1
        };
        if candidate == start {
            return Err("Backup restore-at-install operation id space is exhausted".to_owned());
        }
    }
}

fn validate_package_request(package_name: &str, package_install_token: i32) -> Result<(), String> {
    if package_install_token <= 0 {
        return Err("Backup restore-at-install requires a positive Package token".to_owned());
    }
    if package_name.is_empty() || package_name.len() > MAX_PACKAGE_NAME_BYTES {
        return Err("Backup restore-at-install package name has invalid length".to_owned());
    }
    if package_name.starts_with('.')
        || package_name.ends_with('.')
        || package_name.split('.').any(|part| {
            part.is_empty()
                || !part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
    {
        return Err(format!(
            "Backup restore-at-install has invalid package name {package_name}"
        ));
    }
    Ok(())
}

fn validate_transport_identity(transport: &RestoreTransportIdentity) -> Result<(), String> {
    if transport.component.is_empty() || transport.component.len() > MAX_TRANSPORT_ID_BYTES {
        return Err("Backup transport identity has invalid component length".to_owned());
    }
    if transport.component.as_bytes().contains(&0) || transport.connection_generation == 0 {
        return Err("Backup transport identity is invalid for this process".to_owned());
    }
    Ok(())
}

/// Multi-user `BackupManagerService` routing surface for Package install.
pub struct BackupInstallRestoreAuthority {
    users: Mutex<BTreeMap<i32, Arc<UserBackupInstallRestoreAuthority>>>,
    runtime: Arc<BackupRestoreAtInstallRuntimeSlot>,
    package_completion: Arc<PackageInstallCompletionSlot>,
    handler_scheduler: Arc<BackupHandlerRegistry>,
}

impl BackupInstallRestoreAuthority {
    /// Creates the multi-user router and its unattached write-once runtime endpoints.
    pub fn new() -> Self {
        Self {
            users: Mutex::new(BTreeMap::new()),
            runtime: Arc::new(BackupRestoreAtInstallRuntimeSlot::default()),
            package_completion: Arc::new(PackageInstallCompletionSlot::default()),
            handler_scheduler: Arc::new(BackupHandlerRegistry::default()),
        }
    }

    /// Returns the process-wide slot into which Integration attaches unified restore.
    pub fn runtime_slot(&self) -> Arc<BackupRestoreAtInstallRuntimeSlot> {
        Arc::clone(&self.runtime)
    }

    /// Returns the slot into which Package attaches `finishPackageInstall` completion.
    pub fn package_completion_slot(&self) -> Arc<PackageInstallCompletionSlot> {
        Arc::clone(&self.package_completion)
    }

    /// Returns the registry used by unified restore to post onto each user's Backup Handler.
    pub fn handler_scheduler(&self) -> Arc<BackupHandlerRegistry> {
        Arc::clone(&self.handler_scheduler)
    }

    /// Starts one per-user Backup service, attaches its Handler, then publishes lifecycle facts.
    pub fn start_user(
        &self,
        user_id: i32,
        facts: UserRestoreAtInstallFacts,
    ) -> Result<Arc<UserBackupInstallRestoreAuthority>, CallbackFailure> {
        self.start_user_inner(user_id, facts, None)
    }

    /// Starts the same per-user Backup service with its data-changed dependencies attached.
    ///
    /// This is the API-34 construction point: it creates no additional Handler or user registry.
    /// Before user startup, dataChanged returns without dispatch as in BackupManagerService.
    /// Once published, the user's dataChanged path requires these real dependencies.
    pub fn start_user_with_data_changed(
        &self,
        user_id: i32,
        facts: UserRestoreAtInstallFacts,
        data_changed_dependencies: BackupDataChangedDependencies,
    ) -> Result<Arc<UserBackupInstallRestoreAuthority>, CallbackFailure> {
        self.start_user_inner(user_id, facts, Some(data_changed_dependencies))
    }

    fn start_user_inner(
        &self,
        user_id: i32,
        facts: UserRestoreAtInstallFacts,
        data_changed_dependencies: Option<BackupDataChangedDependencies>,
    ) -> Result<Arc<UserBackupInstallRestoreAuthority>, CallbackFailure> {
        let mut users = lock(&self.users, "user service registry").map_err(construction_diagnostic)?;
        let vacant = match users.entry(user_id) {
            Entry::Occupied(_) => {
                return Err(construction_diagnostic(format!(
                    "Backup service for user {user_id} was started twice"
                )))
            }
            Entry::Vacant(vacant) => vacant,
        };
        let authority = UserBackupInstallRestoreAuthority::new_with_data_changed(
            user_id,
            Arc::clone(&self.runtime),
            Arc::clone(&self.package_completion),
            data_changed_dependencies,
        )?;
        self.handler_scheduler
            .attach(user_id, authority.handler.executor()).map_err(construction_diagnostic)?;
        if let Err(error) = authority.set_lifecycle_ready(true, Some(facts)) {
            let _ = self.handler_scheduler.detach(user_id);
            return Err(construction_diagnostic(error));
        }
        vacant.insert(Arc::clone(&authority));
        Ok(authority)
    }

    /// Applies `BackupManagerService.dataChanged(package)` for the caller's own user.
    ///
    /// Target selection happens before posting, exactly as in API 34. Pending dedupe, journal
    /// append, and KeyValueBackupJob scheduling then run in FIFO order on the existing per-user
    /// Backup Handler. An absent per-user service is the original dataChangedForUser early
    /// return, before target selection or scheduling. A published user's missing dependencies
    /// remain an explicit implementation failure.
    pub fn data_changed(
        &self,
        caller: BackupDataChangedCallerIdentity,
        package_name: &str,
    ) -> Result<(), String> {
        if caller.user_id < 0 {
            return Err(format!(
                "Backup dataChanged caller has invalid user {}",
                caller.user_id
            ));
        }
        let user = lock(&self.users, "user service registry")?
            .get(&caller.user_id)
            .cloned();
        let Some(user) = user else {
            // BackupManagerService.dataChangedForUser checks mUserServices, not transport,
            // restore-runtime or JobScheduler readiness. Lifecycle starts this user only from
            // onUserUnlocking; notifications before that point have no further effects.
            return Ok(());
        };
        let data_changed = user.data_changed.clone().ok_or_else(|| {
            format!(
                "Backup dataChanged dependencies are not attached for user {}",
                caller.user_id
            )
        })?;
        let Some(stage) = data_changed.select_target(caller, package_name)? else {
            return Ok(());
        };
        let package_name = package_name.to_owned();
        user.handler
            .execute(move || data_changed.record_and_schedule(package_name, stage))
    }

    /// Applies user mapping and cross-user enforcement before reporting full restore readiness.
    pub fn is_user_ready_for_backup(
        &self,
        caller: BackupCallerIdentity,
        user_id: i32,
    ) -> Result<bool, String> {
        let user_id = map_install_user(user_id);
        caller.enforce_target_user(user_id)?;
        let user = lock(&self.users, "user service registry")?
            .get(&user_id)
            .cloned();
        match user {
            Some(user) => user.is_ready(),
            None => Ok(false),
        }
    }

    /// Accepts a fresh-install Package token for asynchronous restore on the user's Backup Handler.
    pub fn restore_at_install(
        self: &Arc<Self>,
        caller: BackupCallerIdentity,
        user_id: i32,
        package_name: &str,
        package_install_token: i32,
    ) -> Result<RestoreAtInstallSubmission, String> {
        let user_id = map_install_user(user_id);
        caller.enforce_target_user(user_id)?;
        if caller.uid != SYSTEM_UID {
            return Err(format!(
                "non-system uid {} attempted restore-at-install",
                caller.uid
            ));
        }
        let user = lock(&self.users, "user service registry")?
            .get(&user_id)
            .cloned();
        match user {
            Some(user) => user.submit(package_name, package_install_token),
            None => Ok(RestoreAtInstallSubmission::UserNotReady),
        }
    }

    /// Detaches Handler routing before stopping the user's runtime resources and `HandlerThread`.
    pub fn stop_user(&self, user_id: i32) -> Result<(), String> {
        let authority = lock(&self.users, "user service registry")?.remove(&user_id);
        if let Some(authority) = authority {
            authority.set_lifecycle_ready(false, None)?;
            // Reject new unified-task posts before shutting down the exact per-user Handler.
            let detach_result = self.handler_scheduler.detach(user_id);
            let stop_result = authority.stop();
            detach_result?;
            stop_result?;
        }
        Ok(())
    }
}

impl Default for BackupInstallRestoreAuthority {
    fn default() -> Self {
        Self::new()
    }
}

fn map_install_user(user_id: i32) -> i32 {
    if user_id == USER_ALL {
        USER_SYSTEM
    } else {
        user_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operation_ids_are_positive_and_process_local() {
        let mut state = UserInstallRestoreState::default();
        assert_eq!(allocate_operation_id(&mut state).unwrap(), 1);
        assert_eq!(allocate_operation_id(&mut state).unwrap(), 2);
    }

    #[test]
    fn package_token_validation_rejects_nonpositive_values() {
        assert!(validate_package_request("com.example.app", 0).is_err());
        assert!(validate_package_request("com.example.app", -1).is_err());
        assert!(validate_package_request("com.example.app", 1).is_ok());
    }

    #[test]
    fn current_restore_set_requires_processed_package() {
        let facts = UserRestoreAtInstallFacts {
            auto_restore: true,
            ancestral_restore_token: 11,
            current_restore_token: 22,
            current_dataset_packages: BTreeSet::from(["com.example.current".to_owned()]),
            ancestral_backup_destination: BackupDestination::DeviceTransfer,
            skip_user_facing_data: false,
        };
        assert_eq!(
            facts.restore_token_for("com.example.current"),
            (22, BackupDestination::Cloud)
        );
        assert_eq!(
            facts.restore_token_for("com.example.ancestral"),
            (11, BackupDestination::DeviceTransfer)
        );
    }

    #[test]
    fn user_all_maps_only_to_system_user() {
        assert_eq!(map_install_user(USER_ALL), USER_SYSTEM);
        assert_eq!(map_install_user(10), 10);
    }

    #[test]
    fn cross_user_entry_requires_full_cross_user_permission() {
        let caller = BackupCallerIdentity {
            uid: SYSTEM_UID,
            user_id: USER_SYSTEM,
            interact_across_users_full: false,
        };
        assert!(caller.enforce_target_user(10).is_err());
        assert!(caller.enforce_target_user(USER_SYSTEM).is_ok());
    }
}
