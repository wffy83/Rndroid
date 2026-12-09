// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 `PerformUnifiedRestoreTask` queue for restore-at-install.
//!
//! Transport metadata, version/signature policy, single-package queueing and `FINAL` resource
//! ordering are Backup-owned here. Agent binding, key/value app-data restore and the full-stream
//! engine remain explicit hard dependencies; absence of any dependency prevents runtime attach.

use binder::ParcelFileDescriptor;
use native_handler_runtime::HandlerExecutor;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use crate::native_backup::metadata::{
    BackupDataEntitySource, BackupEligibilityRules, InstalledRestorePackageFacts,
    PackageManagerBackupMetadataDecoder, PackageManagerRestoreMetadata, PackageRestoreMetadata,
    RestoreEligibility,
};
use crate::native_backup::transport::{
    BackupRestoreDescription, BackupTransportPackage, IBackupTransportNativeClient,
    NativeTransportConnection, NativeTransportManager, RESTORE_DATA_FULL_STREAM,
    RESTORE_DATA_KEY_VALUE, TRANSPORT_OK,
};
use crate::native_backup::{
    BackupRestoreAtInstallRuntime, BackupRestoreWidgetEffects, RestoreAtInstallTerminal,
    RestoreAtInstallTerminalCallback, RestoreAtInstallWork, RestoreTerminalStatus,
    RestoreTransportIdentity,
};

fn lock<'a, T>(mutex: &'a Mutex<T>, what: &str) -> Result<MutexGuard<'a, T>, String> {
    mutex
        .lock()
        .map_err(|_| format!("Native Backup unified restore {what} lock poisoned"))
}

/// Posts restore state-machine work onto the existing per-user Backup Handler.
pub trait BackupHandlerScheduler: Send + Sync + 'static {
    /// Enqueues one non-blocking continuation for `user_id` in Backup Handler FIFO order.
    fn post(&self, user_id: i32, task: Box<dyn FnOnce() + Send + 'static>) -> Result<(), String>;
}

/// One acquired API-34 Backup partial-wakelock lease for a restore operation.
pub trait BackupRestoreWakeLockLease: Send + 'static {
    /// Releases this lease; callers invoke it once after all terminal resource cleanup.
    fn release(&mut self) -> Result<(), String>;
}

/// Backup's existing per-user `*backup*-<user>-<thread>` partial wakelock authority.
pub trait BackupRestoreWakeLock: Send + Sync + 'static {
    /// Reports whether the per-user wakelock owner is available to start restore work.
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    /// Acquires the operation-scoped partial wakelock held through the terminal callback.
    fn acquire(
        &self,
        user_id: i32,
        operation_id: u64,
    ) -> Result<Box<dyn BackupRestoreWakeLockLease>, String>;
}

/// Per-user registry of the already-existing `backup-$userId` Handler. It creates no thread and
/// lets the unified task and restore-at-install entry share the exact AOSP queue.
#[derive(Default)]
pub struct BackupHandlerRegistry {
    handlers: Mutex<BTreeMap<i32, HandlerExecutor>>,
}

impl BackupHandlerRegistry {
    /// Attaches the single already-created Backup Handler for a running user.
    pub(in crate::native_backup) fn attach(&self, user_id: i32, handler: HandlerExecutor) -> Result<(), String> {
        let mut handlers = lock(&self.handlers, "Handler registry")?;
        if handlers.contains_key(&user_id) {
            return Err(format!("Backup user {user_id} Handler was attached twice"));
        }
        handlers.insert(user_id, handler);
        Ok(())
    }

    /// Detaches a stopped user's Handler so no later restore can be enqueued to it.
    pub(in crate::native_backup) fn detach(&self, user_id: i32) -> Result<(), String> {
        if lock(&self.handlers, "Handler registry")?
            .remove(&user_id)
            .is_none()
        {
            return Err(format!("Backup user {user_id} Handler was not attached"));
        }
        Ok(())
    }
}

impl BackupHandlerScheduler for BackupHandlerRegistry {
    fn post(&self, user_id: i32, task: Box<dyn FnOnce() + Send + 'static>) -> Result<(), String> {
        let handler = lock(&self.handlers, "Handler registry")?
            .get(&user_id)
            .cloned()
            .ok_or_else(|| format!("Backup user {user_id} Handler is not running"))?;
        handler
            .execute(task)
            .map_err(|error| format!("Backup user {user_id} Handler rejected restore: {error}"))
    }
}

/// Per-operation staging resources for restoring the `@pm@` metadata entity stream.
pub struct PackageManagerMetadataStage {
    /// Writable descriptor passed to the transport's `getRestoreData` operation.
    pub transport_output: ParcelFileDescriptor,
    /// Entity reader consumed by `PackageManagerBackupAgent` metadata decoding.
    pub entities: Arc<dyn BackupDataEntitySource>,
    /// Lifetime guard that closes descriptors and unlinks the metadata stage on drop.
    pub cleanup: Box<dyn BackupRestoreStageCleanup>,
}

/// Per-operation file and pipe endpoints for a key/value application restore.
pub struct KeyValueRestoreStage {
    /// Writable descriptor into which the transport emits key/value entities.
    pub transport_output: ParcelFileDescriptor,
    /// Readable descriptor delivered to the target backup agent.
    pub agent_input: ParcelFileDescriptor,
    /// Writable new-state descriptor delivered to the target backup agent.
    pub agent_new_state: ParcelFileDescriptor,
    /// Backup-owned entity filter and staging cleanup guard.
    pub filter: Box<dyn BackupKeyValueStageFilter>,
    /// Extracted widget entity, retained for restore after the agent succeeds.
    pub widget_data: Option<Vec<u8>>,
}

/// Drop guard for Backup-owned staging descriptors and files.
pub trait BackupRestoreStageCleanup: Send + 'static {}

/// Finishes and validates a transport-produced key/value stream before agent dispatch.
pub trait BackupKeyValueStageFilter: Send + 'static {
    /// Closes the transport write side and returns any filtered widget payload.
    fn finish_transport_write(&mut self) -> Result<Option<Vec<u8>>, String>;
}

/// Backup-owned staging files/pipes. Implementations must use the per-user Backup data/cache
/// directories and unlink/close them on every terminal path.
pub trait BackupRestoreDataStager: Send + Sync + 'static {
    /// Reports whether this user's Backup staging roots and lifecycle are available.
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    /// Allocates isolated staging resources for the first, mandatory `@pm@` restore payload.
    fn package_manager_metadata_stage(
        &self,
        user_id: i32,
        operation_id: u64,
    ) -> Result<PackageManagerMetadataStage, String>;

    /// Allocates isolated transport/agent endpoints for one package key/value payload.
    fn key_value_stage(
        &self,
        user_id: i32,
        operation_id: u64,
        package_name: &str,
    ) -> Result<KeyValueRestoreStage, String>;

    /// Cancels and removes all staging resources owned by a stopping user.
    fn stop_user(&self, user_id: i32) -> Result<(), String>;
}

/// Immutable installed/source facts passed to an app-data restore engine.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupAgentRestoreRequest {
    /// Backup-owned operation identifier shared with timeouts and resource cleanup.
    pub operation_id: u64,
    /// Android user whose installed package and backup dataset are being joined.
    pub user_id: i32,
    /// Restore destination whose policy controls eligibility and data selection.
    pub backup_destination: crate::native_backup::metadata::BackupDestination,
    /// Current installed Package facts validated immediately before agent dispatch.
    pub package: InstalledRestorePackageFacts,
    /// Source version and signing metadata decoded from the transport's `@pm@` payload.
    pub source: PackageRestoreMetadata,
}

/// Exactly-once terminal report from a key/value agent or full-stream feeder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupAgentRestoreTerminal {
    /// Whether AMS launched or bound the target application during restore.
    pub did_launch: bool,
    /// Whether application data and any required cleanup reached a successful terminal state.
    pub success: bool,
    /// Whether the Backup operation timeout, rather than an ordinary agent result, terminated it.
    pub timed_out: bool,
    /// Full-stream transport/archive failure halts the whole unified task; agent failure skips the
    /// target and continues the queue, matching API 34's StreamFeederThread split.
    pub transport_failed: bool,
    /// Whether failed app-data work completed the cleanup required before Package notification.
    pub failure_cleanup_complete: bool,
}

/// One-shot completion delivered back onto the owning per-user Backup Handler.
pub type BackupAgentRestoreCallback = Box<dyn FnOnce(BackupAgentRestoreTerminal) + Send + 'static>;

/// The next owner closure: ActivityManager agent binding plus app-data restore/cleanup.
///
/// `Ok` transfers the stage/transport resources and guarantees one terminal callback. `Err` is
/// allowed only before launching an agent and before resource ownership transfers.
pub trait BackupRestoreAgentRuntime: Send + Sync + 'static {
    /// Reports whether agent binding, operation tracking, and cleanup are ready for this user.
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    /// Starts one key/value agent restore and transfers `stage` to the asynchronous operation.
    fn start_key_value_restore(
        &self,
        request: BackupAgentRestoreRequest,
        stage: KeyValueRestoreStage,
        terminal: BackupAgentRestoreCallback,
    ) -> Result<(), String>;

    /// Mirrors user-service/AMS teardown: release agents, pipes, operation timeouts and staged
    /// app data without attempting to replay a Package install token.
    fn stop_user(&self, user_id: i32) -> Result<(), String>;
}

/// Backup-owned full-stream feeder/tar engine. Only the app-agent calls behind this engine are an
/// external AMS dependency.
pub trait BackupFullStreamRestoreRuntime: Send + Sync + 'static {
    /// Reports whether the user's feeder, archive parser, and agent path can accept work.
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    /// Starts one full-stream restore using the already-started transport session.
    fn start_full_stream_restore(
        &self,
        request: BackupAgentRestoreRequest,
        transport: Arc<dyn IBackupTransportNativeClient>,
        terminal: BackupAgentRestoreCallback,
    ) -> Result<(), String>;

    /// Aborts feeders and agents and releases all full-stream resources for a stopping user.
    fn stop_user(&self, user_id: i32) -> Result<(), String>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum UnifiedRestoreState {
    Initial,
    Connecting,
    StartingTransport,
    RunningQueue,
    WaitingForAgent,
    Final,
}

fn state_after_connection_callback(
    current: UnifiedRestoreState,
    connected: bool,
) -> Option<UnifiedRestoreState> {
    (current == UnifiedRestoreState::Connecting).then_some(if connected {
        UnifiedRestoreState::StartingTransport
    } else {
        UnifiedRestoreState::Final
    })
}

struct PerformUnifiedRestoreTask {
    work: RestoreAtInstallWork,
    connection: Arc<NativeTransportConnection>,
    transport: Option<Arc<dyn IBackupTransportNativeClient>>,
    start_packages: Option<Vec<BackupTransportPackage>>,
    metadata: Option<PackageManagerRestoreMetadata>,
    state: UnifiedRestoreState,
    status: RestoreTerminalStatus,
    did_launch: bool,
    failure_cleanup_complete: bool,
    terminal: Option<RestoreAtInstallTerminalCallback>,
    wake_lock: Option<Box<dyn BackupRestoreWakeLockLease>>,
    widget_data: Option<Vec<u8>>,
}

#[derive(Default)]
struct UserRestoreQueue {
    active: Option<u64>,
    pending: VecDeque<u64>,
}

#[derive(Default)]
struct UnifiedRestoreRuntimeState {
    transport_managers: BTreeMap<i32, Arc<NativeTransportManager>>,
    acquired: BTreeMap<(i32, u64), Arc<NativeTransportConnection>>,
    tasks: BTreeMap<(i32, u64), Arc<Mutex<PerformUnifiedRestoreTask>>>,
    queues: BTreeMap<i32, UserRestoreQueue>,
}

/// Required owner authorities for one Native unified-restore runtime.
///
/// Every dependency is mandatory: construction must not substitute a noop for an unavailable
/// Handler, transport metadata, app-data engine, widget owner, or wakelock owner.
pub struct NativeUnifiedRestoreDependencies {
    /// Existing per-user Backup Handler scheduler.
    pub scheduler: Arc<dyn BackupHandlerScheduler>,
    /// Decoder for the transport's PackageManager metadata stream.
    pub metadata_decoder: PackageManagerBackupMetadataDecoder,
    /// Installed-package, signature, version, and destination policy authority.
    pub eligibility: Arc<BackupEligibilityRules>,
    /// Backup-owned metadata and key/value staging authority.
    pub stager: Arc<dyn BackupRestoreDataStager>,
    /// AMS/agent-backed key/value app-data restore runtime.
    pub agents: Arc<dyn BackupRestoreAgentRuntime>,
    /// Full-stream feeder, archive, and app-data restore runtime.
    pub full_restore: Arc<dyn BackupFullStreamRestoreRuntime>,
    /// Package widget-state restore effects invoked after successful agent data restore.
    pub widgets: Arc<dyn BackupRestoreWidgetEffects>,
    /// Per-user partial-wakelock authority covering each queued restore operation.
    pub wake_locks: Arc<dyn BackupRestoreWakeLock>,
}

/// Backup-owned API-34 `PerformUnifiedRestoreTask` queue and restore-at-install runtime.
pub struct NativeUnifiedRestoreRuntime {
    self_weak: Weak<NativeUnifiedRestoreRuntime>,
    scheduler: Arc<dyn BackupHandlerScheduler>,
    metadata_decoder: PackageManagerBackupMetadataDecoder,
    eligibility: Arc<BackupEligibilityRules>,
    stager: Arc<dyn BackupRestoreDataStager>,
    agents: Arc<dyn BackupRestoreAgentRuntime>,
    full_restore: Arc<dyn BackupFullStreamRestoreRuntime>,
    widgets: Arc<dyn BackupRestoreWidgetEffects>,
    wake_locks: Arc<dyn BackupRestoreWakeLock>,
    state: Mutex<UnifiedRestoreRuntimeState>,
}

impl NativeUnifiedRestoreRuntime {
    /// Creates an unpublished runtime without starting a restore or creating a thread.
    pub fn new(dependencies: NativeUnifiedRestoreDependencies) -> Arc<Self> {
        let NativeUnifiedRestoreDependencies {
            scheduler,
            metadata_decoder,
            eligibility,
            stager,
            agents,
            full_restore,
            widgets,
            wake_locks,
        } = dependencies;
        Arc::new_cyclic(|self_weak| Self {
            self_weak: self_weak.clone(),
            scheduler,
            metadata_decoder,
            eligibility,
            stager,
            agents,
            full_restore,
            widgets,
            wake_locks,
            state: Mutex::new(UnifiedRestoreRuntimeState::default()),
        })
    }

    /// Attaches the one live TransportManager for a started user exactly once.
    pub fn attach_user_transport_manager(
        &self,
        user_id: i32,
        manager: Arc<NativeTransportManager>,
    ) -> Result<(), String> {
        let mut state = lock(&self.state, "state")?;
        if state.transport_managers.contains_key(&user_id) {
            return Err(format!(
                "Backup user {user_id} transport manager was attached twice"
            ));
        }
        state.transport_managers.insert(user_id, manager);
        Ok(())
    }

    fn post_drive(&self, user_id: i32, operation_id: u64) -> Result<(), String> {
        let weak = self.self_weak.clone();
        self.scheduler.post(
            user_id,
            Box::new(move || {
                let Some(runtime) = weak.upgrade() else { return };
                runtime.drive(user_id, operation_id);
            }),
        )
    }

    fn drive(self: &Arc<Self>, user_id: i32, operation_id: u64) {
        loop {
            let task = match lock(&self.state, "state").and_then(|state| {
                state
                    .tasks
                    .get(&(user_id, operation_id))
                    .cloned()
                    .ok_or_else(|| format!("unknown unified restore task {operation_id}"))
            }) {
                Ok(task) => task,
                Err(_) => return,
            };
            let state = match lock(&task, "task").map(|task| task.state) {
                Ok(state) => state,
                Err(_) => return,
            };
            let result = match state {
                UnifiedRestoreState::Initial => {
                    self.begin_transport_connection(user_id, operation_id, &task)
                }
                UnifiedRestoreState::Connecting => return,
                UnifiedRestoreState::StartingTransport => self.start_transport_and_metadata(&task),
                UnifiedRestoreState::RunningQueue => self.dispatch_next(&task),
                UnifiedRestoreState::WaitingForAgent => return,
                UnifiedRestoreState::Final => {
                    self.finalize(user_id, operation_id, &task);
                    return;
                }
            };
            if let Err(error) = result {
                if let Ok(mut task) = task.lock() {
                    task.status = RestoreTerminalStatus::TransportFailure;
                    task.state = UnifiedRestoreState::Final;
                }
                let _ = error;
            }
        }
    }

    fn begin_transport_connection(
        self: &Arc<Self>,
        user_id: i32,
        operation_id: u64,
        task: &Arc<Mutex<PerformUnifiedRestoreTask>>,
    ) -> Result<(), String> {
        let (work, connection) = {
            let task = lock(task, "task")?;
            (task.work.clone(), Arc::clone(&task.connection))
        };
        let package = self
            .eligibility
            .installed_package(work.user_id, &work.package_name)?;
        let mut packages = vec![BackupTransportPackage::package_manager_sentinel()];
        if let Some(package) = package.filter(|package| {
            self.eligibility.app_is_eligible_for_restore(
                work.backup_destination,
                work.skip_user_facing_data,
                package,
            )
        }) {
            packages.push(BackupTransportPackage {
                package_name: package.package_name.clone(),
                version_code: package.version_code,
                uid: package.uid,
                signer_certificates: package.current_signer_certificates,
            });
        }
        {
            let mut task = lock(task, "task")?;
            if task.state != UnifiedRestoreState::Initial {
                return Err("Backup transport connection was started twice".to_owned());
            }
            task.start_packages = Some(packages);
            task.state = UnifiedRestoreState::Connecting;
        }
        let weak = self.self_weak.clone();
        let callback = Box::new(move |result| {
            let Some(runtime) = weak.upgrade() else { return };
            let posted = Arc::clone(&runtime);
            let _ = runtime.scheduler.post(
                user_id,
                Box::new(move || posted.accept_transport_connection(user_id, operation_id, result)),
            );
        });
        if let Err(error) = connection.connect_async(callback) {
            let mut task = lock(task, "task")?;
            if task.state == UnifiedRestoreState::Connecting {
                task.start_packages.take();
                task.state = UnifiedRestoreState::Final;
                task.status = RestoreTerminalStatus::TransportFailure;
            }
            return Err(error);
        }
        Ok(())
    }

    fn accept_transport_connection(
        self: Arc<Self>,
        user_id: i32,
        operation_id: u64,
        result: Result<Arc<dyn IBackupTransportNativeClient>, String>,
    ) {
        let task = lock(&self.state, "state")
            .ok()
            .and_then(|state| state.tasks.get(&(user_id, operation_id)).cloned());
        let Some(task) = task else { return };
        if let Ok(mut task) = task.lock() {
            let Some(next_state) =
                state_after_connection_callback(task.state, result.is_ok())
            else {
                // A late or duplicate callback cannot revive a finalized generation.
                return;
            };
            match result {
                Ok(transport) => {
                    task.transport = Some(transport);
                }
                Err(_) => {
                    task.start_packages.take();
                    task.status = RestoreTerminalStatus::TransportFailure;
                }
            }
            task.state = next_state;
        } else {
            return;
        }
        self.drive(user_id, operation_id);
    }

    fn start_transport_and_metadata(
        self: &Arc<Self>,
        task: &Arc<Mutex<PerformUnifiedRestoreTask>>,
    ) -> Result<(), String> {
        let (work, transport, packages) = {
            let mut task = lock(task, "task")?;
            if task.state != UnifiedRestoreState::StartingTransport {
                return Err("Backup transport start ran in the wrong state".to_owned());
            }
            (
                task.work.clone(),
                task.transport
                    .as_ref()
                    .cloned()
                    .ok_or_else(|| "connected Backup task lost transport".to_owned())?,
                task.start_packages
                    .take()
                    .ok_or_else(|| "connected Backup task lost package snapshot".to_owned())?,
            )
        };
        if transport.start_restore(work.restore_set_token, &packages)? != TRANSPORT_OK {
            return Err("Backup transport rejected startRestore".to_owned());
        }
        match transport.next_restore_package()? {
            Some(BackupRestoreDescription::Package { package_name, .. })
                if package_name == "@pm@" => {}
            _ => {
                return Err(
                    "Backup transport did not return PackageManager metadata first".to_owned(),
                )
            }
        }
        let stage = self
            .stager
            .package_manager_metadata_stage(work.user_id, work.operation_id)?;
        if transport.get_restore_data(&stage.transport_output)? != TRANSPORT_OK {
            return Err("Backup transport failed PackageManager metadata restore".to_owned());
        }
        let metadata = self.metadata_decoder.decode(stage.entities.as_ref())?;
        let mut task = lock(task, "task")?;
        if task.state != UnifiedRestoreState::StartingTransport {
            return Err("Backup unified restore initial state executed twice".to_owned());
        }
        task.metadata = Some(metadata);
        task.state = UnifiedRestoreState::RunningQueue;
        Ok(())
    }

    fn dispatch_next(
        self: &Arc<Self>,
        task: &Arc<Mutex<PerformUnifiedRestoreTask>>,
    ) -> Result<(), String> {
        let (work, transport, metadata) = {
            let task = lock(task, "task")?;
            (
                task.work.clone(),
                task.transport
                    .as_ref()
                    .cloned()
                    .ok_or_else(|| "unified restore lost transport".to_owned())?,
                task.metadata
                    .clone()
                    .ok_or_else(|| "unified restore lost Package metadata".to_owned())?,
            )
        };
        let description = transport.next_restore_package()?;
        let Some(description) = description else {
            return Err("Backup transport returned null restore description".to_owned());
        };
        let (package_name, data_type) = match description {
            BackupRestoreDescription::NoMorePackages => {
                let mut task = lock(task, "task")?;
                task.state = UnifiedRestoreState::Final;
                return Ok(());
            }
            BackupRestoreDescription::Package {
                package_name,
                data_type,
            } => (package_name, data_type),
        };
        if package_name != work.package_name {
            return Err(format!(
                "single-package restore returned unexpected package {package_name}"
            ));
        }
        let Some(source) = metadata.package(&package_name).cloned() else {
            return Ok(());
        };
        if data_type != RESTORE_DATA_KEY_VALUE && data_type != RESTORE_DATA_FULL_STREAM {
            return Ok(());
        }
        let eligibility = if data_type == RESTORE_DATA_KEY_VALUE {
            self.eligibility.evaluate(
                work.backup_destination,
                work.skip_user_facing_data,
                work.user_id,
                &package_name,
                &source,
            )?
        } else {
            self.eligibility.evaluate_app_and_version(
                work.backup_destination,
                work.skip_user_facing_data,
                work.user_id,
                &package_name,
                &source,
            )?
        };
        if eligibility != RestoreEligibility::Eligible {
            // AOSP skips this description and asks the transport for the next one.
            return Ok(());
        }
        let package = self
            .eligibility
            .installed_package(work.user_id, &package_name)?
            .ok_or_else(|| format!("restore target {package_name} disappeared"))?;
        if data_type == RESTORE_DATA_KEY_VALUE && package.backup_agent_name.is_none() {
            return Ok(());
        }
        let request = BackupAgentRestoreRequest {
            operation_id: work.operation_id,
            user_id: work.user_id,
            backup_destination: work.backup_destination,
            package,
            source,
        };
        {
            let mut task = lock(task, "task")?;
            task.state = UnifiedRestoreState::WaitingForAgent;
        }
        let callback_user_id = work.user_id;
        let callback_operation_id = work.operation_id;
        let weak = self.self_weak.clone();
        let completion: BackupAgentRestoreCallback = Box::new(move |terminal| {
            let Some(runtime) = weak.upgrade() else { return };
            let posted = Arc::clone(&runtime);
            let _ = runtime.scheduler.post(
                callback_user_id,
                Box::new(move || {
                    posted.accept_agent_terminal(callback_user_id, callback_operation_id, terminal)
                }),
            );
        });
        let start_result = match data_type {
            RESTORE_DATA_KEY_VALUE => {
                let mut stage =
                    self.stager
                        .key_value_stage(work.user_id, work.operation_id, &package_name)?;
                if transport.get_restore_data(&stage.transport_output)? != TRANSPORT_OK {
                    return self.agent_start_failed(task);
                }
                stage.widget_data = stage.filter.finish_transport_write()?;
                {
                    let mut task = lock(task, "task")?;
                    task.widget_data = stage.widget_data.take();
                }
                self.agents
                    .start_key_value_restore(request, stage, completion)
            }
            RESTORE_DATA_FULL_STREAM => self.full_restore.start_full_stream_restore(
                request,
                Arc::clone(&transport),
                completion,
            ),
            _ => {
                let mut task = lock(task, "task")?;
                task.state = UnifiedRestoreState::RunningQueue;
                return Ok(());
            }
        };
        match start_result {
            Ok(()) => {}
            Err(error) => {
                self.agent_start_failed(task)?;
                let mut task = lock(task, "task")?;
                task.status = RestoreTerminalStatus::AgentFailure;
                let _ = error;
            }
        }
        Ok(())
    }

    fn agent_start_failed(
        &self,
        task: &Arc<Mutex<PerformUnifiedRestoreTask>>,
    ) -> Result<(), String> {
        let mut task = lock(task, "task")?;
        task.state = UnifiedRestoreState::RunningQueue;
        task.failure_cleanup_complete = true;
        Ok(())
    }

    fn accept_agent_terminal(
        self: Arc<Self>,
        user_id: i32,
        operation_id: u64,
        terminal: BackupAgentRestoreTerminal,
    ) {
        let task = match lock(&self.state, "state")
            .ok()
            .and_then(|state| state.tasks.get(&(user_id, operation_id)).cloned())
        {
            Some(task) => task,
            None => return,
        };
        let widget = if terminal.success {
            lock(&task, "task").ok().and_then(|mut task| {
                task.widget_data
                    .take()
                    .map(|data| (task.work.clone(), data))
            })
        } else {
            None
        };
        let widget_ok = match widget {
            Some((work, data)) => self
                .widgets
                .restore_widget_data(work.user_id, &work.package_name, &data)
                .is_ok(),
            None => true,
        };
        if let Ok(mut task) = task.lock() {
            if task.state != UnifiedRestoreState::WaitingForAgent {
                return;
            }
            task.did_launch |= terminal.did_launch;
            task.failure_cleanup_complete =
                (terminal.success && widget_ok) || terminal.failure_cleanup_complete;
            if terminal.timed_out {
                task.status = RestoreTerminalStatus::TimedOut;
            } else if terminal.transport_failed {
                task.status = RestoreTerminalStatus::TransportFailure;
            } else if !terminal.success || !widget_ok {
                task.status = RestoreTerminalStatus::AgentFailure;
            }
            task.state = if terminal.transport_failed {
                UnifiedRestoreState::Final
            } else {
                UnifiedRestoreState::RunningQueue
            };
        }
        let _ = self.post_drive(user_id, operation_id);
    }

    fn finalize(
        self: &Arc<Self>,
        user_id: i32,
        operation_id: u64,
        task: &Arc<Mutex<PerformUnifiedRestoreTask>>,
    ) {
        let (connection, transport, terminal, mut wake_lock) = {
            let mut task = match lock(task, "task") {
                Ok(task) => task,
                Err(_) => return,
            };
            let terminal = task.terminal.take();
            (
                Arc::clone(&task.connection),
                task.transport.take(),
                terminal.map(|terminal| {
                    (
                        terminal,
                        RestoreAtInstallTerminal {
                            operation_id: task.work.operation_id,
                            transport: task.work.transport.clone(),
                            did_launch: task.did_launch,
                            status: task.status,
                            failure_cleanup_complete: task.failure_cleanup_complete,
                        },
                    )
                }),
                task.wake_lock.take(),
            )
        };
        if let Some(transport) = transport {
            let _ = transport.finish_restore();
        }
        // API 34 performs the Package handshake synchronously in `finalizeRestore()` before
        // promoting another pending restore and before the task-finished listener disposes the
        // transport client and releases the partial wakelock.
        if let Some((terminal, report)) = terminal {
            terminal(report);
        }
        let next = if let Ok(mut state) = self.state.lock() {
            state.tasks.remove(&(user_id, operation_id));
            let queue = state.queues.entry(user_id).or_default();
            if queue.active == Some(operation_id) {
                queue.active = queue.pending.pop_front();
            }
            queue.active
        } else {
            None
        };
        if let Some(next) = next {
            let _ = self.post_drive(user_id, next);
        }
        let manager = lock(&self.state, "state")
            .ok()
            .and_then(|state| state.transport_managers.get(&user_id).cloned());
        if let Some(manager) = manager {
            let _ = manager.dispose_of_transport_client(&connection);
        }
        if let Some(wake_lock) = wake_lock.as_mut() {
            let _ = wake_lock.release();
        }
    }
}

impl BackupRestoreAtInstallRuntime for NativeUnifiedRestoreRuntime {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
        let has_transport_manager = lock(&self.state, "state")?
            .transport_managers
            .contains_key(&user_id);
        Ok(has_transport_manager
            && self.eligibility.is_user_ready(user_id)?
            && self.stager.is_user_ready(user_id)?
            && self.agents.is_user_ready(user_id)?
            && self.full_restore.is_user_ready(user_id)?
            && self.widgets.is_user_ready(user_id)?
            && self.wake_locks.is_user_ready(user_id)?)
    }

    fn acquire_current_transport(
        &self,
        user_id: i32,
    ) -> Result<Option<RestoreTransportIdentity>, String> {
        let manager = lock(&self.state, "state")?
            .transport_managers
            .get(&user_id)
            .cloned()
            .ok_or_else(|| format!("Backup user {user_id} has no TransportManager"))?;
        let Some(connection) = manager.get_current_transport_client()? else {
            return Ok(None);
        };
        let identity = connection.identity().clone();
        let mut state = lock(&self.state, "state")?;
        let key = (user_id, identity.connection_generation);
        if state.acquired.contains_key(&key) {
            drop(state);
            let _ = manager.dispose_of_transport_client(&connection);
            return Err("Backup transport connection generation collided".to_owned());
        }
        state.acquired.insert(key, connection);
        Ok(Some(identity))
    }

    fn release_unstarted_transport(
        &self,
        user_id: i32,
        transport: &RestoreTransportIdentity,
    ) -> Result<(), String> {
        let (manager, connection) = {
            let mut state = lock(&self.state, "state")?;
            let manager = state
                .transport_managers
                .get(&user_id)
                .cloned()
                .ok_or_else(|| format!("Backup user {user_id} has no TransportManager"))?;
            let connection = state
                .acquired
                .remove(&(user_id, transport.connection_generation))
                .ok_or_else(|| "Backup unstarted transport lease is unknown".to_owned())?;
            (manager, connection)
        };
        if connection.identity() != transport {
            let _ = manager.dispose_of_transport_client(&connection);
            return Err("Backup unstarted transport identity changed".to_owned());
        }
        manager.dispose_of_transport_client(&connection)
    }

    fn start_restore(
        &self,
        work: RestoreAtInstallWork,
        terminal: RestoreAtInstallTerminalCallback,
    ) -> Result<(), String> {
        // Validate the process-local transport lease before acquiring Backup's partial wakelock.
        // AOSP acquires it only after deciding that this install will actually enqueue a restore.
        {
            let state = lock(&self.state, "state")?;
            let key = (work.user_id, work.operation_id);
            if state.tasks.contains_key(&key) {
                return Err(format!(
                    "Backup restore operation {} was submitted twice",
                    work.operation_id
                ));
            }
            let connection = state
                .acquired
                .get(&(work.user_id, work.transport.connection_generation))
                .ok_or_else(|| "Backup restore transport lease is unknown".to_owned())?;
            if connection.identity() != &work.transport {
                return Err("Backup restore transport identity changed".to_owned());
            }
        }

        let mut wake_lock = Some(self.wake_locks.acquire(work.user_id, work.operation_id)?);
        let should_post_result = (|| {
            let mut state = lock(&self.state, "state")?;
            let key = (work.user_id, work.operation_id);
            if state.tasks.contains_key(&key) {
                return Err(format!(
                    "Backup restore operation {} was submitted twice",
                    work.operation_id
                ));
            }
            let connection = state
                .acquired
                .get(&(work.user_id, work.transport.connection_generation))
                .cloned()
                .ok_or_else(|| "Backup restore transport lease is unknown".to_owned())?;
            if connection.identity() != &work.transport {
                return Err("Backup restore transport identity changed".to_owned());
            }
            state
                .acquired
                .remove(&(work.user_id, work.transport.connection_generation));
            state.tasks.insert(
                key,
                Arc::new(Mutex::new(PerformUnifiedRestoreTask {
                    work: work.clone(),
                    connection,
                    transport: None,
                    start_packages: None,
                    metadata: None,
                    state: UnifiedRestoreState::Initial,
                    status: RestoreTerminalStatus::Complete,
                    did_launch: false,
                    failure_cleanup_complete: true,
                    terminal: Some(terminal),
                    wake_lock: wake_lock.take(),
                    widget_data: None,
                })),
            );
            let queue = state.queues.entry(work.user_id).or_default();
            if queue.active.is_none() {
                queue.active = Some(work.operation_id);
                Ok(true)
            } else {
                queue.pending.push_back(work.operation_id);
                Ok(false)
            }
        })();
        let should_post = match should_post_result {
            Ok(should_post) => should_post,
            Err(error) => {
                if let Some(wake_lock) = wake_lock.as_mut() {
                    let _ = wake_lock.release();
                }
                return Err(error);
            }
        };
        if should_post {
            if let Err(error) = self.post_drive(work.user_id, work.operation_id) {
                let mut failed_wake_lock = None;
                {
                    let mut state = lock(&self.state, "state")?;
                    let task = state.tasks.remove(&(work.user_id, work.operation_id));
                    let queue = state.queues.entry(work.user_id).or_default();
                    if queue.active == Some(work.operation_id) {
                        queue.active = None;
                    }
                    if let Some(task) = task {
                        let mut task = lock(&task, "task")?;
                        state.acquired.insert(
                            (work.user_id, work.transport.connection_generation),
                            Arc::clone(&task.connection),
                        );
                        failed_wake_lock = task.wake_lock.take();
                    }
                }
                if let Some(wake_lock) = failed_wake_lock.as_mut() {
                    let _ = wake_lock.release();
                }
                return Err(error);
            }
        }
        Ok(())
    }

    fn stop_user(&self, user_id: i32) -> Result<(), String> {
        let agent_error = self.agents.stop_user(user_id).err();
        let full_restore_error = self.full_restore.stop_user(user_id).err();
        let staging_error = self.stager.stop_user(user_id).err();
        let (manager, connections, mut wake_locks) = {
            let mut state = lock(&self.state, "state")?;
            let manager = state.transport_managers.remove(&user_id);
            let acquired_keys = state
                .acquired
                .keys()
                .filter(|(owner_user, _)| *owner_user == user_id)
                .copied()
                .collect::<Vec<_>>();
            let mut connections = Vec::new();
            let mut wake_locks = Vec::new();
            for key in acquired_keys {
                if let Some(connection) = state.acquired.remove(&key) {
                    connections.push(connection);
                }
            }
            let task_keys = state
                .tasks
                .keys()
                .filter(|(owner_user, _)| *owner_user == user_id)
                .copied()
                .collect::<Vec<_>>();
            for key in task_keys {
                if let Some(task) = state.tasks.remove(&key) {
                    if let Ok(mut task) = task.lock() {
                        connections.push(Arc::clone(&task.connection));
                        if let Some(wake_lock) = task.wake_lock.take() {
                            wake_locks.push(wake_lock);
                        }
                    }
                }
            }
            state.queues.remove(&user_id);
            (manager, connections, wake_locks)
        };
        if let Some(manager) = manager {
            for connection in connections {
                let _ = manager.dispose_of_transport_client(&connection);
            }
        }
        for wake_lock in &mut wake_locks {
            let _ = wake_lock.release();
        }
        if let Some(error) = agent_error {
            return Err(error);
        }
        if let Some(error) = full_restore_error {
            return Err(error);
        }
        if let Some(error) = staging_error {
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn async_connection_callback_advances_only_connecting_generation() {
        assert_eq!(
            state_after_connection_callback(UnifiedRestoreState::Connecting, true),
            Some(UnifiedRestoreState::StartingTransport)
        );
        assert_eq!(
            state_after_connection_callback(UnifiedRestoreState::Connecting, false),
            Some(UnifiedRestoreState::Final)
        );
        assert_eq!(
            state_after_connection_callback(UnifiedRestoreState::Final, true),
            None
        );
        assert_eq!(
            state_after_connection_callback(UnifiedRestoreState::WaitingForAgent, false),
            None
        );
    }
}
