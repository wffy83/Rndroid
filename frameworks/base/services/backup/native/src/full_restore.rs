// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Backup-owned full-stream feeder and tar restore engine.

use binder::ParcelFileDescriptor;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::io::{FromRawFd, IntoRawFd};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;

use crate::native_backup::metadata::{
    BackupDestination, BackupEligibilityRules, BackupSignatureDigest, PackageRestoreMetadata,
    RestoreEligibility,
};
use crate::native_backup::transport::IBackupTransportNativeClient;
use crate::native_backup::unified_restore::{
    BackupAgentRestoreCallback, BackupAgentRestoreRequest, BackupAgentRestoreTerminal,
    BackupFullStreamRestoreRuntime, BackupHandlerScheduler,
};

const NO_MORE_DATA: i32 = -1;
const TAR_BLOCK: usize = 512;
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const MAX_METADATA_BYTES: u64 = 64 * 1024;
const MAX_PAX_BYTES: u64 = 32 * 1024;
const WIDGET_METADATA_TOKEN: i32 = 0x01ffed01;

fn lock<'a, T>(mutex: &'a Mutex<T>, what: &str) -> Result<MutexGuard<'a, T>, String> {
    mutex
        .lock()
        .map_err(|_| format!("Native Backup full restore {what} lock poisoned"))
}

/// UStar entry kind supported by Android's app-data restore protocol.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FullRestoreFileType {
    /// Regular file whose exact payload is streamed to the restore owner.
    File,
    /// Directory entry; its payload size is normalized to zero.
    Directory,
}

/// Validated semantic metadata for one full-restore archive entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FullRestoreFileMetadata {
    /// Package parsed from the `apps/<package>/...` semantic path.
    pub package_name: String,
    /// Android full-backup domain token, such as `r`, `f`, `db`, or `obb`.
    pub domain: String,
    /// Canonical relative path inside the selected application domain.
    pub path: String,
    /// Exact unpadded payload byte count reported by the tar/PAX header.
    pub size: u64,
    /// Archived Unix permission mode forwarded to the restore owner.
    pub mode: u64,
    /// Archived modification time in Unix seconds.
    pub modified_time_seconds: u64,
    /// Regular-file or directory restore operation.
    pub file_type: FullRestoreFileType,
}

/// Exactly-once terminal result for one asynchronous app-agent or OBB file restore.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FullRestoreFileTerminal {
    /// Whether the selected app-agent or OBB owner consumed and applied the complete file.
    pub success: bool,
    /// Whether Backup's operation timeout produced the failure.
    pub timed_out: bool,
}

/// One-shot completion invoked after the restore owner releases its descriptor and operation token.
pub type FullRestoreFileCallback = Box<dyn FnOnce(FullRestoreFileTerminal) + Send + 'static>;

/// Narrow AMS/app-agent surface behind Backup's full restore engine. Backup retains tar parsing,
/// policy, pipe ownership, timeouts' terminal callbacks and transport abort ordering.
pub trait BackupFullRestoreAgentEffects: Send + Sync + 'static {
    /// Reports whether AMS agent binding, app-data cleanup, and timeout ownership are ready.
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    /// Clears app data once before the first restored file when API-34 policy requires it.
    fn clear_application_data_before_restore(
        &self,
        request: &BackupAgentRestoreRequest,
    ) -> Result<(), String>;

    /// Starts one agent-routed file operation and transfers the readable pipe on success.
    ///
    /// `Ok` guarantees exactly one terminal callback; `Err` is permitted only before ownership of
    /// the descriptor or operation token transfers.
    fn start_restore_file(
        &self,
        request: &BackupAgentRestoreRequest,
        metadata: FullRestoreFileMetadata,
        input: ParcelFileDescriptor,
        terminal: FullRestoreFileCallback,
    ) -> Result<(), String>;

    /// Binds or reuses the target app's restore agent before an OBB entry is delegated.
    ///
    /// API 34 launches the package's restore process before handing the OBB payload to
    /// `IObbBackupService`; `Ok` therefore also requires a later [`Self::finish_restore`] call,
    /// but does not transfer the OBB descriptor to the app agent.
    fn prepare_restore_for_obb(&self, request: &BackupAgentRestoreRequest) -> Result<(), String>;

    /// Issues the agent's restore-finished handshake after the final successful archive entry.
    fn finish_restore(&self, request: &BackupAgentRestoreRequest) -> Result<(), String>;

    /// Clears potentially incoherent app data after an agent or archive failure.
    fn clear_application_data_after_restore_failure(
        &self,
        request: &BackupAgentRestoreRequest,
    ) -> Result<(), String>;

    /// Cancels the exact operation token and closes agent-side resources during timeout/user stop.
    fn cancel_operation(&self, user_id: i32, operation_id: u64) -> Result<(), String>;

    /// Tears down all bound restore agents and pending operations for a stopping user.
    fn stop_user(&self, user_id: i32) -> Result<(), String>;
}

/// Shared-storage/OBB owner endpoint used for `FullBackup.OBB_TREE_TOKEN` entries.
///
/// This is intentionally independent from the application-agent endpoint: API 34 routes OBB
/// bytes through `FullBackupObbConnection`/`IObbBackupService` while Backup retains the operation
/// token, timeout, cancellation, pipe-close, and terminal-wait ordering.
pub trait BackupFullRestoreObbEffects: Send + Sync + 'static {
    /// Reports whether the system-user OBB service can restore data for the target Android user.
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    /// Starts one OBB restore and transfers the readable pipe to the shared-storage owner.
    ///
    /// The request supplies the target package, user, and operation token; metadata supplies the
    /// exact archive size, type, mode, modification time, and canonical OBB-relative path. `Ok`
    /// transfers descriptor ownership and guarantees exactly one terminal callback after success,
    /// error, timeout, cancellation, or Binder death. `Err` must occur before either ownership
    /// transfer. The implementation must preserve system identity for the privileged service bind
    /// and must never substitute app-agent delivery when the OBB authority is unavailable.
    fn start_restore_obb(
        &self,
        request: &BackupAgentRestoreRequest,
        metadata: FullRestoreFileMetadata,
        input: ParcelFileDescriptor,
        terminal: FullRestoreFileCallback,
    ) -> Result<(), String>;

    /// Cancels the matching OBB operation without completing a different token.
    fn cancel_operation(&self, user_id: i32, operation_id: u64) -> Result<(), String>;

    /// Releases the user's OBB connection and all owner-side restore resources.
    fn stop_user(&self, user_id: i32) -> Result<(), String>;
}

/// Narrow AppWidget owner endpoint used only after an agent's restore-finished callback.
pub trait BackupRestoreWidgetEffects: Send + Sync + 'static {
    /// Reports whether the AppWidget restore endpoint is live for this user.
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    /// Applies the package-scoped metadata blob only after successful agent restore-finished.
    fn restore_widget_data(
        &self,
        user_id: i32,
        package_name: &str,
        widget_data: &[u8],
    ) -> Result<(), String>;
}

/// Live Backup Settings.Secure policy; the Package facts contract does not copy this state.
pub trait BackupFullRestorePolicyFactsSource: Send + Sync + 'static {
    /// Reports whether this user's live full-restore Settings policy can be queried.
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    /// Reads `PACKAGES_TO_CLEAR_DATA_BEFORE_FULL_RESTORE` for this package at operation time.
    fn force_clear_data_on_full_restore(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<bool, String>;
}

#[derive(Default)]
struct FullRestoreState {
    active: BTreeMap<(i32, u64), ActiveFullRestore>,
}

struct ActiveFullRestore {
    cancelled: Arc<Mutex<bool>>,
    transport: Arc<dyn IBackupTransportNativeClient>,
}

/// Backup-owned StreamFeeder/full-tar runtime for asynchronous unified restore.
pub struct NativeFullStreamRestoreRuntime {
    eligibility: Arc<BackupEligibilityRules>,
    digest: Arc<dyn BackupSignatureDigest>,
    agents: Arc<dyn BackupFullRestoreAgentEffects>,
    obb: Arc<dyn BackupFullRestoreObbEffects>,
    widgets: Arc<dyn BackupRestoreWidgetEffects>,
    policy: Arc<dyn BackupFullRestorePolicyFactsSource>,
    scheduler: Arc<dyn BackupHandlerScheduler>,
    state: Arc<Mutex<FullRestoreState>>,
}

struct FullRestoreRunInput {
    eligibility: Arc<BackupEligibilityRules>,
    digest: Arc<dyn BackupSignatureDigest>,
    agents: Arc<dyn BackupFullRestoreAgentEffects>,
    obb: Arc<dyn BackupFullRestoreObbEffects>,
    widgets: Arc<dyn BackupRestoreWidgetEffects>,
    policy: Arc<dyn BackupFullRestorePolicyFactsSource>,
    request: BackupAgentRestoreRequest,
    transport: Arc<dyn IBackupTransportNativeClient>,
    cancelled: Arc<Mutex<bool>>,
}

impl NativeFullStreamRestoreRuntime {
    /// Creates an unpublished runtime from mandatory policy, agent, OBB, widget, and Handler
    /// owners.
    pub fn new(
        eligibility: Arc<BackupEligibilityRules>,
        digest: Arc<dyn BackupSignatureDigest>,
        agents: Arc<dyn BackupFullRestoreAgentEffects>,
        obb: Arc<dyn BackupFullRestoreObbEffects>,
        widgets: Arc<dyn BackupRestoreWidgetEffects>,
        policy: Arc<dyn BackupFullRestorePolicyFactsSource>,
        scheduler: Arc<dyn BackupHandlerScheduler>,
    ) -> Self {
        Self {
            eligibility,
            digest,
            agents,
            obb,
            widgets,
            policy,
            scheduler,
            state: Arc::new(Mutex::new(FullRestoreState::default())),
        }
    }

    fn run(input: FullRestoreRunInput) -> BackupAgentRestoreTerminal {
        let FullRestoreRunInput {
            eligibility,
            digest,
            agents,
            obb,
            widgets,
            policy,
            request,
            transport,
            cancelled,
        } = input;
        let mut engine = FullRestoreEngine {
            eligibility,
            digest,
            agents,
            obb,
            widgets,
            policy,
            request,
            transport,
            cancelled,
            did_launch: false,
            widget_data: None,
            manifest_eligible: false,
            data_cleared: false,
            read_only_parent: None,
            force_clear_data: false,
        };
        match engine.restore() {
            Ok(()) => BackupAgentRestoreTerminal {
                did_launch: engine.did_launch,
                success: true,
                timed_out: false,
                transport_failed: false,
                failure_cleanup_complete: true,
            },
            Err(failure) => {
                let _ = engine.transport.abort_full_restore();
                let cleanup_complete = if engine.did_launch || engine.data_cleared {
                    engine
                        .agents
                        .clear_application_data_after_restore_failure(&engine.request)
                        .is_ok()
                } else {
                    true
                };
                BackupAgentRestoreTerminal {
                    did_launch: engine.did_launch,
                    success: false,
                    timed_out: failure.timed_out,
                    transport_failed: failure.transport_failed,
                    failure_cleanup_complete: cleanup_complete,
                }
            }
        }
    }
}

impl BackupFullStreamRestoreRuntime for NativeFullStreamRestoreRuntime {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
        Ok(self.agents.is_user_ready(user_id)?
            && self.obb.is_user_ready(user_id)?
            && self.widgets.is_user_ready(user_id)?
            && self.policy.is_user_ready(user_id)?)
    }

    fn start_full_stream_restore(
        &self,
        request: BackupAgentRestoreRequest,
        transport: Arc<dyn IBackupTransportNativeClient>,
        terminal: BackupAgentRestoreCallback,
    ) -> Result<(), String> {
        let key = (request.user_id, request.operation_id);
        let cancelled = Arc::new(Mutex::new(false));
        {
            let mut state = lock(&self.state, "state")?;
            if state.active.contains_key(&key) {
                return Err(format!(
                    "Backup full restore operation {} started twice",
                    request.operation_id
                ));
            }
            state.active.insert(
                key,
                ActiveFullRestore {
                    cancelled: Arc::clone(&cancelled),
                    transport: Arc::clone(&transport),
                },
            );
        }
        let eligibility = Arc::clone(&self.eligibility);
        let digest = Arc::clone(&self.digest);
        let agents = Arc::clone(&self.agents);
        let obb = Arc::clone(&self.obb);
        let widgets = Arc::clone(&self.widgets);
        let policy = Arc::clone(&self.policy);
        let scheduler = Arc::clone(&self.scheduler);
        let state = Arc::clone(&self.state);
        let user_id = request.user_id;
        let operation_id = request.operation_id;
        let spawn_result = thread::Builder::new()
            .name("unified-stream-feeder".to_owned())
            .spawn(move || {
                let report = Self::run(FullRestoreRunInput {
                    eligibility,
                    digest,
                    agents,
                    obb,
                    widgets,
                    policy,
                    request,
                    transport,
                    cancelled,
                });
                if let Ok(mut state) = state.lock() {
                    state.active.remove(&(user_id, operation_id));
                }
                let _ = scheduler.post(user_id, Box::new(move || terminal(report)));
            })
            .map_err(|error| format!("start Backup unified stream feeder: {error}"));
        if let Err(error) = spawn_result {
            lock(&self.state, "state")?.active.remove(&key);
            return Err(error);
        }
        Ok(())
    }

    fn stop_user(&self, user_id: i32) -> Result<(), String> {
        let operations = {
            let mut state = lock(&self.state, "state")?;
            let keys = state
                .active
                .keys()
                .filter(|(owner_user, _)| *owner_user == user_id)
                .copied()
                .collect::<Vec<_>>();
            keys.into_iter()
                .filter_map(|key| state.active.remove(&key).map(|active| (key, active)))
                .collect::<Vec<_>>()
        };
        for ((_, operation_id), active) in operations {
            if let Ok(mut value) = active.cancelled.lock() {
                *value = true;
            }
            let _ = active.transport.abort_full_restore();
            let _ = self.agents.cancel_operation(user_id, operation_id);
            let _ = self.obb.cancel_operation(user_id, operation_id);
        }
        let agent_result = self.agents.stop_user(user_id);
        let obb_result = self.obb.stop_user(user_id);
        agent_result?;
        obb_result
    }
}

struct RestoreFailure {
    timed_out: bool,
    transport_failed: bool,
    _message: String,
}

impl From<String> for RestoreFailure {
    fn from(message: String) -> Self {
        Self {
            timed_out: false,
            transport_failed: true,
            _message: message,
        }
    }
}

impl RestoreFailure {
    fn agent(message: String) -> Self {
        Self {
            timed_out: false,
            transport_failed: false,
            _message: message,
        }
    }
}

struct FullRestoreEngine {
    eligibility: Arc<BackupEligibilityRules>,
    digest: Arc<dyn BackupSignatureDigest>,
    agents: Arc<dyn BackupFullRestoreAgentEffects>,
    obb: Arc<dyn BackupFullRestoreObbEffects>,
    widgets: Arc<dyn BackupRestoreWidgetEffects>,
    policy: Arc<dyn BackupFullRestorePolicyFactsSource>,
    request: BackupAgentRestoreRequest,
    transport: Arc<dyn IBackupTransportNativeClient>,
    cancelled: Arc<Mutex<bool>>,
    did_launch: bool,
    widget_data: Option<Vec<u8>>,
    manifest_eligible: bool,
    data_cleared: bool,
    read_only_parent: Option<(String, String)>,
    force_clear_data: bool,
}

impl FullRestoreEngine {
    fn restore(&mut self) -> Result<(), RestoreFailure> {
        self.force_clear_data = self
            .policy
            .force_clear_data_on_full_restore(
                self.request.user_id,
                &self.request.package.package_name,
            )
            .map_err(RestoreFailure::agent)?;
        let mut stream =
            TransportChunkReader::new(Arc::clone(&self.transport)).map_err(RestoreFailure::from)?;
        while let Some(header) = read_tar_header(&mut stream).map_err(RestoreFailure::from)? {
            self.check_cancelled()?;
            if header.package_name != self.request.package.package_name {
                return Err(format!(
                    "full restore expected {} but archive contained {}",
                    self.request.package.package_name, header.package_name
                )
                .into());
            }
            if header.path == "_manifest" {
                let bytes = read_bounded_entry(&mut stream, header.size, MAX_MANIFEST_BYTES)
                    .map_err(RestoreFailure::from)?;
                self.apply_manifest(&header.package_name, &bytes)?;
                skip_tar_padding(&mut stream, header.size).map_err(RestoreFailure::from)?;
                continue;
            }
            if header.path == "_meta" {
                let bytes = read_bounded_entry(&mut stream, header.size, MAX_METADATA_BYTES)
                    .map_err(RestoreFailure::from)?;
                self.widget_data = parse_widget_metadata(&header.package_name, &bytes)
                    .map_err(RestoreFailure::from)?;
                skip_tar_padding(&mut stream, header.size).map_err(RestoreFailure::from)?;
                continue;
            }

            let should_restore = self.manifest_eligible
                && header.domain != "a"
                && is_restorable_file(
                    self.request.backup_destination,
                    &header.domain,
                    &header.path,
                )
                && self.update_read_only_parent(&header);
            if should_restore {
                self.restore_file(&mut stream, &header)?;
            } else {
                discard_exact(&mut stream, header.size).map_err(RestoreFailure::from)?;
            }
            skip_tar_padding(&mut stream, header.size).map_err(RestoreFailure::from)?;
        }

        if self.did_launch {
            self.agents
                .finish_restore(&self.request)
                .map_err(RestoreFailure::agent)?;
        }
        if let Some(widget_data) = self.widget_data.as_ref() {
            self.widgets
                .restore_widget_data(
                    self.request.user_id,
                    &self.request.package.package_name,
                    widget_data,
                )
                .map_err(RestoreFailure::agent)?;
        }
        Ok(())
    }

    fn apply_manifest(&mut self, package_name: &str, bytes: &[u8]) -> Result<(), RestoreFailure> {
        let manifest = match parse_manifest(package_name, bytes) {
            Ok(manifest) => manifest,
            Err(_) => {
                // API 34's TarBackupReader returns no signatures for a malformed manifest and the
                // package policy becomes IGNORE; it does not authorize any file restore.
                self.manifest_eligible = false;
                return Ok(());
            }
        };
        let signer_sha256 = manifest
            .signatures
            .iter()
            .map(|signature| self.digest.sha256(signature))
            .collect::<Result<Vec<_>, _>>()
            .map_err(RestoreFailure::from)?;
        let metadata = PackageRestoreMetadata {
            version_code: manifest.version_code,
            signer_sha256,
        };
        self.manifest_eligible = self
            .eligibility
            .evaluate(
                self.request.backup_destination,
                false,
                self.request.user_id,
                package_name,
                &metadata,
            )
            .map_err(RestoreFailure::from)?
            == RestoreEligibility::Eligible;
        Ok(())
    }

    fn restore_file<R: Read>(
        &mut self,
        stream: &mut R,
        header: &TarEntry,
    ) -> Result<(), RestoreFailure> {
        if !self.data_cleared
            && (self.request.package.backup_agent_name.is_none() || self.force_clear_data)
        {
            self.agents
                .clear_application_data_before_restore(&self.request)
                .map_err(RestoreFailure::agent)?;
            self.data_cleared = true;
        }
        let (owner_read, mut backup_write) = UnixStream::pair().map_err(|error| {
            RestoreFailure::from(format!("create full restore owner pipe: {error}"))
        })?;
        let read_file = unsafe { File::from_raw_fd(owner_read.into_raw_fd()) };
        let completion = Arc::new((Mutex::new(None), Condvar::new()));
        let callback_completion = Arc::clone(&completion);
        let metadata = FullRestoreFileMetadata {
            package_name: header.package_name.clone(),
            domain: header.domain.clone(),
            path: header.path.clone(),
            size: header.size,
            mode: header.mode,
            modified_time_seconds: header.modified_time_seconds,
            file_type: header.file_type,
        };
        let terminal_callback = Box::new(move |terminal| {
            let (state, wake) = &*callback_completion;
            if let Ok(mut state) = state.lock() {
                *state = Some(terminal);
                wake.notify_one();
            }
        });
        let is_obb = header.domain == "obb";
        if is_obb {
            self.agents
                .prepare_restore_for_obb(&self.request)
                .map_err(RestoreFailure::agent)?;
            self.did_launch = true;
            self.obb
                .start_restore_obb(
                    &self.request,
                    metadata,
                    ParcelFileDescriptor::new(read_file),
                    terminal_callback,
                )
                .map_err(RestoreFailure::agent)?;
        } else {
            self.agents
                .start_restore_file(
                    &self.request,
                    metadata,
                    ParcelFileDescriptor::new(read_file),
                    terminal_callback,
                )
                .map_err(RestoreFailure::agent)?;
            self.did_launch = true;
        }
        let copy_result = copy_restore_payload(stream, &mut backup_write, header.size);
        drop(backup_write);
        if copy_result.is_err() {
            if is_obb {
                let _ = self
                    .obb
                    .cancel_operation(self.request.user_id, self.request.operation_id);
            } else {
                let _ = self
                    .agents
                    .cancel_operation(self.request.user_id, self.request.operation_id);
            }
        }
        let (state, wake) = &*completion;
        let mut state = lock(state, "file completion").map_err(RestoreFailure::from)?;
        while state.is_none() {
            state = wake.wait(state).map_err(|_| {
                RestoreFailure::from("full restore completion lock poisoned".to_owned())
            })?;
        }
        let terminal = state
            .take()
            .ok_or_else(|| RestoreFailure::agent("full restore terminal disappeared".to_owned()))?;
        copy_result?;
        if !terminal.success {
            return Err(RestoreFailure {
                timed_out: terminal.timed_out,
                transport_failed: false,
                _message: if is_obb {
                    "full restore OBB owner rejected file".to_owned()
                } else {
                    "full restore agent rejected file".to_owned()
                },
            });
        }
        Ok(())
    }

    fn update_read_only_parent(&mut self, entry: &TarEntry) -> bool {
        if let Some((domain, parent)) = self.read_only_parent.as_ref() {
            if domain == &entry.domain && entry.path.starts_with(&format!("{parent}/")) {
                return false;
            }
        }
        self.read_only_parent = None;
        if entry.file_type == FullRestoreFileType::Directory && entry.mode & 0o200 == 0 {
            self.read_only_parent = Some((entry.domain.clone(), entry.path.clone()));
            return false;
        }
        true
    }

    fn check_cancelled(&self) -> Result<(), RestoreFailure> {
        if *lock(&self.cancelled, "cancellation").map_err(RestoreFailure::from)? {
            return Err("full restore was cancelled".to_owned().into());
        }
        Ok(())
    }
}

struct TransportChunkReader {
    transport: Arc<dyn IBackupTransportNativeClient>,
    read: UnixStream,
    write: ParcelFileDescriptor,
    remaining: usize,
    eof: bool,
}

impl TransportChunkReader {
    fn new(transport: Arc<dyn IBackupTransportNativeClient>) -> Result<Self, String> {
        let (read, write) = UnixStream::pair()
            .map_err(|error| format!("create full restore transport pipe: {error}"))?;
        let write_file = unsafe { File::from_raw_fd(write.into_raw_fd()) };
        Ok(Self {
            transport,
            read,
            write: ParcelFileDescriptor::new(write_file),
            remaining: 0,
            eof: false,
        })
    }
}

impl Read for TransportChunkReader {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() || self.eof {
            return Ok(0);
        }
        if self.remaining == 0 {
            let result = self
                .transport
                .get_next_full_restore_data_chunk(&self.write)
                .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
            if result == NO_MORE_DATA {
                self.eof = true;
                return Ok(0);
            }
            if result <= 0 {
                return Err(io::Error::new(
                    io::ErrorKind::Other,
                    format!("Backup transport full restore chunk failed with {result}"),
                ));
            }
            self.remaining = usize::try_from(result)
                .map_err(|_| io::Error::new(io::ErrorKind::Other, "negative full restore chunk"))?;
        }
        let limit = output.len().min(self.remaining);
        let count = self.read.read(&mut output[..limit])?;
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Backup transport pipe closed inside a reported chunk",
            ));
        }
        self.remaining -= count;
        Ok(count)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct TarEntry {
    package_name: String,
    domain: String,
    path: String,
    size: u64,
    mode: u64,
    modified_time_seconds: u64,
    file_type: FullRestoreFileType,
}

fn read_tar_header<R: Read>(reader: &mut R) -> Result<Option<TarEntry>, String> {
    let mut block = [0_u8; TAR_BLOCK];
    let mut first = [0_u8; 1];
    let count = reader
        .read(&mut first)
        .map_err(|error| format!("read full restore tar header: {error}"))?;
    if count == 0 {
        return Ok(None);
    }
    block[0] = first[0];
    reader
        .read_exact(&mut block[1..])
        .map_err(|error| format!("truncated full restore tar header: {error}"))?;
    if block.iter().all(|byte| *byte == 0) {
        return Ok(None);
    }
    let mut path = tar_string(&block[345..500])?;
    let name = tar_string(&block[0..100])?;
    if !path.is_empty() && !name.is_empty() {
        path.push('/');
    }
    path.push_str(&name);
    let size = tar_number(&block[124..136])?;
    let mode = tar_number(&block[100..108])?;
    let modified_time_seconds = tar_number(&block[136..148])?;
    let file_type = block[156];
    if file_type == b'x' {
        let pax = read_bounded_entry(reader, size, MAX_PAX_BYTES)?;
        skip_tar_padding(reader, size)?;
        let values = parse_pax(&pax)?;
        let Some(mut next) = read_tar_header(reader)? else {
            return Err("full restore pax header had no following entry".to_owned());
        };
        if let Some(value) = values.get("path") {
            let (package_name, domain, relative_path) = parse_semantic_path(value)?;
            next.package_name = package_name;
            next.domain = domain;
            next.path = relative_path;
        }
        if let Some(value) = values.get("size") {
            next.size = value
                .parse::<u64>()
                .map_err(|_| "invalid full restore pax size".to_owned())?;
        }
        return Ok(Some(next));
    }
    let file_type = match file_type {
        0 | b'0' => FullRestoreFileType::File,
        b'5' => FullRestoreFileType::Directory,
        other => return Err(format!("unsupported full restore tar type {other}")),
    };
    let (package_name, domain, path) = parse_semantic_path(&path)?;
    Ok(Some(TarEntry {
        package_name,
        domain,
        path,
        size: if file_type == FullRestoreFileType::Directory {
            0
        } else {
            size
        },
        mode,
        modified_time_seconds,
        file_type,
    }))
}

fn parse_semantic_path(path: &str) -> Result<(String, String, String), String> {
    let semantic = path
        .strip_prefix("apps/")
        .ok_or_else(|| format!("unsupported full restore semantic path {path}"))?;
    let (package_name, remainder) = semantic
        .split_once('/')
        .ok_or_else(|| format!("invalid full restore app path {path}"))?;
    let (domain, path) = if matches!(remainder, "_manifest" | "_meta") {
        (String::new(), remainder.to_owned())
    } else {
        let (domain, path) = remainder
            .split_once('/')
            .ok_or_else(|| format!("invalid full restore file path {path}"))?;
        (domain.to_owned(), path.to_owned())
    };
    if package_name.is_empty() || path.contains("..") || path.contains("//") {
        return Err("non-canonical full restore path".to_owned());
    }
    Ok((package_name.to_owned(), domain, path))
}

fn tar_string(bytes: &[u8]) -> Result<String, String> {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    std::str::from_utf8(&bytes[..end])
        .map(str::to_owned)
        .map_err(|_| "full restore tar path is not UTF-8".to_owned())
}

fn tar_number(bytes: &[u8]) -> Result<u64, String> {
    if bytes.first().map_or(false, |byte| byte & 0x80 != 0) {
        let mut value = u64::from(bytes[0] & 0x7f);
        for byte in &bytes[1..] {
            value = value
                .checked_mul(256)
                .and_then(|value| value.checked_add(u64::from(*byte)))
                .ok_or_else(|| "full restore tar number overflow".to_owned())?;
        }
        return Ok(value);
    }
    let value = bytes
        .iter()
        .copied()
        .skip_while(|byte| matches!(byte, 0 | b' '))
        .take_while(|byte| matches!(byte, b'0'..=b'7'))
        .fold(0_u64, |value, byte| value * 8 + u64::from(byte - b'0'));
    Ok(value)
}

fn parse_pax(bytes: &[u8]) -> Result<BTreeMap<String, String>, String> {
    let mut result = BTreeMap::new();
    let mut offset = 0;
    while offset < bytes.len() {
        let space = bytes[offset..]
            .iter()
            .position(|byte| *byte == b' ')
            .map(|value| offset + value)
            .ok_or_else(|| "invalid full restore pax length".to_owned())?;
        let length = std::str::from_utf8(&bytes[offset..space])
            .map_err(|_| "invalid full restore pax length encoding".to_owned())?
            .parse::<usize>()
            .map_err(|_| "invalid full restore pax length".to_owned())?;
        let end = offset
            .checked_add(length)
            .filter(|end| *end <= bytes.len() && *end > space + 1)
            .ok_or_else(|| "invalid full restore pax record bounds".to_owned())?;
        let record = std::str::from_utf8(&bytes[space + 1..end - 1])
            .map_err(|_| "full restore pax record is not UTF-8".to_owned())?;
        let (key, value) = record
            .split_once('=')
            .ok_or_else(|| "invalid full restore pax declaration".to_owned())?;
        result.insert(key.to_owned(), value.to_owned());
        offset = end;
    }
    Ok(result)
}

struct FullRestoreManifest {
    version_code: u64,
    signatures: Vec<Vec<u8>>,
}

fn parse_manifest(package_name: &str, bytes: &[u8]) -> Result<FullRestoreManifest, String> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| "full restore manifest is not UTF-8".to_owned())?;
    let mut lines = text.lines();
    if lines.next() != Some("1") || lines.next() != Some(package_name) {
        return Err("full restore manifest version/package mismatch".to_owned());
    }
    let version_code = lines
        .next()
        .ok_or_else(|| "full restore manifest has no version".to_owned())?
        .parse::<u64>()
        .map_err(|_| "full restore manifest has invalid version".to_owned())?;
    lines
        .next()
        .ok_or_else(|| "full restore manifest has no platform version".to_owned())?
        .parse::<i32>()
        .map_err(|_| "full restore manifest has invalid platform version".to_owned())?;
    let _installer = lines
        .next()
        .ok_or_else(|| "full restore manifest has no installer".to_owned())?;
    let _has_apk = lines
        .next()
        .ok_or_else(|| "full restore manifest has no APK fact".to_owned())?;
    let count = lines
        .next()
        .ok_or_else(|| "full restore manifest has no signature count".to_owned())?
        .parse::<usize>()
        .map_err(|_| "full restore manifest has invalid signature count".to_owned())?;
    if count == 0 || count > 20 {
        return Err("full restore manifest signature count is invalid".to_owned());
    }
    let signatures = (0..count)
        .map(|_| {
            let encoded = lines
                .next()
                .ok_or_else(|| "full restore manifest signature is missing".to_owned())?;
            decode_hex(encoded)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(FullRestoreManifest {
        version_code,
        signatures,
    })
}

fn decode_hex(value: &str) -> Result<Vec<u8>, String> {
    if value.len() % 2 != 0 {
        return Err("full restore manifest signature has odd hex length".to_owned());
    }
    value
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let high = hex_nibble(pair[0])?;
            let low = hex_nibble(pair[1])?;
            Ok((high << 4) | low)
        })
        .collect()
}

fn hex_nibble(value: u8) -> Result<u8, String> {
    match value {
        b'0'..=b'9' => Ok(value - b'0'),
        b'a'..=b'f' => Ok(value - b'a' + 10),
        b'A'..=b'F' => Ok(value - b'A' + 10),
        _ => Err("full restore manifest signature is not hex".to_owned()),
    }
}

fn parse_widget_metadata(package_name: &str, bytes: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let first = bytes
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or_else(|| "full restore metadata has no version line".to_owned())?;
    let second = bytes[first + 1..]
        .iter()
        .position(|byte| *byte == b'\n')
        .map(|position| first + 1 + position)
        .ok_or_else(|| "full restore metadata has no package line".to_owned())?;
    if &bytes[..first] != b"1" || &bytes[first + 1..second] != package_name.as_bytes() {
        return Ok(None);
    }
    let mut offset = second + 1;
    while offset < bytes.len() {
        let header = bytes
            .get(offset..offset + 8)
            .ok_or_else(|| "full restore metadata blob is truncated".to_owned())?;
        let token = i32::from_be_bytes([header[0], header[1], header[2], header[3]]);
        let size = i32::from_be_bytes([header[4], header[5], header[6], header[7]]);
        let size = usize::try_from(size)
            .map_err(|_| "full restore metadata blob has negative size".to_owned())?;
        if size > MAX_METADATA_BYTES as usize {
            return Err("full restore metadata blob is too large".to_owned());
        }
        offset += 8;
        let data = bytes
            .get(offset..offset + size)
            .ok_or_else(|| "full restore metadata blob is truncated".to_owned())?;
        if token == WIDGET_METADATA_TOKEN {
            return Ok(Some(data.to_vec()));
        }
        offset += size;
    }
    Ok(None)
}

fn is_restorable_file(destination: BackupDestination, domain: &str, path: &str) -> bool {
    if path.contains("..") || path.contains("//") {
        return false;
    }
    destination == BackupDestination::DeviceTransfer
        || (domain != "c" && domain != "d_c" && !(domain == "r" && path.starts_with("no_backup/")))
}

fn read_bounded_entry<R: Read>(reader: &mut R, size: u64, maximum: u64) -> Result<Vec<u8>, String> {
    if size > maximum {
        return Err(format!("full restore entry size {size} exceeds {maximum}"));
    }
    let mut bytes = vec![
        0_u8;
        usize::try_from(size)
            .map_err(|_| "full restore entry is too large".to_owned())?
    ];
    reader
        .read_exact(&mut bytes)
        .map_err(|error| format!("truncated full restore entry: {error}"))?;
    Ok(bytes)
}

fn copy_restore_payload<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    mut size: u64,
) -> Result<(), RestoreFailure> {
    let mut buffer = [0_u8; 32 * 1024];
    while size != 0 {
        let amount = size.min(buffer.len() as u64) as usize;
        reader.read_exact(&mut buffer[..amount]).map_err(|error| {
            RestoreFailure::from(format!("truncated full restore file: {error}"))
        })?;
        writer.write_all(&buffer[..amount]).map_err(|error| {
            RestoreFailure::agent(format!("write full restore owner pipe: {error}"))
        })?;
        size -= amount as u64;
    }
    Ok(())
}

fn copy_exact<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    mut size: u64,
) -> Result<(), String> {
    let mut buffer = [0_u8; 32 * 1024];
    while size != 0 {
        let amount = size.min(buffer.len() as u64) as usize;
        reader
            .read_exact(&mut buffer[..amount])
            .map_err(|error| format!("truncated full restore file: {error}"))?;
        writer
            .write_all(&buffer[..amount])
            .map_err(|error| format!("write full restore agent pipe: {error}"))?;
        size -= amount as u64;
    }
    Ok(())
}

fn discard_exact<R: Read>(reader: &mut R, size: u64) -> Result<(), String> {
    copy_exact(reader, &mut io::sink(), size)
}

fn skip_tar_padding<R: Read>(reader: &mut R, size: u64) -> Result<(), String> {
    let padding = (TAR_BLOCK as u64 - size % TAR_BLOCK as u64) % TAR_BLOCK as u64;
    discard_exact(reader, padding)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_requires_matching_package_and_signatures() {
        let manifest = b"1\ncom.example.app\n7\n34\ninstaller\n0\n1\n0102\n";
        let parsed = parse_manifest("com.example.app", manifest).unwrap();
        assert_eq!(parsed.version_code, 7);
        assert_eq!(parsed.signatures, vec![vec![1, 2]]);
        assert!(parse_manifest("com.other", manifest).is_err());
    }

    #[test]
    fn cloud_restore_rejects_cache_and_no_backup_paths() {
        assert!(!is_restorable_file(BackupDestination::Cloud, "c", "entry"));
        assert!(!is_restorable_file(
            BackupDestination::Cloud,
            "r",
            "no_backup/entry"
        ));
        assert!(is_restorable_file(
            BackupDestination::DeviceTransfer,
            "c",
            "entry"
        ));
    }
}
