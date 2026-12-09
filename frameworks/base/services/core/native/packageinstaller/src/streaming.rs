// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 PackageInstaller orchestration for regular DataLoader and Incremental sessions.

use super::{
    DataLoaderPreparationResult, DataLoaderReleaseReason, SessionInstallWork, SessionSetWork,
};
use binder::{
    BinderFeatures, ExceptionCode, Interface, ParcelFileDescriptor, Status, Strong,
};
use native_data_loader_aidl::aidl::android::content::pm::DataLoaderParamsParcel::DataLoaderParamsParcel;
use native_data_loader_aidl::aidl::android::content::pm::DataLoaderType::DataLoaderType;
use native_data_loader_aidl::aidl::android::content::pm::FileSystemControlParcel::FileSystemControlParcel;
use native_data_loader_aidl::aidl::android::content::pm::IDataLoaderStatusListener::{
    BnDataLoaderStatusListener, IDataLoaderStatusListener,
};
use native_data_loader_aidl::aidl::android::content::pm::IPackageInstallerSessionFileSystemConnector::{
    BnPackageInstallerSessionFileSystemConnector, IPackageInstallerSessionFileSystemConnector,
};
use native_data_loader_aidl::aidl::android::content::pm::InstallationFileLocation::InstallationFileLocation;
use native_data_loader_aidl::aidl::android::content::pm::InstallationFileParcel::InstallationFileParcel;
use crate::native_data_loader_client::NativeDataLoaderManagerClient;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, c_void, CString};
use std::fmt;
use std::ptr;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const DATA_LOADER_STREAMING: i32 = 1;
const DATA_LOADER_INCREMENTAL: i32 = 2;
const LOCATION_DATA_APP: i32 = 0;

const DATA_LOADER_DESTROYED: i32 = 0;
const DATA_LOADER_BINDING: i32 = 1;
const DATA_LOADER_BOUND: i32 = 2;
const DATA_LOADER_CREATED: i32 = 3;
const DATA_LOADER_STARTED: i32 = 4;
const DATA_LOADER_STOPPED: i32 = 5;
const DATA_LOADER_IMAGE_READY: i32 = 6;
const DATA_LOADER_IMAGE_NOT_READY: i32 = 7;
const DATA_LOADER_UNAVAILABLE: i32 = 8;
const DATA_LOADER_UNRECOVERABLE: i32 = 9;

const STORAGE_HEALTH_OK: i32 = 0;
const STORAGE_HEALTH_READS_PENDING: i32 = 1;
const STORAGE_HEALTH_BLOCKED: i32 = 2;
const STORAGE_HEALTH_UNHEALTHY: i32 = 3;

const INCREMENTAL_OK: i32 = 0;
const INCREMENTAL_DEPENDENCY_UNAVAILABLE: i32 = -19;
const INCREMENTAL_INSTALL_HANDOFF: i32 = 1;
const INCREMENTAL_INSTALL_COMPLETE: i32 = 2;
const INCREMENTAL_INSTALL_CANCEL: i32 = 3;

const BLOCKED_TIMEOUT_MS: i32 = 2_000;
const UNHEALTHY_TIMEOUT_MS: i32 = 7_000;
const UNHEALTHY_MONITORING_MS: i32 = 60_000;

pub type PackageInstallerStreamingCompletion = Box<dyn FnOnce(DataLoaderPreparationResult) + Send>;
pub type PackageInstallerStreamingProgress = Arc<dyn Fn(i32, f32) + Send + Sync>;
pub type PackageInstallerStreamingFatal = Arc<dyn Fn(i32, String) + Send + Sync>;
pub type PackageInstallerSystemDataLoaderUnrecoverable = Arc<dyn Fn(i32) + Send + Sync>;

type Completion = PackageInstallerStreamingCompletion;
type Progress = PackageInstallerStreamingProgress;
type Fatal = PackageInstallerStreamingFatal;
type SystemUnrecoverable = PackageInstallerSystemDataLoaderUnrecoverable;

/// Existing PackageInstaller Handler edge. `post` must enqueue and may never invoke the task
/// inline from a Binder, Incremental command-looper, or health-monitor callback thread.
pub trait PackageInstallerStreamingExecutor: Send + Sync {
    fn post(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), String>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IncrementalPerUidReadTimeout {
    pub uid: i32,
    pub min_time_us: i64,
    pub min_pending_time_us: i64,
    pub max_pending_time_us: i64,
}

/// One Storage-validated `/data/app` input, in PackageInstaller session order. The byte vectors
/// are moved into the canonical DataLoader parcel or Incremental C ABI call; neither owner keeps a
/// second parcel representation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallerStreamingStorageFile {
    pub name: String,
    pub length_bytes: i64,
    pub metadata: Vec<u8>,
    pub signature: Vec<u8>,
}

/// Mode-specific facts from the same immutable Storage/Package snapshot generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageInstallerStreamingStorageModeInputs {
    /// Storage has bound and validated the regular DataLoader stage. The stage path intentionally
    /// stays inside Storage; subsequent connector writes use only session ID and file name.
    Regular,
    /// Incremental initialization consumes the validated stage/inheritance paths exactly once;
    /// every retry consumes a fresh timeout projection from the same Package snapshot.
    Incremental {
        package_generation: u64,
        stage_directory: String,
        inherited_code_parent: Option<String>,
        per_uid_read_timeouts: Vec<IncrementalPerUidReadTimeout>,
    },
}

/// Owned, generation-coherent result of one Storage preparation call. Storage validates the
/// PackageInstaller stage registration (including its device/inode binding), takes one immutable
/// Package snapshot when Incremental facts are needed, and preserves file/removal order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallerStreamingStorageInputs {
    pub storage_generation: u64,
    pub session_id: i32,
    pub user_id: i32,
    pub added_files: Vec<PackageInstallerStreamingStorageFile>,
    pub removed_files: Vec<String>,
    pub mode: PackageInstallerStreamingStorageModeInputs,
}

/// Storage-validated arguments for one inherited Incremental link. `None` from the resolver means
/// that no inherited Incremental storage exists and preserves PackageInstaller's Installer
/// fallback. Callers never provide either base path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallerResolvedInheritedLink {
    pub relative_path: String,
    pub from_base: String,
    pub to_base: String,
}

/// D05/Package inputs which are not owned by either PackageInstaller or IncrementalService.
pub trait PackageInstallerStreamingStorage: Send + Sync {
    /// Takes exactly one generation-coherent Storage/Package projection for this immutable sealed
    /// session. Implementations must not retain the `SessionInstallWork` reference.
    fn prepare_inputs(
        &self,
        session: &SessionInstallWork,
    ) -> Result<PackageInstallerStreamingStorageInputs, String>;

    /// Synchronous API-34 FileSystemConnector write. Storage resolves and revalidates the bound
    /// stage by session ID; PackageInstaller never supplies a path or cached stage identity.
    fn write_data(
        &self,
        session_id: i32,
        name: &str,
        offset_bytes: i64,
        length_bytes: i64,
        fd: &ParcelFileDescriptor,
    ) -> Result<(), String>;

    /// Resolves and validates the inherited source and current destination bases from Storage's
    /// live session binding. The returned strings are owned for the synchronous C ABI call.
    fn resolve_inherited_link(
        &self,
        session_id: i32,
        relative_path: &str,
    ) -> Result<Option<PackageInstallerResolvedInheritedLink>, String>;
}

/// One-way D05 attachment used by the streaming adapter created in PackageManager's constructor.
///
/// The cell retains only D05's live endpoint. It never derives a stage path or caches a prepared
/// input, and every operation fails closed until the same Storage lifecycle attachment used by
/// the rest of PackageInstaller has completed.
#[derive(Default)]
pub(crate) struct LatePackageInstallerStreamingStorage {
    endpoint: Mutex<Option<Arc<dyn PackageInstallerStreamingStorage>>>,
}

impl LatePackageInstallerStreamingStorage {
    pub(crate) fn attach(
        &self,
        endpoint: Arc<dyn PackageInstallerStreamingStorage>,
    ) -> Result<(), String> {
        let mut slot = self.endpoint.lock().map_err(|_| {
            "PackageInstaller streaming Storage attachment lock is poisoned".to_owned()
        })?;
        if slot.is_some() {
            return Err("PackageInstaller streaming Storage was already attached".to_owned());
        }
        *slot = Some(endpoint);
        Ok(())
    }

    pub(crate) fn can_attach(&self) -> Result<(), String> {
        let slot = self.endpoint.lock().map_err(|_| {
            "PackageInstaller streaming Storage attachment lock is poisoned".to_owned()
        })?;
        if slot.is_some() {
            Err("PackageInstaller streaming Storage was already attached".to_owned())
        } else {
            Ok(())
        }
    }

    fn require(
        &self,
        operation: &str,
    ) -> Result<Arc<dyn PackageInstallerStreamingStorage>, String> {
        self.endpoint
            .lock()
            .map_err(|_| {
                "PackageInstaller streaming Storage attachment lock is poisoned".to_owned()
            })?
            .as_ref()
            .cloned()
            .ok_or_else(|| {
                format!("PackageInstaller streaming Storage is not attached for {operation}")
            })
    }
}

impl PackageInstallerStreamingStorage for LatePackageInstallerStreamingStorage {
    fn prepare_inputs(
        &self,
        session: &SessionInstallWork,
    ) -> Result<PackageInstallerStreamingStorageInputs, String> {
        self.require("DataLoader preparation")?
            .prepare_inputs(session)
    }

    fn write_data(
        &self,
        session_id: i32,
        name: &str,
        offset_bytes: i64,
        length_bytes: i64,
        fd: &ParcelFileDescriptor,
    ) -> Result<(), String> {
        self.require("DataLoader stage write")?.write_data(
            session_id,
            name,
            offset_bytes,
            length_bytes,
            fd,
        )
    }

    fn resolve_inherited_link(
        &self,
        session_id: i32,
        relative_path: &str,
    ) -> Result<Option<PackageInstallerResolvedInheritedLink>, String> {
        self.require("Incremental inherited-file link")?
            .resolve_inherited_link(session_id, relative_path)
    }
}

/// Process-local lifecycle token created by the one mature IncrementalService owner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IncrementalServiceHandle(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum IncrementalTerminalAction {
    Complete,
    Cancel,
}

fn terminal_replay(
    current: Option<(u64, IncrementalTerminalAction)>,
    generation: u64,
    action: IncrementalTerminalAction,
) -> Result<bool, String> {
    match current {
        None => Ok(false),
        Some((terminal_generation, terminal_action))
            if terminal_generation == generation && terminal_action == action =>
        {
            Ok(true)
        }
        Some(_) => Err("Incremental session terminal capability was already consumed".to_owned()),
    }
}

struct IncrementalSessionHandleOwner {
    raw: u64,
    terminal: Mutex<Option<(u64, IncrementalTerminalAction)>>,
}

impl IncrementalSessionHandleOwner {
    fn new(raw: u64) -> Result<Self, String> {
        if raw == 0 {
            return Err("Incremental owner returned an invalid session handle".to_owned());
        }
        Ok(Self {
            raw,
            terminal: Mutex::new(None),
        })
    }

    fn raw(&self) -> u64 {
        self.raw
    }

    fn handoff(&self, generation: u64, final_code_path: &str) -> Result<(), String> {
        if generation == 0 {
            return Err("Incremental finalization generation is invalid".to_owned());
        }
        let terminal = self
            .terminal
            .lock()
            .map_err(|_| "Incremental finalization lock is poisoned".to_owned())?;
        if terminal.is_some() {
            return Err("Incremental session is already terminal".to_owned());
        }
        let final_code_path = CString::new(final_code_path)
            .map_err(|_| "Incremental final code path contains NUL".to_owned())?;
        let result = check_terminal_status(
            unsafe {
                Incremental_IncrementalFileSession_Finalize(
                    self.raw,
                    generation,
                    INCREMENTAL_INSTALL_HANDOFF,
                    final_code_path.as_ptr(),
                )
            },
            "handoff Incremental final code path",
        );
        drop(terminal);
        result
    }

    fn terminal(&self, generation: u64, action: IncrementalTerminalAction) -> Result<(), String> {
        if generation == 0 {
            return Err("Incremental finalization generation is invalid".to_owned());
        }
        let mut terminal = self
            .terminal
            .lock()
            .map_err(|_| "Incremental finalization lock is poisoned".to_owned())?;
        if terminal_replay(*terminal, generation, action)? {
            return Ok(());
        }
        let native_action = match action {
            IncrementalTerminalAction::Complete => INCREMENTAL_INSTALL_COMPLETE,
            IncrementalTerminalAction::Cancel => INCREMENTAL_INSTALL_CANCEL,
        };
        check_terminal_status(
            unsafe {
                Incremental_IncrementalFileSession_Finalize(
                    self.raw,
                    generation,
                    native_action,
                    ptr::null(),
                )
            },
            match action {
                IncrementalTerminalAction::Complete => "complete Incremental install",
                IncrementalTerminalAction::Cancel => "cancel Incremental install",
            },
        )?;
        *terminal = Some((generation, action));
        Ok(())
    }
}

impl Drop for IncrementalSessionHandleOwner {
    fn drop(&mut self) {
        let status = unsafe { Incremental_IncrementalFileSession_Release(self.raw) };
        if status != INCREMENTAL_OK {
            log::error!(
                "PackageInstaller: Incremental session handle release failed with status {status}"
            );
        }
    }
}

/// Unforgeable retained authority for Package's API-34 Incremental install-finalization edges.
///
/// Clones retain the same handle owner and terminal state; no raw token crosses the Package
/// boundary. The native owner validates IMAGE_READY, generation, path identity, and transition
/// order. Dropping the final clone releases the handle and lets the frozen ABI cancel any
/// non-terminal storage.
#[derive(Clone)]
pub struct IncrementalInstallFinalizationCapability {
    session_id: i32,
    generation: u64,
    owner: Arc<IncrementalSessionHandleOwner>,
}

impl IncrementalInstallFinalizationCapability {
    pub fn session_id(&self) -> i32 {
        self.session_id
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn handoff(&self, final_code_path: &str) -> Result<(), String> {
        self.owner.handoff(self.generation, final_code_path)
    }

    pub fn complete(&self) -> Result<(), String> {
        self.owner
            .terminal(self.generation, IncrementalTerminalAction::Complete)
    }

    pub fn cancel(&self) -> Result<(), String> {
        self.owner
            .terminal(self.generation, IncrementalTerminalAction::Cancel)
    }
}

impl fmt::Debug for IncrementalInstallFinalizationCapability {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IncrementalInstallFinalizationCapability")
            .field("session_id", &self.session_id)
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub struct PackageInstallerStreamingAdapter {
    inner: Arc<StreamingInner>,
}

impl PackageInstallerStreamingAdapter {
    pub fn new(
        incremental_service: IncrementalServiceHandle,
        data_loader_manager: NativeDataLoaderManagerClient,
        storage: Arc<dyn PackageInstallerStreamingStorage>,
    ) -> Result<Self, String> {
        if incremental_service.0 == 0 {
            return Err("IncrementalService lifecycle token is unavailable".to_owned());
        }
        Ok(Self {
            inner: Arc::new(StreamingInner {
                incremental_service,
                data_loader_manager,
                executor: Mutex::new(None),
                storage,
                state: Mutex::new(StreamingState::default()),
            }),
        })
    }

    /// Attaches the actual PackageInstaller Handler after system_server composition creates it.
    /// The edge is mandatory and exact-once; no fallback executor is accepted.
    pub fn attach_executor(
        &self,
        executor: Arc<dyn PackageInstallerStreamingExecutor>,
    ) -> Result<(), String> {
        let mut slot = self
            .inner
            .executor
            .lock()
            .map_err(|_| "PackageInstaller streaming executor lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("PackageInstaller streaming executor was attached twice".to_owned());
        }
        *slot = Some(executor);
        Ok(())
    }

    /// Mandatory part of `PackageInstallerEffects::ensure_ready`.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.inner.executor()?;
        if self.inner.state()?.shutting_down {
            Err("PackageInstaller streaming adapter is shutting down".to_owned())
        } else {
            Ok(())
        }
    }

    /// Starts one root generation. A retry reuses an Incremental handle or an already-loading
    /// regular child; it never issues a second bind/create/start for the same generation.
    pub fn prepare(
        &self,
        sessions: SessionSetWork,
        generation: u64,
        progress: PackageInstallerStreamingProgress,
        fatal: PackageInstallerStreamingFatal,
        system_unrecoverable: PackageInstallerSystemDataLoaderUnrecoverable,
        completion: PackageInstallerStreamingCompletion,
    ) -> Result<(), String> {
        self.inner.prepare(
            sessions,
            generation,
            progress,
            fatal,
            system_unrecoverable,
            completion,
        )
    }

    pub fn release(
        &self,
        session: SessionInstallWork,
        reason: DataLoaderReleaseReason,
    ) -> Result<(), String> {
        self.inner.release(session.session_id, reason)
    }

    /// Retains the exact IMAGE_READY Incremental generation for Package's final-path transaction.
    /// A regular/non-streaming session returns `None`; a stale or not-yet-ready Incremental
    /// generation fails closed.
    pub fn finalization_capability(
        &self,
        session_id: i32,
        generation: u64,
    ) -> Result<Option<IncrementalInstallFinalizationCapability>, String> {
        self.inner.finalization_capability(session_id, generation)
    }

    /// IncrementalFileStorages.makeFile used by Package validation for generated metadata.
    pub fn make_incremental_file(
        &self,
        session_id: i32,
        name: &str,
        content: &[u8],
        mode: i32,
    ) -> Result<(), String> {
        let handle = self.inner.incremental_handle(session_id)?;
        make_incremental_content_file(handle.raw(), name, content, mode)
            .map_err(|error| error.into_result_message())
    }

    /// IncrementalFileStorages.makeLink for one Storage-resolved inherited file.
    pub fn make_incremental_link(
        &self,
        session_id: i32,
        relative_path: &str,
    ) -> Result<bool, String> {
        let handle = self.inner.incremental_handle(session_id)?;
        let Some(link) = self
            .inner
            .storage
            .resolve_inherited_link(session_id, relative_path)?
        else {
            return Ok(false);
        };
        make_incremental_link(
            handle.raw(),
            &link.relative_path,
            &link.from_base,
            &link.to_base,
        )
    }

    /// Called only after Package validation determines a shell install is neither debuggable nor
    /// profileable by shell.
    pub fn disallow_incremental_read_logs(&self, session_id: i32) -> Result<(), String> {
        let handle = self.inner.incremental_handle(session_id)?;
        check_terminal_status(
            unsafe { Incremental_IncrementalFileSession_DisallowReadLogs(handle.raw()) },
            "disallow Incremental read logs",
        )
    }

    pub fn is_incremental_fully_loaded(&self, session_id: i32) -> Result<bool, String> {
        let handle = self.inner.incremental_handle(session_id)?;
        let mut loaded = 0;
        check_terminal_status(
            unsafe { Incremental_IncrementalFileSession_IsFullyLoaded(handle.raw(), &mut loaded) },
            "query Incremental loaded state",
        )?;
        Ok(loaded != 0)
    }

    pub fn incremental_loading_progress(&self, session_id: i32) -> Result<f32, String> {
        let handle = self.inner.incremental_handle(session_id)?;
        let mut progress = 0.0;
        check_terminal_status(
            unsafe {
                Incremental_IncrementalFileSession_GetLoadingProgress(handle.raw(), &mut progress)
            },
            "query Incremental loading progress",
        )?;
        if !progress.is_finite() {
            return Err("Incremental owner returned non-finite progress".to_owned());
        }
        Ok(progress.clamp(0.0, 1.0))
    }

    /// Cancels every active generation before the PackageInstaller Handler is stopped.
    pub fn shutdown(&self) -> Result<(), String> {
        self.inner.shutdown()
    }
}

#[derive(Default)]
struct StreamingState {
    sessions: BTreeMap<i32, SessionRuntime>,
    attempts: BTreeMap<i32, RootAttempt>,
    shutting_down: bool,
}

struct RootAttempt {
    generation: u64,
    pending: BTreeSet<i32>,
    completion: Option<Completion>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SessionPhase {
    Binding,
    Creating,
    Starting,
    Loading,
    Preparing,
    Ready,
    Unavailable,
    Terminal,
}

struct CommonRuntime {
    root_session_id: i32,
    generation: u64,
    phase: SessionPhase,
    params: Arc<DataLoaderParamsParcel>,
    added: Arc<Vec<InstallationFileParcel>>,
    removed: Vec<String>,
    progress: Progress,
    fatal: Fatal,
    system_unrecoverable: SystemUnrecoverable,
}

enum SessionRuntime {
    Regular {
        common: CommonRuntime,
        listener: Strong<dyn IDataLoaderStatusListener>,
        connector: Strong<dyn IPackageInstallerSessionFileSystemConnector>,
        destroy_requested: bool,
    },
    Incremental {
        common: CommonRuntime,
        handle: Arc<IncrementalSessionHandleOwner>,
        data_loader_id: Option<i32>,
        storage_id: Option<i32>,
        system_data_loader: bool,
    },
}

impl SessionRuntime {
    fn common(&self) -> &CommonRuntime {
        match self {
            Self::Regular { common, .. } | Self::Incremental { common, .. } => common,
        }
    }

    fn common_mut(&mut self) -> &mut CommonRuntime {
        match self {
            Self::Regular { common, .. } | Self::Incremental { common, .. } => common,
        }
    }
}

struct StreamingInner {
    incremental_service: IncrementalServiceHandle,
    data_loader_manager: NativeDataLoaderManagerClient,
    executor: Mutex<Option<Arc<dyn PackageInstallerStreamingExecutor>>>,
    storage: Arc<dyn PackageInstallerStreamingStorage>,
    state: Mutex<StreamingState>,
}

impl StreamingInner {
    fn state(&self) -> Result<MutexGuard<'_, StreamingState>, String> {
        self.state
            .lock()
            .map_err(|_| "PackageInstaller streaming state lock is poisoned".to_owned())
    }

    fn executor(&self) -> Result<Arc<dyn PackageInstallerStreamingExecutor>, String> {
        self.executor
            .lock()
            .map_err(|_| "PackageInstaller streaming executor lock is poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "PackageInstaller streaming executor is not attached".to_owned())
    }

    fn incremental_handle(
        &self,
        session_id: i32,
    ) -> Result<Arc<IncrementalSessionHandleOwner>, String> {
        let state = self.state()?;
        match state.sessions.get(&session_id) {
            Some(SessionRuntime::Incremental { handle, .. }) => Ok(handle.clone()),
            Some(SessionRuntime::Regular { .. }) => {
                Err("operation requires an Incremental session".to_owned())
            }
            None => Err(format!(
                "Incremental session {session_id} has not been initialized"
            )),
        }
    }

    fn finalization_capability(
        &self,
        session_id: i32,
        generation: u64,
    ) -> Result<Option<IncrementalInstallFinalizationCapability>, String> {
        let state = self.state()?;
        match state.sessions.get(&session_id) {
            Some(SessionRuntime::Incremental { common, handle, .. }) => {
                if common.generation != generation {
                    return Err(format!(
                        "stale Incremental finalization generation {generation} for session {session_id}"
                    ));
                }
                if common.phase != SessionPhase::Ready {
                    return Err(format!(
                        "Incremental session {session_id} is not IMAGE_READY"
                    ));
                }
                Ok(Some(IncrementalInstallFinalizationCapability {
                    session_id,
                    generation,
                    owner: handle.clone(),
                }))
            }
            Some(SessionRuntime::Regular { .. }) | None => Ok(None),
        }
    }

    fn prepare(
        self: &Arc<Self>,
        sessions: SessionSetWork,
        generation: u64,
        progress: Progress,
        fatal: Fatal,
        system_unrecoverable: SystemUnrecoverable,
        completion: Completion,
    ) -> Result<(), String> {
        if generation == 0 {
            return Err("PackageInstaller DataLoader generation is invalid".to_owned());
        }
        self.executor()?;
        let root_id = sessions.root_session_id;
        let loader_sessions = sessions
            .sessions
            .into_iter()
            .filter(|session| session.params.dataLoaderType != 0 && !session.data_loader_finished)
            .collect::<Vec<_>>();
        if loader_sessions.is_empty() {
            completion(DataLoaderPreparationResult::Ready);
            return Ok(());
        }
        {
            let mut state = self.state()?;
            if state.shutting_down {
                return Err("PackageInstaller streaming adapter is shutting down".to_owned());
            }
            if state.attempts.contains_key(&root_id) {
                return Err(format!(
                    "DataLoader root {root_id} already has an active generation"
                ));
            }
            state.attempts.insert(
                root_id,
                RootAttempt {
                    generation,
                    pending: loader_sessions
                        .iter()
                        .map(|session| session.session_id)
                        .collect(),
                    completion: Some(completion),
                },
            );
        }

        for session in loader_sessions {
            let result = match session.params.dataLoaderType {
                DATA_LOADER_STREAMING => self.prepare_regular(
                    root_id,
                    generation,
                    session,
                    Arc::clone(&progress),
                    Arc::clone(&fatal),
                    Arc::clone(&system_unrecoverable),
                ),
                DATA_LOADER_INCREMENTAL => self.prepare_incremental(
                    root_id,
                    generation,
                    session,
                    Arc::clone(&progress),
                    Arc::clone(&fatal),
                    Arc::clone(&system_unrecoverable),
                ),
                kind => Err(PreparationError::Failed(format!(
                    "unsupported DataLoader type {kind}"
                ))),
            };
            if let Err(error) = result {
                self.finish_attempt(root_id, generation, error.into_result());
                break;
            }
        }
        self.finish_if_ready(root_id, generation);
        Ok(())
    }

    fn prepare_regular(
        self: &Arc<Self>,
        root_id: i32,
        generation: u64,
        session: SessionInstallWork,
        progress: Progress,
        fatal: Fatal,
        system_unrecoverable: SystemUnrecoverable,
    ) -> Result<(), PreparationError> {
        let storage_inputs = self
            .storage
            .prepare_inputs(&session)
            .map_err(PreparationError::Failed)?;
        let (params, added, removed, mode) = session_inputs(&session, storage_inputs)?;
        if !matches!(mode, PackageInstallerStreamingStorageModeInputs::Regular) {
            return Err(PreparationError::Failed(
                "Storage returned Incremental inputs for a regular DataLoader session".to_owned(),
            ));
        }
        let params = Arc::new(params);
        let added = Arc::new(added);

        let previous = {
            let mut state = self.state().map_err(PreparationError::Failed)?;
            let reusable_phase = match state.sessions.get_mut(&session.session_id) {
                Some(SessionRuntime::Regular { common, .. })
                    if common.phase == SessionPhase::Terminal =>
                {
                    return Err(PreparationError::Failed(
                        "previous DataLoader generation failed terminally".to_owned(),
                    ));
                }
                Some(SessionRuntime::Regular { common, .. })
                    if !matches!(
                        common.phase,
                        SessionPhase::Unavailable | SessionPhase::Terminal
                    ) =>
                {
                    common.root_session_id = root_id;
                    common.generation = generation;
                    common.progress = progress.clone();
                    common.fatal = fatal.clone();
                    common.system_unrecoverable = system_unrecoverable.clone();
                    Some(common.phase)
                }
                Some(SessionRuntime::Incremental { .. }) => {
                    return Err(PreparationError::Failed(
                        "session changed DataLoader type across generations".to_owned(),
                    ));
                }
                _ => None,
            };
            if let Some(phase) = reusable_phase {
                if phase == SessionPhase::Ready {
                    if let Some(attempt) = state.attempts.get_mut(&root_id) {
                        attempt.pending.remove(&session.session_id);
                    }
                }
                return Ok(());
            }
            state.sessions.remove(&session.session_id)
        };
        if let Some(SessionRuntime::Regular {
            destroy_requested: false,
            ..
        }) = previous
        {
            self.data_loader_manager
                .unbind_from_data_loader(session.session_id)
                .map_err(|error| PreparationError::Unavailable(error.to_string()))?;
        }

        let allowed = added
            .iter()
            .map(|file| file.name.clone())
            .collect::<BTreeSet<_>>();
        let connector = BnPackageInstallerSessionFileSystemConnector::new_binder(
            StreamingFileSystemConnector {
                session_id: session.session_id,
                allowed,
                storage: Arc::clone(&self.storage),
            },
            BinderFeatures::default(),
        );
        let listener = BnDataLoaderStatusListener::new_binder(
            RegularStatusListener {
                session_id: session.session_id,
                inner: Arc::downgrade(self),
            },
            BinderFeatures::default(),
        );
        {
            self.state()
                .map_err(PreparationError::Failed)?
                .sessions
                .insert(
                    session.session_id,
                    SessionRuntime::Regular {
                        common: CommonRuntime {
                            root_session_id: root_id,
                            generation,
                            phase: SessionPhase::Binding,
                            params: Arc::clone(&params),
                            added,
                            removed,
                            progress,
                            fatal,
                            system_unrecoverable,
                        },
                        listener: listener.clone(),
                        connector,
                        destroy_requested: false,
                    },
                );
        }
        match self.data_loader_manager.bind_to_data_loader(
            session.session_id,
            params.as_ref(),
            0,
            &listener,
        ) {
            Ok(true) => Ok(()),
            Ok(false) => {
                self.mark_regular_terminal(session.session_id, false);
                Err(PreparationError::Failed(
                    "Failed to initialize data loader".to_owned(),
                ))
            }
            Err(error) => {
                self.mark_regular_unavailable(session.session_id, false);
                Err(PreparationError::Unavailable(error.to_string()))
            }
        }
    }

    fn prepare_incremental(
        self: &Arc<Self>,
        root_id: i32,
        generation: u64,
        session: SessionInstallWork,
        progress: Progress,
        fatal: Fatal,
        system_unrecoverable: SystemUnrecoverable,
    ) -> Result<(), PreparationError> {
        let storage_inputs = self
            .storage
            .prepare_inputs(&session)
            .map_err(PreparationError::Failed)?;
        let (params, added, removed, mode) = session_inputs(&session, storage_inputs)?;
        let PackageInstallerStreamingStorageModeInputs::Incremental {
            stage_directory: stage,
            inherited_code_parent: inherited,
            per_uid_read_timeouts: per_uid,
            ..
        } = mode
        else {
            return Err(PreparationError::Failed(
                "Storage returned regular inputs for an Incremental session".to_owned(),
            ));
        };
        let params = Arc::new(params);
        let added = Arc::new(added);

        let existing_handle = {
            let mut state = self.state().map_err(PreparationError::Failed)?;
            let existing = match state.sessions.get_mut(&session.session_id) {
                Some(SessionRuntime::Incremental {
                    common,
                    handle,
                    data_loader_id,
                    ..
                }) => {
                    if common.phase == SessionPhase::Terminal {
                        return Err(PreparationError::Failed(
                            "previous Incremental generation failed terminally".to_owned(),
                        ));
                    }
                    common.root_session_id = root_id;
                    common.generation = generation;
                    common.progress = progress.clone();
                    common.fatal = fatal.clone();
                    common.system_unrecoverable = system_unrecoverable.clone();
                    if common.phase == SessionPhase::Ready {
                        Some((true, handle.clone()))
                    } else {
                        common.phase = SessionPhase::Loading;
                        *data_loader_id = None;
                        Some((false, handle.clone()))
                    }
                }
                Some(SessionRuntime::Regular { .. }) => {
                    return Err(PreparationError::Failed(
                        "session changed DataLoader type across generations".to_owned(),
                    ));
                }
                None => None,
            };
            if let Some((ready, handle)) = existing {
                if ready {
                    if let Some(attempt) = state.attempts.get_mut(&root_id) {
                        attempt.pending.remove(&session.session_id);
                    }
                    return Ok(());
                }
                Some(handle)
            } else {
                None
            }
        };

        let handle = if let Some(handle) = existing_handle {
            handle
        } else {
            let handle = Arc::new(
                IncrementalSessionHandleOwner::new(initialize_incremental(
                    self.incremental_service,
                    &stage,
                    inherited.as_deref(),
                    params.as_ref(),
                )?)
                .map_err(PreparationError::Failed)?,
            );
            for file in added.iter() {
                if file.location.0 != LOCATION_DATA_APP {
                    return Err(PreparationError::Failed(format!(
                        "Unknown Incremental file location {} for {}",
                        file.location.0, file.name
                    )));
                }
                make_incremental_file(handle.raw(), file)?;
            }
            self.state()
                .map_err(PreparationError::Failed)?
                .sessions
                .insert(
                    session.session_id,
                    SessionRuntime::Incremental {
                        common: CommonRuntime {
                            root_session_id: root_id,
                            generation,
                            phase: SessionPhase::Loading,
                            params: Arc::clone(&params),
                            added,
                            removed,
                            progress,
                            fatal,
                            system_unrecoverable,
                        },
                        handle: Arc::clone(&handle),
                        data_loader_id: None,
                        storage_id: None,
                        system_data_loader: session.params.dataLoaderPackageName.as_deref()
                            == Some("android"),
                    },
                );
            handle
        };

        let timeouts = per_uid
            .iter()
            .map(|timeout| IncrementalPerUidReadTimeouts {
                uid: timeout.uid,
                min_time_us: timeout.min_time_us,
                min_pending_time_us: timeout.min_pending_time_us,
                max_pending_time_us: timeout.max_pending_time_us,
            })
            .collect::<Vec<_>>();
        let route = Arc::new(IncrementalCallbackRoute {
            inner: Arc::downgrade(self),
            session_id: session.session_id,
        });
        let callbacks = IncrementalFileSessionCallbacks {
            context: Arc::as_ptr(&route) as *mut c_void,
            retain_context: Some(retain_incremental_callback_context),
            release_context: Some(release_incremental_callback_context),
            on_status: Some(on_incremental_status),
            on_health: Some(on_incremental_health),
            on_progress: Some(on_incremental_progress),
        };
        let owned_params = OwnedIncrementalParams::new(params.as_ref())?;
        let health = IncrementalStorageHealthCheckParams {
            blocked_timeout_ms: BLOCKED_TIMEOUT_MS,
            unhealthy_timeout_ms: UNHEALTHY_TIMEOUT_MS,
            unhealthy_monitoring_ms: UNHEALTHY_MONITORING_MS,
        };
        let status = unsafe {
            Incremental_IncrementalFileSession_StartLoading(
                handle.raw(),
                generation,
                &owned_params.raw,
                &callbacks,
                &health,
                timeouts.as_ptr(),
                timeouts.len() as u64,
            )
        };
        map_incremental_status(status, "start Incremental loading")
    }

    fn post_regular_status(self: &Arc<Self>, session_id: i32, status: i32) {
        let inner = Arc::clone(self);
        let Ok(executor) = self.executor() else { return };
        if let Err(error) = executor.post(Box::new(move || {
            inner.handle_regular_status(session_id, status);
        })) {
            log::error!("PackageInstaller: rejected DataLoader status enqueue: {error}");
        }
    }

    fn handle_regular_status(self: &Arc<Self>, session_id: i32, status: i32) {
        match status {
            DATA_LOADER_BINDING | DATA_LOADER_STOPPED => {}
            DATA_LOADER_BOUND => {
                let command = {
                    let Ok(mut state) = self.state() else { return };
                    let Some(SessionRuntime::Regular {
                        common,
                        listener,
                        connector,
                        ..
                    }) = state.sessions.get_mut(&session_id)
                    else {
                        return;
                    };
                    if common.phase != SessionPhase::Binding {
                        return;
                    }
                    common.phase = SessionPhase::Creating;
                    (
                        common.root_session_id,
                        common.generation,
                        Arc::clone(&common.params),
                        listener.clone(),
                        connector.clone(),
                    )
                };
                let result = self
                    .data_loader_manager
                    .get_data_loader(session_id)
                    .and_then(|loader| loader.ok_or(binder::StatusCode::DEAD_OBJECT.into()))
                    .and_then(|loader| {
                        let control = FileSystemControlParcel {
                            callback: Some(command.4.clone()),
                            ..Default::default()
                        };
                        loader.create(session_id, command.2.as_ref(), &control, &command.3)
                    });
                if let Err(error) = result {
                    self.mark_regular_unavailable(session_id, false);
                    self.finish_attempt(
                        command.0,
                        command.1,
                        DataLoaderPreparationResult::Unavailable(error.to_string()),
                    );
                }
            }
            DATA_LOADER_CREATED => {
                let Some((root, generation)) =
                    self.advance_regular_phase(session_id, SessionPhase::Creating, SessionPhase::Starting)
                else {
                    return;
                };
                let result = self
                    .data_loader_manager
                    .get_data_loader(session_id)
                    .and_then(|loader| loader.ok_or(binder::StatusCode::DEAD_OBJECT.into()))
                    .and_then(|loader| loader.start(session_id));
                if let Err(error) = result {
                    self.mark_regular_unavailable(session_id, false);
                    self.finish_attempt(
                        root,
                        generation,
                        DataLoaderPreparationResult::Unavailable(error.to_string()),
                    );
                }
            }
            DATA_LOADER_STARTED => self.prepare_image_for_session(session_id, false),
            DATA_LOADER_IMAGE_READY => {
                let terminal = {
                    let Ok(mut state) = self.state() else { return };
                    let Some(SessionRuntime::Regular {
                        common,
                        destroy_requested,
                        ..
                    }) = state.sessions.get_mut(&session_id)
                    else {
                        return;
                    };
                    if common.phase != SessionPhase::Preparing {
                        return;
                    }
                    common.phase = SessionPhase::Ready;
                    *destroy_requested = true;
                    (common.root_session_id, common.generation)
                };
                if let Ok(Some(loader)) = self.data_loader_manager.get_data_loader(session_id) {
                    let _ = loader.destroy(session_id);
                }
                self.mark_ready(terminal.0, terminal.1, session_id);
            }
            DATA_LOADER_IMAGE_NOT_READY => {
                let terminal = self.mark_regular_terminal(session_id, true);
                if let Ok(Some(loader)) = self.data_loader_manager.get_data_loader(session_id) {
                    let _ = loader.destroy(session_id);
                }
                if let Some((root, generation)) = terminal {
                    if !self.finish_attempt(
                        root,
                        generation,
                        DataLoaderPreparationResult::Failed(
                            "Failed to prepare DataLoader image".to_owned(),
                        ),
                    ) {
                        self.report_late_fatal(
                            session_id,
                            generation,
                            "Failed to prepare DataLoader image",
                        );
                    }
                }
            }
            DATA_LOADER_DESTROYED | DATA_LOADER_UNAVAILABLE => {
                if let Some((root, generation)) = self.mark_regular_unavailable(session_id, true) {
                    self.finish_attempt(
                        root,
                        generation,
                        DataLoaderPreparationResult::Unavailable(
                            "DataLoader unavailable".to_owned(),
                        ),
                    );
                }
            }
            DATA_LOADER_UNRECOVERABLE => {
                let post_ready_system_failure = {
                    let Ok(state) = self.state() else { return };
                    match state.sessions.get(&session_id) {
                        Some(SessionRuntime::Regular { common, .. })
                            if common.phase == SessionPhase::Ready
                                && common.params.packageName == "android" =>
                        {
                            Some(Arc::clone(&common.system_unrecoverable))
                        }
                        _ => None,
                    }
                };
                if let Some(callback) = post_ready_system_failure {
                    callback(session_id);
                    return;
                }
                if let Some((root, generation)) = self.mark_regular_terminal(session_id, true) {
                    if !self.finish_attempt(
                        root,
                        generation,
                        DataLoaderPreparationResult::Failed(
                            "DataLoader reported unrecoverable failure".to_owned(),
                        ),
                    ) {
                        self.report_late_fatal(
                            session_id,
                            generation,
                            "DataLoader reported unrecoverable failure",
                        );
                    }
                }
            }
            _ => {}
        }
    }

    fn advance_regular_phase(
        &self,
        session_id: i32,
        expected: SessionPhase,
        next: SessionPhase,
    ) -> Option<(i32, u64)> {
        let mut state = self.state().ok()?;
        let SessionRuntime::Regular { common, .. } = state.sessions.get_mut(&session_id)? else {
            return None;
        };
        if common.phase != expected {
            return None;
        }
        common.phase = next;
        Some((common.root_session_id, common.generation))
    }

    fn mark_regular_terminal(
        &self,
        session_id: i32,
        destroy_requested: bool,
    ) -> Option<(i32, u64)> {
        let mut state = self.state().ok()?;
        let SessionRuntime::Regular {
            common,
            destroy_requested: requested,
            ..
        } = state.sessions.get_mut(&session_id)?
        else {
            return None;
        };
        if matches!(common.phase, SessionPhase::Ready | SessionPhase::Terminal) {
            return None;
        }
        common.phase = SessionPhase::Terminal;
        *requested |= destroy_requested;
        Some((common.root_session_id, common.generation))
    }

    fn mark_regular_unavailable(
        &self,
        session_id: i32,
        cleanup_owned_elsewhere: bool,
    ) -> Option<(i32, u64)> {
        let mut state = self.state().ok()?;
        let SessionRuntime::Regular {
            common,
            destroy_requested,
            ..
        } = state.sessions.get_mut(&session_id)?
        else {
            return None;
        };
        if matches!(common.phase, SessionPhase::Ready | SessionPhase::Terminal) {
            return None;
        }
        common.phase = SessionPhase::Unavailable;
        *destroy_requested |= cleanup_owned_elsewhere;
        Some((common.root_session_id, common.generation))
    }

    fn post_incremental_status(
        self: &Arc<Self>,
        session_id: i32,
        handle: u64,
        generation: u64,
        data_loader_id: i32,
        status: i32,
    ) {
        let inner = Arc::clone(self);
        let Ok(executor) = self.executor() else { return };
        if let Err(error) = executor.post(Box::new(move || {
            inner.handle_incremental_status(session_id, handle, generation, data_loader_id, status);
        })) {
            log::error!("PackageInstaller: rejected Incremental status enqueue: {error}");
        }
    }

    fn handle_incremental_status(
        self: &Arc<Self>,
        session_id: i32,
        handle: u64,
        generation: u64,
        data_loader_id: i32,
        status: i32,
    ) {
        let identity_valid = {
            let Ok(mut state) = self.state() else { return };
            let Some(SessionRuntime::Incremental {
                common,
                handle: expected_handle,
                data_loader_id: expected_data_loader_id,
                ..
            }) = state.sessions.get_mut(&session_id)
            else {
                return;
            };
            if expected_handle.raw() != handle || common.generation != generation {
                return;
            }
            match expected_data_loader_id {
                Some(expected) if *expected != data_loader_id => false,
                None => {
                    *expected_data_loader_id = Some(data_loader_id);
                    true
                }
                _ => true,
            }
        };
        if !identity_valid {
            if let Some((root, current_generation)) = self.incremental_identity(session_id) {
                if !self.finish_attempt(
                    root,
                    current_generation,
                    DataLoaderPreparationResult::Failed(
                        "Incremental callback changed DataLoader ID".to_owned(),
                    ),
                ) {
                    self.report_late_fatal(
                        session_id,
                        current_generation,
                        "Incremental callback changed DataLoader ID",
                    );
                }
            }
            return;
        }
        if status == DATA_LOADER_UNRECOVERABLE {
            let post_ready_system_failure = {
                let Ok(state) = self.state() else { return };
                match state.sessions.get(&session_id) {
                    Some(SessionRuntime::Incremental {
                        common,
                        system_data_loader: true,
                        ..
                    }) if common.generation == generation
                        && common.phase == SessionPhase::Ready =>
                    {
                        Some(Arc::clone(&common.system_unrecoverable))
                    }
                    _ => None,
                }
            };
            if let Some(callback) = post_ready_system_failure {
                callback(session_id);
                return;
            }
        }
        match status {
            DATA_LOADER_BINDING | DATA_LOADER_BOUND | DATA_LOADER_CREATED | DATA_LOADER_STOPPED => {
            }
            DATA_LOADER_STARTED => self.prepare_image_for_session(session_id, true),
            DATA_LOADER_IMAGE_READY => {
                let ready = {
                    let Ok(mut state) = self.state() else { return };
                    let Some(SessionRuntime::Incremental { common, .. }) =
                        state.sessions.get_mut(&session_id)
                    else {
                        return;
                    };
                    if common.generation != generation || common.phase != SessionPhase::Preparing {
                        return;
                    }
                    common.phase = SessionPhase::Ready;
                    (common.root_session_id, common.generation)
                };
                self.mark_ready(ready.0, ready.1, session_id);
            }
            DATA_LOADER_IMAGE_NOT_READY => self.finish_incremental_failure(
                session_id,
                generation,
                "Failed to prepare Incremental image",
                false,
            ),
            DATA_LOADER_DESTROYED | DATA_LOADER_UNAVAILABLE => self.finish_incremental_failure(
                session_id,
                generation,
                "Incremental DataLoader unavailable",
                true,
            ),
            DATA_LOADER_UNRECOVERABLE => self.finish_incremental_failure(
                session_id,
                generation,
                "Incremental DataLoader reported unrecoverable failure",
                false,
            ),
            _ => {}
        }
    }

    fn prepare_image_for_session(&self, session_id: i32, incremental: bool) {
        let command = {
            let Ok(mut state) = self.state() else { return };
            let Some(runtime) = state.sessions.get_mut(&session_id) else {
                return;
            };
            let data_loader_id = match runtime {
                SessionRuntime::Regular { .. } => session_id,
                SessionRuntime::Incremental {
                    data_loader_id: Some(data_loader_id),
                    ..
                } => *data_loader_id,
                SessionRuntime::Incremental {
                    data_loader_id: None,
                    ..
                } => return,
            };
            let common = runtime.common_mut();
            let expected = if incremental {
                SessionPhase::Loading
            } else {
                SessionPhase::Starting
            };
            if common.phase != expected {
                return;
            }
            common.phase = SessionPhase::Preparing;
            (
                common.root_session_id,
                common.generation,
                data_loader_id,
                Arc::clone(&common.added),
                common.removed.clone(),
            )
        };
        let result = self
            .data_loader_manager
            .get_data_loader(command.2)
            .and_then(|loader| loader.ok_or(binder::StatusCode::DEAD_OBJECT.into()))
            .and_then(|loader| loader.prepare_image(command.2, command.3.as_slice(), &command.4));
        if let Err(error) = result {
            if incremental {
                self.finish_incremental_failure(session_id, command.1, &error.to_string(), true);
                return;
            }
            self.mark_regular_unavailable(session_id, false);
            self.finish_attempt(
                command.0,
                command.1,
                DataLoaderPreparationResult::Unavailable(error.to_string()),
            );
        }
    }

    fn incremental_identity(&self, session_id: i32) -> Option<(i32, u64)> {
        let state = self.state().ok()?;
        let SessionRuntime::Incremental { common, .. } = state.sessions.get(&session_id)? else {
            return None;
        };
        Some((common.root_session_id, common.generation))
    }

    fn finish_incremental_failure(
        &self,
        session_id: i32,
        generation: u64,
        message: &str,
        unavailable: bool,
    ) {
        let identity = {
            let Ok(mut state) = self.state() else { return };
            let Some(SessionRuntime::Incremental { common, .. }) =
                state.sessions.get_mut(&session_id)
            else {
                return;
            };
            if common.generation != generation
                || matches!(common.phase, SessionPhase::Ready | SessionPhase::Terminal)
            {
                return;
            }
            common.phase = if unavailable {
                SessionPhase::Unavailable
            } else {
                SessionPhase::Terminal
            };
            (common.root_session_id, common.generation)
        };
        let delivered = self.finish_attempt(
            identity.0,
            identity.1,
            if unavailable {
                DataLoaderPreparationResult::Unavailable(message.to_owned())
            } else {
                DataLoaderPreparationResult::Failed(message.to_owned())
            },
        );
        if !unavailable && !delivered {
            self.report_late_fatal(session_id, identity.1, message);
        }
    }

    fn post_incremental_health(
        self: &Arc<Self>,
        session_id: i32,
        handle: u64,
        generation: u64,
        storage_id: i32,
        status: i32,
    ) {
        let inner = Arc::clone(self);
        let Ok(executor) = self.executor() else { return };
        if let Err(error) = executor.post(Box::new(move || {
            let system_loader = {
                let Ok(mut state) = inner.state() else { return };
                let Some(SessionRuntime::Incremental {
                    common,
                    handle: expected,
                    storage_id: expected_storage_id,
                    system_data_loader,
                    ..
                }) = state.sessions.get_mut(&session_id)
                else {
                    return;
                };
                if expected.raw() != handle || common.generation != generation {
                    return;
                }
                match expected_storage_id {
                    Some(expected) if *expected != storage_id => return,
                    None => *expected_storage_id = Some(storage_id),
                    _ => {}
                }
                *system_data_loader
            };
            let failed = match status {
                STORAGE_HEALTH_OK => false,
                STORAGE_HEALTH_READS_PENDING | STORAGE_HEALTH_BLOCKED => !system_loader,
                STORAGE_HEALTH_UNHEALTHY => true,
                _ => false,
            };
            if failed {
                inner.finish_incremental_failure(
                    session_id,
                    generation,
                    "Incremental image is missing pages required for installation",
                    false,
                );
            }
        })) {
            log::error!("PackageInstaller: rejected Incremental health enqueue: {error}");
        }
    }

    fn post_incremental_progress(
        self: &Arc<Self>,
        session_id: i32,
        handle: u64,
        generation: u64,
        storage_id: i32,
        progress_value: f32,
    ) {
        let inner = Arc::clone(self);
        let Ok(executor) = self.executor() else { return };
        if let Err(error) = executor.post(Box::new(move || {
            let callback = {
                let Ok(mut state) = inner.state() else { return };
                let Some(SessionRuntime::Incremental {
                    common,
                    handle: expected,
                    storage_id: expected_storage_id,
                    ..
                }) = state.sessions.get_mut(&session_id)
                else {
                    return;
                };
                if expected.raw() != handle || common.generation != generation {
                    return;
                }
                match expected_storage_id {
                    Some(expected) if *expected != storage_id => return,
                    None => *expected_storage_id = Some(storage_id),
                    _ => {}
                }
                Arc::clone(&common.progress)
            };
            callback(session_id, progress_value);
        })) {
            log::error!("PackageInstaller: rejected Incremental progress enqueue: {error}");
        }
    }

    fn mark_ready(&self, root_id: i32, generation: u64, session_id: i32) {
        let completion = {
            let Ok(mut state) = self.state() else { return };
            let Some(attempt) = state.attempts.get_mut(&root_id) else {
                return;
            };
            if attempt.generation != generation {
                return;
            }
            attempt.pending.remove(&session_id);
            if !attempt.pending.is_empty() {
                return;
            }
            state
                .attempts
                .remove(&root_id)
                .and_then(|mut attempt| attempt.completion.take())
        };
        if let Some(completion) = completion {
            completion(DataLoaderPreparationResult::Ready);
        }
    }

    fn finish_if_ready(&self, root_id: i32, generation: u64) {
        let ready =
            self.state()
                .ok()
                .and_then(|state| {
                    state.attempts.get(&root_id).map(|attempt| {
                        attempt.generation == generation && attempt.pending.is_empty()
                    })
                })
                .unwrap_or(false);
        if ready {
            self.finish_attempt(root_id, generation, DataLoaderPreparationResult::Ready);
        }
    }

    fn finish_attempt(
        &self,
        root_id: i32,
        generation: u64,
        result: DataLoaderPreparationResult,
    ) -> bool {
        let completion = {
            let Ok(mut state) = self.state() else { return false };
            if state
                .attempts
                .get(&root_id)
                .map(|attempt| attempt.generation)
                != Some(generation)
            {
                return false;
            }
            state
                .attempts
                .remove(&root_id)
                .and_then(|mut attempt| attempt.completion.take())
        };
        if let Some(completion) = completion {
            completion(result);
            true
        } else {
            false
        }
    }

    fn report_late_fatal(&self, session_id: i32, generation: u64, message: &str) {
        let callback = {
            let Ok(state) = self.state() else { return };
            let Some(runtime) = state.sessions.get(&session_id) else {
                return;
            };
            if runtime.common().generation != generation {
                return;
            }
            Arc::clone(&runtime.common().fatal)
        };
        callback(session_id, message.to_owned());
    }

    fn release(&self, session_id: i32, reason: DataLoaderReleaseReason) -> Result<(), String> {
        let runtime = {
            let mut state = self.state()?;
            let runtime = state.sessions.remove(&session_id);
            if let Some(runtime) = runtime.as_ref() {
                state.attempts.remove(&runtime.common().root_session_id);
            }
            runtime
        };
        let Some(runtime) = runtime else { return Ok(()) };
        release_runtime(&self.data_loader_manager, session_id, runtime, reason)
    }

    fn shutdown(&self) -> Result<(), String> {
        let runtimes = {
            let mut state = self.state()?;
            if state.shutting_down {
                return Ok(());
            }
            state.shutting_down = true;
            state.attempts.clear();
            std::mem::take(&mut state.sessions)
        };
        let mut first_error = None;
        for (session_id, runtime) in runtimes {
            if let Err(error) = release_runtime(
                &self.data_loader_manager,
                session_id,
                runtime,
                DataLoaderReleaseReason::Cancel,
            ) {
                first_error.get_or_insert(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    }
}

impl Drop for StreamingInner {
    fn drop(&mut self) {
        let state = self
            .state
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.shutting_down = true;
        state.attempts.clear();
        let runtimes = std::mem::take(&mut state.sessions);
        for (session_id, runtime) in runtimes {
            let _ = release_runtime(
                &self.data_loader_manager,
                session_id,
                runtime,
                DataLoaderReleaseReason::Cancel,
            );
        }
    }
}

fn release_runtime(
    manager: &NativeDataLoaderManagerClient,
    session_id: i32,
    runtime: SessionRuntime,
    reason: DataLoaderReleaseReason,
) -> Result<(), String> {
    match runtime {
        SessionRuntime::Regular {
            common,
            destroy_requested,
            ..
        } => {
            if !destroy_requested && common.phase != SessionPhase::Ready {
                manager
                    .unbind_from_data_loader(session_id)
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        }
        SessionRuntime::Incremental { common, handle, .. } => match reason {
            DataLoaderReleaseReason::Complete => {
                handle.terminal(common.generation, IncrementalTerminalAction::Complete)
            }
            DataLoaderReleaseReason::Cancel => {
                handle.terminal(common.generation, IncrementalTerminalAction::Cancel)
            }
        },
    }
}

struct RegularStatusListener {
    session_id: i32,
    inner: Weak<StreamingInner>,
}

impl Interface for RegularStatusListener {}

impl IDataLoaderStatusListener for RegularStatusListener {
    fn r#onStatusChanged(&self, data_loader_id: i32, status: i32) -> binder::Result<()> {
        if data_loader_id != self.session_id {
            return Err(security(format!(
                "DataLoader ID mismatch: expected {}, received {data_loader_id}",
                self.session_id
            )));
        }
        if let Some(inner) = self.inner.upgrade() {
            inner.post_regular_status(self.session_id, status);
        }
        Ok(())
    }
}

struct StreamingFileSystemConnector {
    session_id: i32,
    allowed: BTreeSet<String>,
    storage: Arc<dyn PackageInstallerStreamingStorage>,
}

impl Interface for StreamingFileSystemConnector {}

impl IPackageInstallerSessionFileSystemConnector for StreamingFileSystemConnector {
    fn r#writeData(
        &self,
        name: &str,
        offset_bytes: i64,
        length_bytes: i64,
        fd: &ParcelFileDescriptor,
    ) -> binder::Result<()> {
        if offset_bytes < 0 || length_bytes < -1 {
            return Err(illegal_argument("invalid DataLoader write range"));
        }
        if !self.allowed.contains(name) {
            return Err(security("File name is not in the added-file set"));
        }
        self.storage
            .write_data(self.session_id, name, offset_bytes, length_bytes, fd)
            .map_err(illegal_state)
    }
}

fn session_inputs(
    session: &SessionInstallWork,
    inputs: PackageInstallerStreamingStorageInputs,
) -> Result<
    (
        DataLoaderParamsParcel,
        Vec<InstallationFileParcel>,
        Vec<String>,
        PackageInstallerStreamingStorageModeInputs,
    ),
    PreparationError,
> {
    if inputs.session_id != session.session_id || inputs.user_id != session.user_id {
        return Err(PreparationError::Failed(format!(
            "Storage input identity mismatch for session {}",
            session.session_id
        )));
    }
    let package_name = session
        .params
        .dataLoaderPackageName
        .clone()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| PreparationError::Failed("missing DataLoader package".to_owned()))?;
    let class_name = session
        .params
        .dataLoaderClassName
        .clone()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| PreparationError::Failed("missing DataLoader class".to_owned()))?;
    let params = DataLoaderParamsParcel {
        r#type: DataLoaderType(session.params.dataLoaderType),
        packageName: package_name,
        className: class_name,
        arguments: session
            .params
            .dataLoaderArguments
            .clone()
            .unwrap_or_default(),
    };
    let mut added = Vec::with_capacity(inputs.added_files.len());
    let mut names = BTreeSet::new();
    for file in inputs.added_files {
        if !valid_ext_filename(&file.name) {
            return Err(PreparationError::Failed(format!(
                "invalid DataLoader filename {}",
                file.name
            )));
        }
        if !names.insert(file.name.clone()) {
            return Err(PreparationError::Failed(format!(
                "duplicate DataLoader file {}",
                file.name
            )));
        }
        if file.length_bytes < 0 {
            return Err(PreparationError::Failed(format!(
                "negative DataLoader file length for {}",
                file.name
            )));
        }
        added.push(InstallationFileParcel {
            name: file.name,
            location: InstallationFileLocation(LOCATION_DATA_APP),
            size: file.length_bytes,
            metadata: file.metadata,
            signature: file.signature,
        });
    }
    for name in &inputs.removed_files {
        if !valid_ext_filename(name) || !names.insert(name.clone()) {
            return Err(PreparationError::Failed(format!(
                "invalid or duplicate DataLoader removal {}",
                name
            )));
        }
    }
    Ok((params, added, inputs.removed_files, inputs.mode))
}

fn valid_ext_filename(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name
            .as_bytes()
            .iter()
            .any(|byte| matches!(byte, b'/' | b'\\' | 0))
}

enum PreparationError {
    Unavailable(String),
    Failed(String),
}

impl PreparationError {
    fn into_result(self) -> DataLoaderPreparationResult {
        match self {
            Self::Unavailable(message) => DataLoaderPreparationResult::Unavailable(message),
            Self::Failed(message) => DataLoaderPreparationResult::Failed(message),
        }
    }

    fn into_result_message(self) -> String {
        match self {
            Self::Unavailable(message) | Self::Failed(message) => message,
        }
    }
}

#[repr(C)]
struct IncrementalByteSpan {
    data: *const u8,
    size: u64,
}

#[repr(C)]
struct IncrementalDataLoaderParams {
    r#type: i32,
    package_name: *const c_char,
    class_name: *const c_char,
    arguments: *const c_char,
}

#[repr(C)]
struct IncrementalStorageHealthCheckParams {
    blocked_timeout_ms: i32,
    unhealthy_timeout_ms: i32,
    unhealthy_monitoring_ms: i32,
}

#[repr(C)]
struct IncrementalPerUidReadTimeouts {
    uid: i32,
    min_time_us: i64,
    min_pending_time_us: i64,
    max_pending_time_us: i64,
}

#[repr(C)]
struct IncrementalNewFileParams {
    size: i64,
    mode: i32,
    skip_if_exists: i32,
    file_id: IncrementalByteSpan,
    metadata: IncrementalByteSpan,
    signature: IncrementalByteSpan,
    content: IncrementalByteSpan,
}

type StatusCallback = extern "C" fn(*mut c_void, u64, u64, i32, i32);
type HealthCallback = extern "C" fn(*mut c_void, u64, u64, i32, i32);
type ProgressCallback = extern "C" fn(*mut c_void, u64, u64, i32, f32);

#[repr(C)]
struct IncrementalFileSessionCallbacks {
    context: *mut c_void,
    retain_context: Option<extern "C" fn(*mut c_void)>,
    release_context: Option<extern "C" fn(*mut c_void)>,
    on_status: Option<StatusCallback>,
    on_health: Option<HealthCallback>,
    on_progress: Option<ProgressCallback>,
}

extern "C" {
    fn Incremental_IncrementalFileSession_Initialize(
        service: u64,
        stage_dir: *const c_char,
        inherited_dir: *const c_char,
        params: *const IncrementalDataLoaderParams,
        session: *mut u64,
    ) -> i32;
    fn Incremental_IncrementalFileSession_MakeFile(
        session: u64,
        path: *const c_char,
        params: *const IncrementalNewFileParams,
    ) -> i32;
    fn Incremental_IncrementalFileSession_MakeLink(
        session: u64,
        relative_path: *const c_char,
        from_base: *const c_char,
        to_base: *const c_char,
        linked: *mut i32,
    ) -> i32;
    fn Incremental_IncrementalFileSession_StartLoading(
        session: u64,
        generation: u64,
        params: *const IncrementalDataLoaderParams,
        callbacks: *const IncrementalFileSessionCallbacks,
        health: *const IncrementalStorageHealthCheckParams,
        per_uid_timeouts: *const IncrementalPerUidReadTimeouts,
        per_uid_timeout_count: u64,
    ) -> i32;
    fn Incremental_IncrementalFileSession_DisallowReadLogs(session: u64) -> i32;
    fn Incremental_IncrementalFileSession_IsFullyLoaded(session: u64, loaded: *mut i32) -> i32;
    fn Incremental_IncrementalFileSession_GetLoadingProgress(
        session: u64,
        progress: *mut f32,
    ) -> i32;
    fn Incremental_IncrementalFileSession_Finalize(
        session: u64,
        generation: u64,
        action: i32,
        final_code_path: *const c_char,
    ) -> i32;
    fn Incremental_IncrementalFileSession_Release(session: u64) -> i32;
}

struct OwnedIncrementalParams {
    _package: CString,
    _class: CString,
    _arguments: CString,
    raw: IncrementalDataLoaderParams,
}

impl OwnedIncrementalParams {
    fn new(params: &DataLoaderParamsParcel) -> Result<Self, PreparationError> {
        let package = CString::new(params.packageName.as_str())
            .map_err(|_| PreparationError::Failed("NUL in DataLoader package".to_owned()))?;
        let class = CString::new(params.className.as_str())
            .map_err(|_| PreparationError::Failed("NUL in DataLoader class".to_owned()))?;
        let arguments = CString::new(params.arguments.as_str())
            .map_err(|_| PreparationError::Failed("NUL in DataLoader arguments".to_owned()))?;
        let raw = IncrementalDataLoaderParams {
            r#type: params.r#type.0,
            package_name: package.as_ptr(),
            class_name: class.as_ptr(),
            arguments: arguments.as_ptr(),
        };
        Ok(Self {
            _package: package,
            _class: class,
            _arguments: arguments,
            raw,
        })
    }
}

fn initialize_incremental(
    service: IncrementalServiceHandle,
    stage: &str,
    inherited: Option<&str>,
    params: &DataLoaderParamsParcel,
) -> Result<u64, PreparationError> {
    let stage = CString::new(stage)
        .map_err(|_| PreparationError::Failed("NUL in Incremental stage path".to_owned()))?;
    let inherited = inherited
        .map(CString::new)
        .transpose()
        .map_err(|_| PreparationError::Failed("NUL in inherited code path".to_owned()))?;
    let owned_params = OwnedIncrementalParams::new(params)?;
    let mut handle = 0;
    let status = unsafe {
        Incremental_IncrementalFileSession_Initialize(
            service.0,
            stage.as_ptr(),
            inherited.as_ref().map_or(ptr::null(), |path| path.as_ptr()),
            &owned_params.raw,
            &mut handle,
        )
    };
    map_incremental_status(status, "initialize Incremental storage")?;
    if handle == 0 {
        return Err(PreparationError::Failed(
            "Incremental initialize returned no session handle".to_owned(),
        ));
    }
    Ok(handle)
}

fn make_incremental_file(
    handle: u64,
    file: &InstallationFileParcel,
) -> Result<(), PreparationError> {
    let name = CString::new(file.name.as_str())
        .map_err(|_| PreparationError::Failed("NUL in Incremental filename".to_owned()))?;
    let params = IncrementalNewFileParams {
        size: file.size,
        mode: 0o777,
        skip_if_exists: 1,
        file_id: empty_span(),
        metadata: span(&file.metadata),
        // V4 signature bytes remain opaque and are validated/consumed by the mature IncFS owner.
        signature: span(&file.signature),
        content: empty_span(),
    };
    let status =
        unsafe { Incremental_IncrementalFileSession_MakeFile(handle, name.as_ptr(), &params) };
    map_incremental_status(status, "add Incremental file")
}

fn make_incremental_content_file(
    handle: u64,
    name: &str,
    content: &[u8],
    mode: i32,
) -> Result<(), PreparationError> {
    let name = CString::new(name)
        .map_err(|_| PreparationError::Failed("NUL in Incremental filename".to_owned()))?;
    let params = IncrementalNewFileParams {
        size: content.len() as i64,
        mode,
        skip_if_exists: 0,
        file_id: empty_span(),
        metadata: empty_span(),
        signature: empty_span(),
        content: span(content),
    };
    let status =
        unsafe { Incremental_IncrementalFileSession_MakeFile(handle, name.as_ptr(), &params) };
    map_incremental_status(status, "create Incremental content file")
}

fn make_incremental_link(
    handle: u64,
    relative_path: &str,
    from_base: &str,
    to_base: &str,
) -> Result<bool, String> {
    let relative_path = CString::new(relative_path)
        .map_err(|_| "NUL in Incremental relative link path".to_owned())?;
    let from_base =
        CString::new(from_base).map_err(|_| "NUL in Incremental source path".to_owned())?;
    let to_base =
        CString::new(to_base).map_err(|_| "NUL in Incremental destination path".to_owned())?;
    let mut linked = 0;
    check_terminal_status(
        unsafe {
            Incremental_IncrementalFileSession_MakeLink(
                handle,
                relative_path.as_ptr(),
                from_base.as_ptr(),
                to_base.as_ptr(),
                &mut linked,
            )
        },
        "link Incremental inherited file",
    )?;
    Ok(linked != 0)
}

fn span(bytes: &[u8]) -> IncrementalByteSpan {
    IncrementalByteSpan {
        data: if bytes.is_empty() {
            ptr::null()
        } else {
            bytes.as_ptr()
        },
        size: bytes.len() as u64,
    }
}

fn empty_span() -> IncrementalByteSpan {
    IncrementalByteSpan {
        data: ptr::null(),
        size: 0,
    }
}

fn map_incremental_status(status: i32, operation: &str) -> Result<(), PreparationError> {
    match status {
        INCREMENTAL_OK => Ok(()),
        INCREMENTAL_DEPENDENCY_UNAVAILABLE => Err(PreparationError::Unavailable(format!(
            "{operation}: dependency unavailable"
        ))),
        _ => Err(PreparationError::Failed(format!(
            "{operation} failed with status {status}"
        ))),
    }
}

fn check_terminal_status(status: i32, operation: &str) -> Result<(), String> {
    if status == INCREMENTAL_OK {
        Ok(())
    } else {
        Err(format!("{operation} failed with status {status}"))
    }
}

struct IncrementalCallbackRoute {
    inner: Weak<StreamingInner>,
    session_id: i32,
}

extern "C" fn retain_incremental_callback_context(context: *mut c_void) {
    if !context.is_null() {
        unsafe { Arc::increment_strong_count(context.cast::<IncrementalCallbackRoute>()) };
    }
}

extern "C" fn release_incremental_callback_context(context: *mut c_void) {
    if !context.is_null() {
        unsafe { Arc::decrement_strong_count(context.cast::<IncrementalCallbackRoute>()) };
    }
}

extern "C" fn on_incremental_status(
    context: *mut c_void,
    handle: u64,
    generation: u64,
    data_loader_id: i32,
    status: i32,
) {
    let Some(route) = callback_route(context) else { return };
    if let Some(inner) = route.inner.upgrade() {
        inner.post_incremental_status(route.session_id, handle, generation, data_loader_id, status);
    }
}

extern "C" fn on_incremental_health(
    context: *mut c_void,
    handle: u64,
    generation: u64,
    storage_id: i32,
    status: i32,
) {
    let Some(route) = callback_route(context) else { return };
    if let Some(inner) = route.inner.upgrade() {
        inner.post_incremental_health(route.session_id, handle, generation, storage_id, status);
    }
}

extern "C" fn on_incremental_progress(
    context: *mut c_void,
    handle: u64,
    generation: u64,
    storage_id: i32,
    progress: f32,
) {
    let Some(route) = callback_route(context) else { return };
    if let Some(inner) = route.inner.upgrade() {
        inner.post_incremental_progress(route.session_id, handle, generation, storage_id, progress);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_replay_is_idempotent_only_for_same_generation_and_action() {
        assert!(!terminal_replay(None, 9, IncrementalTerminalAction::Complete).unwrap());
        assert!(terminal_replay(
            Some((9, IncrementalTerminalAction::Complete)),
            9,
            IncrementalTerminalAction::Complete,
        )
        .unwrap());
        assert!(terminal_replay(
            Some((9, IncrementalTerminalAction::Complete)),
            8,
            IncrementalTerminalAction::Complete,
        )
        .is_err());
        assert!(terminal_replay(
            Some((9, IncrementalTerminalAction::Complete)),
            9,
            IncrementalTerminalAction::Cancel,
        )
        .is_err());
    }
}

fn callback_route(context: *mut c_void) -> Option<&'static IncrementalCallbackRoute> {
    if context.is_null() {
        None
    } else {
        Some(unsafe { &*context.cast::<IncrementalCallbackRoute>() })
    }
}

fn security(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::SECURITY, Some(message.into()))
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}
