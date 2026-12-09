// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Android 14 SharedStorageBackup OBB authority.
//!
//! Backup owns archive parsing, operation deadlines and the full-restore state machine.  This
//! owner resolves no paths itself: Storage/Environment supplies an already-open primary app OBB
//! root for the requested user and package, and Package supplies the live package identity.  The
//! C++ adapter performs descriptor-relative traversal and I/O without following symlinks.

#[cfg(not(test))]
/// Backup-side explicit service connection and full-backup/full-restore effect adapters.
pub mod backup_adapter;
#[cfg(not(test))]
/// Generated AIDL service facade for the SharedStorageBackup OBB authority.
pub mod binder_service;

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::Write;
use std::os::unix::io::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const SYSTEM_UID: u32 = 1_000;
#[cfg(not(test))]
const ERROR_CAPACITY: usize = 512;
#[cfg(not(test))]
const TYPE_FILE: i32 = 1;
#[cfg(not(test))]
const TYPE_DIRECTORY: i32 = 2;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Binder identity captured before the service clears calling identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObbCallerIdentity {
    /// Binder calling UID captured before any identity-clearing operation.
    pub uid: u32,
    /// Binder calling PID captured in the same transaction as [`Self::uid`].
    pub pid: i32,
}

/// Live permission query.  The implementation must query Permission for the captured UID/PID and
/// must not accept a cached package declaration as proof of a granted permission.
pub trait ObbCallerPermissionSource: Send + Sync + 'static {
    /// Queries the live Permission authority for `CONFIRM_FULL_BACKUP` on `caller`.
    fn has_confirm_full_backup(&self, caller: ObbCallerIdentity) -> Result<bool, String>;
}

/// Package-owned facts used only to bind a package name to its current per-user UID.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObbPackageFacts {
    /// Android user for which Package resolved the application.
    pub user_id: i32,
    /// Exact installed package name that owns the OBB directory.
    pub package_name: String,
    /// Current per-user application UID supplied by Package.
    pub uid: u32,
    /// Whether Package currently considers this application installed for the user.
    pub installed: bool,
}

/// Live Package-authority lookup used to prevent a package name from selecting another UID's OBBs.
pub trait ObbPackageFactsSource: Send + Sync + 'static {
    /// Resolves current per-user facts, returning `None` when the package is not installed.
    fn package_facts(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<Option<ObbPackageFacts>, String>;
}

/// Access requested from Storage's Environment/app-specific directory authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObbRootAccess {
    /// Open an existing root for descriptor-relative full-backup reads.
    BackupRead,
    /// Open or prepare a root for descriptor-relative full-restore writes.
    RestoreWrite,
}

/// One open primary `Android/obb/<package>` root.
///
/// Storage must derive this root from its live API-34 volume list using `FLAG_FOR_WRITE`, select
/// index zero, canonicalize it, reject every symlink component, open it with directory and
/// no-follow semantics, and retain mount/user lifecycle ownership.  `directory` is transferred to
/// this operation; no absolute media path is exposed or reconstructed here.
pub struct OpenObbRoot {
    /// User whose live primary shared-storage view produced this descriptor.
    pub user_id: i32,
    /// Package whose `Android/obb/<package>` directory this descriptor names.
    pub package_name: String,
    /// Package UID used by Storage when preparing and opening the app-specific directory.
    pub package_uid: u32,
    /// Nonzero mount generation used to reject success after unmount or volume replacement.
    pub storage_generation: u64,
    /// Owned, canonical directory FD; consumers traverse only relative to this descriptor.
    pub directory: File,
}

/// Storage/Environment owner contract.  `Ok(None)` is permitted only for a genuinely absent OBB
/// root during backup; restore must either return an open writable root or a failure.
pub trait ObbStorageRootSource: Send + Sync + 'static {
    /// Reports live user/storage readiness without manufacturing a root path.
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;

    /// Returns an owned canonical OBB root FD for the exact user, package, UID, and access mode.
    fn open_primary_app_obb_root(
        &self,
        user_id: i32,
        package_name: &str,
        package_uid: u32,
        access: ObbRootAccess,
    ) -> Result<Option<OpenObbRoot>, String>;

    /// Confirms that the generation used by an operation is still mounted at terminal time.
    fn is_generation_mounted(&self, user_id: i32, storage_generation: u64) -> Result<bool, String>;
}

/// Lifecycle-owned bound for synchronously draining cancelled Binder workers during user stop.
/// This is supplied by the existing user/service lifecycle owner rather than invented locally.
pub trait ObbLifecycleDeadlineSource: Send + Sync + 'static {
    /// Supplies the existing lifecycle owner's bounded user-stop worker-drain timeout.
    fn user_stop_drain_timeout(&self, user_id: i32) -> Result<Duration, String>;
}

/// API-34 full-restore entry type accepted in the OBB domain.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObbFileType {
    /// Regular file with exactly `size` payload bytes.
    File,
    /// Directory entry, which must carry a zero-length payload.
    Directory,
}

/// Validated owner request for one `apps/<package>/obb/<path>` restore entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObbRestoreRequest {
    /// Nonzero Backup operation token, scoped together with [`Self::user_id`].
    pub operation_id: u64,
    /// Target Android user.
    pub user_id: i32,
    /// Installed package that owns the destination OBB root.
    pub package_name: String,
    /// Canonical slash-separated path relative to the package OBB root.
    pub path: String,
    /// Exact unpadded payload size from the Backup tar header.
    pub size: u64,
    /// Regular-file or zero-length directory semantics.
    pub file_type: ObbFileType,
    /// Archived mode is validated and retained for the Backup contract.  API 34 OBB restore calls
    /// `FullBackup.restoreFile(..., -1, ...)`, so it deliberately does not chmod shared storage.
    pub mode: u64,
    /// Archived Unix mtime is likewise retained but deliberately not applied when mode is -1.
    pub modified_time_seconds: u64,
}

/// Validated owner request for one package's complete OBB full-backup stream.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObbBackupRequest {
    /// Nonzero Backup operation token, scoped together with [`Self::user_id`].
    pub operation_id: u64,
    /// Android user whose primary app-specific OBB root is backed up.
    pub user_id: i32,
    /// Installed package encoded into the `apps/<package>/obb` tar domain.
    pub package_name: String,
}

/// Exactly-once terminal result for an accepted OBB backup or restore operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObbTerminalStatus {
    /// All bytes were committed or emitted and the storage generation remained mounted.
    Success,
    /// Request metadata, path, type, token, or cancellation reason was invalid.
    InvalidRequest,
    /// The Binder caller was not UID 1000 with live `CONFIRM_FULL_BACKUP` permission.
    PermissionDenied,
    /// The target package was absent, disabled, removed, or did not match its per-user UID.
    PackageUnavailable,
    /// The primary OBB root or its captured mount generation was unavailable.
    StorageUnavailable,
    /// A stream, tar, filesystem, durability, or other ordinary I/O operation failed.
    IoFailure,
    /// Backup explicitly cancelled this exact user/token operation.
    Cancelled,
    /// Backup's existing operation deadline cancelled this exact user/token operation.
    TimedOut,
    /// The callback or bound service Binder died before completion.
    BinderDied,
    /// User lifecycle cancellation interrupted and drained the operation.
    UserStopped,
}

impl ObbTerminalStatus {
    /// Returns whether this terminal represents committed success.
    pub fn is_success(self) -> bool {
        self == Self::Success
    }

    /// Returns whether Backup's operation timeout produced this terminal.
    pub fn timed_out(self) -> bool {
        self == Self::TimedOut
    }
}

/// Exactly-once terminal consumed by either the generated Binder callback or Backup's local
/// `FullRestoreFileCallback` adapter.
pub type ObbTerminalCallback = Box<dyn FnOnce(ObbTerminalStatus) + Send + 'static>;

/// Bridges callback-Binder death across the small interval before an oneway request is inserted in
/// the active-operation map.  The death recipient first marks this latch and then calls
/// [`NativeObbAuthority::callback_binder_died`]; either ordering relative to `claim` is observed.
#[derive(Default)]
pub struct ObbSubmissionCancellation {
    callback_binder_died: AtomicBool,
}

impl ObbSubmissionCancellation {
    /// Records callback Binder death with release ordering before or during operation insertion.
    pub fn mark_callback_binder_died(&self) {
        self.callback_binder_died.store(true, Ordering::Release);
    }

    fn callback_binder_died(&self) -> bool {
        self.callback_binder_died.load(Ordering::Acquire)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct OperationKey {
    user_id: i32,
    operation_id: u64,
}

struct OperationControl {
    package_name: String,
    storage_generation: u64,
    cancel_write: Mutex<UnixStream>,
    cancellation: Mutex<Option<ObbTerminalStatus>>,
    terminal: Mutex<Option<ObbTerminalCallback>>,
}

impl OperationControl {
    fn signal_cancel(&self, status: ObbTerminalStatus) {
        let should_signal = {
            let mut cancellation = lock_unpoisoned(&self.cancellation);
            if cancellation.is_none() {
                *cancellation = Some(status);
                true
            } else {
                false
            }
        };
        if should_signal {
            // The peer is polled by the descriptor-relative adapter.  Ignore EPIPE: it means the
            // worker already left its cancellation poll and will finish through the same gate.
            let _ = lock_unpoisoned(&self.cancel_write).write_all(&[1]);
        }
    }

    fn cancellation(&self) -> Option<ObbTerminalStatus> {
        *lock_unpoisoned(&self.cancellation)
    }

    fn complete(&self, status: ObbTerminalStatus) {
        let callback = lock_unpoisoned(&self.terminal).take();
        if let Some(callback) = callback {
            callback(status);
        }
    }
}

#[derive(Default)]
struct AuthorityState {
    operations: BTreeMap<OperationKey, Arc<OperationControl>>,
    stopping_users: BTreeMap<i32, u64>,
    next_stop_generation: u64,
}

/// Failure returned before acceptance or while establishing an authority-owned operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ObbAuthorityError {
    /// Request metadata violated the typed OBB contract.
    InvalidRequest(String),
    /// Captured Binder identity or live permission check rejected the caller.
    PermissionDenied,
    /// Package facts were absent or did not match the requested user/package owner.
    PackageUnavailable(String),
    /// Storage could not provide or retain the required primary OBB root generation.
    StorageUnavailable(String),
    /// The same `(user_id, operation_id)` token is already active.
    DuplicateOperation,
    /// Permission, cancellation-pipe, or user lifecycle coordination failed.
    Lifecycle(String),
}

impl ObbAuthorityError {
    /// Converts an authority rejection into the terminal status observed over Native OBB AIDL.
    pub fn terminal_status(&self) -> ObbTerminalStatus {
        match self {
            Self::InvalidRequest(_) | Self::DuplicateOperation => ObbTerminalStatus::InvalidRequest,
            Self::PermissionDenied => ObbTerminalStatus::PermissionDenied,
            Self::PackageUnavailable(_) => ObbTerminalStatus::PackageUnavailable,
            Self::StorageUnavailable(_) | Self::Lifecycle(_) => {
                ObbTerminalStatus::StorageUnavailable
            }
        }
    }
}

impl fmt::Display for ObbAuthorityError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRequest(message) => formatter.write_str(message),
            Self::PermissionDenied => formatter.write_str("OBB caller is not system Backup"),
            Self::PackageUnavailable(message) => formatter.write_str(message),
            Self::StorageUnavailable(message) => formatter.write_str(message),
            Self::DuplicateOperation => {
                formatter.write_str("OBB operation token is already active")
            }
            Self::Lifecycle(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ObbAuthorityError {}

/// Descriptor/tar backend result translated into an exactly-once owner terminal.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ObbIoError {
    /// The cancellation FD became readable before the operation committed.
    Cancelled,
    /// The backend rejected malformed path, type, descriptor, or tar metadata.
    InvalidInput(String),
    /// Restore input ended before the exact declared payload size was consumed.
    InputTruncated,
    /// The captured root or backing volume became unavailable during I/O.
    StorageUnavailable(String),
    /// An ordinary filesystem, stream, tar-framing, or durability operation failed.
    Io(String),
}

/// Descriptor-only filesystem/tar adapter.  Implementations borrow every descriptor and close
/// none of them.  Rust retains FD ownership until the terminal gate fires.
pub trait ObbIoBackend: Send + Sync + 'static {
    /// Writes the API-34 four-byte zero chunk marking an empty or failed backup stream's EOD.
    fn finish_empty_backup(&self, output: RawFd, cancel: RawFd) -> Result<(), ObbIoError>;

    /// Emits regular files below `root` as chunked UStar/PAX `apps/<package>/obb/...` entries.
    fn backup_tree(
        &self,
        root: RawFd,
        output: RawFd,
        package_name: &str,
        cancel: RawFd,
    ) -> Result<(), ObbIoError>;

    /// Consumes exactly `size` restore bytes when no writable root exists, preserving tar alignment.
    fn discard_restore_payload(
        &self,
        input: RawFd,
        size: u64,
        cancel: RawFd,
    ) -> Result<(), ObbIoError>;

    /// Restores one entry relative to `root` with no-follow traversal and partial-file cleanup.
    fn restore_file(
        &self,
        root: RawFd,
        input: RawFd,
        request: &ObbRestoreRequest,
        cancel: RawFd,
    ) -> Result<(), ObbIoError>;
}

/// The single SharedStorageBackup OBB authority.  It creates no daemon, event loop, executor or
/// worker thread; generated oneway Binder dispatch supplies the same remote blocking execution
/// position as API 34's `IObbBackupService.Stub`.
pub struct NativeObbAuthority {
    permissions: Arc<dyn ObbCallerPermissionSource>,
    packages: Arc<dyn ObbPackageFactsSource>,
    storage: Arc<dyn ObbStorageRootSource>,
    lifecycle_deadlines: Arc<dyn ObbLifecycleDeadlineSource>,
    io: Arc<dyn ObbIoBackend>,
    state: Mutex<AuthorityState>,
    quiescent: Condvar,
}

impl NativeObbAuthority {
    /// Constructs the OBB authority from mandatory live Permission, Package, Storage, lifecycle,
    /// and descriptor-I/O owners; no default or success-only dependency is substituted.
    pub fn new(
        permissions: Arc<dyn ObbCallerPermissionSource>,
        packages: Arc<dyn ObbPackageFactsSource>,
        storage: Arc<dyn ObbStorageRootSource>,
        lifecycle_deadlines: Arc<dyn ObbLifecycleDeadlineSource>,
        io: Arc<dyn ObbIoBackend>,
    ) -> Self {
        Self {
            permissions,
            packages,
            storage,
            lifecycle_deadlines,
            io,
            state: Mutex::new(AuthorityState::default()),
            quiescent: Condvar::new(),
        }
    }

    /// Reports readiness only while the user is not stopping and Storage reports a live volume.
    pub fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
        if user_id < 0
            || lock_unpoisoned(&self.state)
                .stopping_users
                .contains_key(&user_id)
        {
            return Ok(false);
        }
        self.storage.is_user_ready(user_id)
    }

    /// Performs the same readiness query after validating the captured system Backup caller.
    pub fn is_user_ready_for_caller(
        &self,
        caller: ObbCallerIdentity,
        user_id: i32,
    ) -> Result<bool, ObbAuthorityError> {
        self.authorize(caller)?;
        self.is_user_ready(user_id)
            .map_err(ObbAuthorityError::StorageUnavailable)
    }

    /// Validates token, user, package, canonical relative path, type, and payload-size invariants.
    pub fn validate_restore_request(request: &ObbRestoreRequest) -> Result<(), ObbAuthorityError> {
        validate_common(request.operation_id, request.user_id, &request.package_name)?;
        validate_relative_path(&request.path)?;
        if request.file_type == ObbFileType::Directory && request.size != 0 {
            return Err(ObbAuthorityError::InvalidRequest(
                "OBB directory entry carries a nonzero payload".to_owned(),
            ));
        }
        Ok(())
    }

    /// Validates the nonzero token, nonnegative user, and package identity of a backup request.
    pub fn validate_backup_request(request: &ObbBackupRequest) -> Result<(), ObbAuthorityError> {
        validate_common(request.operation_id, request.user_id, &request.package_name)
    }

    /// Runs one oneway restore transaction on its Binder worker and owns `input` through terminal.
    pub fn restore_obb_file(
        &self,
        caller: ObbCallerIdentity,
        request: ObbRestoreRequest,
        input: File,
        terminal: ObbTerminalCallback,
    ) -> Result<(), ObbAuthorityError> {
        self.restore_obb_file_with_submission(caller, request, input, terminal, None)
    }

    /// Runs a restore while observing callback death that may race operation-map insertion.
    ///
    /// Accepted requests retain the input FD until exact consumption, cancellation, or failure and
    /// deliver one terminal after owned descriptors and partial output have been released.
    pub fn restore_obb_file_with_submission(
        &self,
        caller: ObbCallerIdentity,
        request: ObbRestoreRequest,
        input: File,
        terminal: ObbTerminalCallback,
        submission: Option<Arc<ObbSubmissionCancellation>>,
    ) -> Result<(), ObbAuthorityError> {
        Self::validate_restore_request(&request)?;
        self.authorize(caller)?;
        let package = self.resolve_package(request.user_id, &request.package_name)?;
        // FullRestore has already selected this archive entry.  If Storage disappears now, consume
        // exactly its payload (API 34 `restoreFile(..., null)`) so Backup's archive cursor remains
        // aligned, but fail closed through the terminal instead of reporting a false success.
        let (root, storage_failure) = match self.storage.open_primary_app_obb_root(
            request.user_id,
            &request.package_name,
            package.uid,
            ObbRootAccess::RestoreWrite,
        ) {
            Ok(Some(root)) => match validate_root(&root, &package) {
                Ok(()) => (Some(root), None),
                Err(error) => (None, Some(error.to_string())),
            },
            Ok(None) => (
                None,
                Some("Storage returned no writable primary OBB root".to_owned()),
            ),
            Err(error) => (None, Some(error)),
        };
        let storage_generation = root
            .as_ref()
            .map(|root| root.storage_generation)
            .unwrap_or_default();
        let (control, cancel_read) = self.claim(
            OperationKey {
                user_id: request.user_id,
                operation_id: request.operation_id,
            },
            request.package_name.clone(),
            storage_generation,
            terminal,
        )?;
        if submission
            .as_ref()
            .map(|submission| submission.callback_binder_died())
            .unwrap_or(false)
        {
            control.signal_cancel(ObbTerminalStatus::BinderDied);
        }
        let result = match (root.as_ref(), storage_failure) {
            (None, Some(storage_failure)) => self
                .io
                .discard_restore_payload(input.as_raw_fd(), request.size, cancel_read.as_raw_fd())
                .and(Err(ObbIoError::StorageUnavailable(storage_failure))),
            (Some(root), None) => self.io.restore_file(
                root.directory.as_raw_fd(),
                input.as_raw_fd(),
                &request,
                cancel_read.as_raw_fd(),
            ),
            (None, None) => unreachable!("restore requires a root or a Storage failure"),
            (Some(_), Some(_)) => unreachable!("validated OBB root cannot also have an error"),
        };
        drop(input);
        drop(root);
        drop(cancel_read);
        let status = self.operation_status(&control, result);
        self.finish_operation(request.user_id, request.operation_id, &control, status);
        Ok(())
    }

    /// Runs the real API-34 OBB full-backup consumer path, including chunked tar EOD framing.
    pub fn backup_obbs(
        &self,
        caller: ObbCallerIdentity,
        request: ObbBackupRequest,
        output: File,
        terminal: ObbTerminalCallback,
    ) -> Result<(), ObbAuthorityError> {
        self.backup_obbs_with_submission(caller, request, output, terminal, None)
    }

    /// Runs a full backup while observing callback death that may race operation-map insertion.
    ///
    /// The output FD stays authority-owned until tar finalization and the exactly-once terminal.
    pub fn backup_obbs_with_submission(
        &self,
        caller: ObbCallerIdentity,
        request: ObbBackupRequest,
        output: File,
        terminal: ObbTerminalCallback,
        submission: Option<Arc<ObbSubmissionCancellation>>,
    ) -> Result<(), ObbAuthorityError> {
        Self::validate_backup_request(&request)?;
        self.authorize(caller)?;
        let package = self.resolve_package(request.user_id, &request.package_name)?;
        // Once the remote service has accepted the output descriptor, API 34 always terminates
        // the chunk stream, including when Environment cannot supply the OBB directory.  Preserve
        // that framing while still reporting StorageUnavailable through the terminal callback.
        let (root, storage_failure) = match self.storage.open_primary_app_obb_root(
            request.user_id,
            &request.package_name,
            package.uid,
            ObbRootAccess::BackupRead,
        ) {
            Ok(Some(root)) => match validate_root(&root, &package) {
                Ok(()) => (Some(root), None),
                Err(error) => (None, Some(error.to_string())),
            },
            Ok(None) => (None, None),
            Err(error) => (None, Some(error)),
        };
        let storage_generation = root
            .as_ref()
            .map(|root| root.storage_generation)
            .unwrap_or_default();
        let (control, cancel_read) = self.claim(
            OperationKey {
                user_id: request.user_id,
                operation_id: request.operation_id,
            },
            request.package_name.clone(),
            storage_generation,
            terminal,
        )?;
        if submission
            .as_ref()
            .map(|submission| submission.callback_binder_died())
            .unwrap_or(false)
        {
            control.signal_cancel(ObbTerminalStatus::BinderDied);
        }
        let result = match (root, storage_failure) {
            (None, Some(storage_failure)) => self
                .io
                .finish_empty_backup(output.as_raw_fd(), cancel_read.as_raw_fd())
                .and(Err(ObbIoError::StorageUnavailable(storage_failure))),
            (Some(root), None) => self.io.backup_tree(
                root.directory.as_raw_fd(),
                output.as_raw_fd(),
                &request.package_name,
                cancel_read.as_raw_fd(),
            ),
            (None, None) => self
                .io
                .finish_empty_backup(output.as_raw_fd(), cancel_read.as_raw_fd()),
            (Some(_), Some(_)) => unreachable!("validated OBB root cannot also have an error"),
        };
        drop(output);
        drop(cancel_read);
        let status = self.operation_status(&control, result);
        self.finish_operation(request.user_id, request.operation_id, &control, status);
        Ok(())
    }

    /// Signals an allowed terminal cancellation reason for the exact `(user_id, operation_id)`.
    ///
    /// Returns `false` for an invalid reason or when no matching active token exists.
    pub fn cancel_operation(
        &self,
        user_id: i32,
        operation_id: u64,
        status: ObbTerminalStatus,
    ) -> bool {
        if !matches!(
            status,
            ObbTerminalStatus::Cancelled
                | ObbTerminalStatus::TimedOut
                | ObbTerminalStatus::BinderDied
                | ObbTerminalStatus::UserStopped
                | ObbTerminalStatus::StorageUnavailable
        ) {
            return false;
        }
        let operation = lock_unpoisoned(&self.state)
            .operations
            .get(&OperationKey {
                user_id,
                operation_id,
            })
            .cloned();
        if let Some(operation) = operation {
            operation.signal_cancel(status);
            true
        } else {
            false
        }
    }

    /// Validates the live Binder caller before cancelling the exact user/token operation.
    pub fn cancel_operation_for_caller(
        &self,
        caller: ObbCallerIdentity,
        user_id: i32,
        operation_id: u64,
        status: ObbTerminalStatus,
    ) -> Result<bool, ObbAuthorityError> {
        self.authorize(caller)?;
        Ok(self.cancel_operation(user_id, operation_id, status))
    }

    /// Called by the service callback death recipient.  A dead callback never cancels another
    /// user's equal numeric token.
    pub fn callback_binder_died(&self, user_id: i32, operation_id: u64) -> bool {
        self.cancel_operation(user_id, operation_id, ObbTerminalStatus::BinderDied)
    }

    /// Called by Storage after mount-generation replacement or unmount.  Matching active workers
    /// are interrupted; a remounted generation is used only by a new operation.
    pub fn storage_generation_changed(&self, user_id: i32, old_generation: u64) -> usize {
        let operations = lock_unpoisoned(&self.state)
            .operations
            .iter()
            .filter(|(key, operation)| {
                key.user_id == user_id && operation.storage_generation == old_generation
            })
            .map(|(_, operation)| Arc::clone(operation))
            .collect::<Vec<_>>();
        for operation in &operations {
            operation.signal_cancel(ObbTerminalStatus::StorageUnavailable);
        }
        operations.len()
    }

    /// Package removal/disable can invalidate the target while a remote Binder worker is still
    /// consuming its stream.  Only operations for the exact user/package are interrupted.
    pub fn package_unavailable(&self, user_id: i32, package_name: &str) -> usize {
        let operations = lock_unpoisoned(&self.state)
            .operations
            .iter()
            .filter(|(key, operation)| {
                key.user_id == user_id && operation.package_name == package_name
            })
            .map(|(_, operation)| Arc::clone(operation))
            .collect::<Vec<_>>();
        for operation in &operations {
            operation.signal_cancel(ObbTerminalStatus::PackageUnavailable);
        }
        operations.len()
    }

    /// Cancels and drains all of a user's Binder workers.  No replacement thread or daemon is
    /// created.  A bounded lifecycle failure is returned instead of reporting false readiness.
    pub fn stop_user(&self, user_id: i32) -> Result<(), ObbAuthorityError> {
        if user_id < 0 {
            return Err(ObbAuthorityError::InvalidRequest(
                "negative OBB user ID".to_owned(),
            ));
        }
        let timeout = self
            .lifecycle_deadlines
            .user_stop_drain_timeout(user_id)
            .map_err(ObbAuthorityError::Lifecycle)?;
        if timeout.is_zero() {
            return Err(ObbAuthorityError::Lifecycle(
                "zero OBB user-stop drain timeout".to_owned(),
            ));
        }
        let stop_generation = {
            let mut state = lock_unpoisoned(&self.state);
            state.next_stop_generation =
                state.next_stop_generation.checked_add(1).ok_or_else(|| {
                    ObbAuthorityError::Lifecycle("OBB stop generation exhausted".to_owned())
                })?;
            let generation = state.next_stop_generation;
            state.stopping_users.insert(user_id, generation);
            for (key, operation) in &state.operations {
                if key.user_id == user_id {
                    operation.signal_cancel(ObbTerminalStatus::UserStopped);
                }
            }
            generation
        };

        let deadline = Instant::now() + timeout;
        let mut state = lock_unpoisoned(&self.state);
        while state
            .operations
            .keys()
            .any(|operation| operation.user_id == user_id)
        {
            let now = Instant::now();
            if now >= deadline {
                return Err(ObbAuthorityError::Lifecycle(format!(
                    "timed out draining OBB operations for user {user_id}"
                )));
            }
            let remaining = deadline.saturating_duration_since(now);
            let (new_state, wait) = self
                .quiescent
                .wait_timeout(state, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state = new_state;
            if wait.timed_out()
                && state
                    .operations
                    .keys()
                    .any(|operation| operation.user_id == user_id)
            {
                return Err(ObbAuthorityError::Lifecycle(format!(
                    "timed out draining OBB operations for user {user_id}"
                )));
            }
        }
        if state.stopping_users.get(&user_id) == Some(&stop_generation) {
            state.stopping_users.remove(&user_id);
        }
        Ok(())
    }

    /// Validates the live Binder caller before synchronously cancelling and draining a user.
    pub fn stop_user_for_caller(
        &self,
        caller: ObbCallerIdentity,
        user_id: i32,
    ) -> Result<(), ObbAuthorityError> {
        self.authorize(caller)?;
        self.stop_user(user_id)
    }

    fn authorize(&self, caller: ObbCallerIdentity) -> Result<(), ObbAuthorityError> {
        if caller.uid != SYSTEM_UID
            || caller.pid <= 0
            || !self
                .permissions
                .has_confirm_full_backup(caller)
                .map_err(ObbAuthorityError::Lifecycle)?
        {
            return Err(ObbAuthorityError::PermissionDenied);
        }
        Ok(())
    }

    fn resolve_package(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<ObbPackageFacts, ObbAuthorityError> {
        let facts = self
            .packages
            .package_facts(user_id, package_name)
            .map_err(ObbAuthorityError::PackageUnavailable)?
            .ok_or_else(|| {
                ObbAuthorityError::PackageUnavailable(format!(
                    "package {package_name} is not installed for user {user_id}"
                ))
            })?;
        if !facts.installed
            || facts.user_id != user_id
            || facts.package_name != package_name
            || facts.uid / 100_000 != user_id as u32
        {
            return Err(ObbAuthorityError::PackageUnavailable(
                "Package facts do not match the requested OBB owner".to_owned(),
            ));
        }
        Ok(facts)
    }

    fn claim(
        &self,
        key: OperationKey,
        package_name: String,
        storage_generation: u64,
        terminal: ObbTerminalCallback,
    ) -> Result<(Arc<OperationControl>, UnixStream), ObbAuthorityError> {
        let (cancel_read, cancel_write) = UnixStream::pair().map_err(|error| {
            ObbAuthorityError::Lifecycle(format!("create OBB cancellation pipe: {error}"))
        })?;
        let control = Arc::new(OperationControl {
            package_name,
            storage_generation,
            cancel_write: Mutex::new(cancel_write),
            cancellation: Mutex::new(None),
            terminal: Mutex::new(Some(terminal)),
        });
        let mut state = lock_unpoisoned(&self.state);
        if state.stopping_users.contains_key(&key.user_id) {
            return Err(ObbAuthorityError::Lifecycle(format!(
                "OBB user {} is stopping",
                key.user_id
            )));
        }
        if state.operations.contains_key(&key) {
            return Err(ObbAuthorityError::DuplicateOperation);
        }
        state.operations.insert(key, Arc::clone(&control));
        Ok((control, cancel_read))
    }

    fn operation_status(
        &self,
        control: &OperationControl,
        result: Result<(), ObbIoError>,
    ) -> ObbTerminalStatus {
        match result {
            Ok(()) => ObbTerminalStatus::Success,
            Err(ObbIoError::Cancelled) => control
                .cancellation()
                .unwrap_or(ObbTerminalStatus::Cancelled),
            Err(ObbIoError::StorageUnavailable(_)) => ObbTerminalStatus::StorageUnavailable,
            Err(ObbIoError::InvalidInput(_)) => ObbTerminalStatus::InvalidRequest,
            Err(ObbIoError::InputTruncated | ObbIoError::Io(_)) => ObbTerminalStatus::IoFailure,
        }
    }

    fn finish_operation(
        &self,
        user_id: i32,
        operation_id: u64,
        control: &Arc<OperationControl>,
        mut status: ObbTerminalStatus,
    ) {
        // A generation query failure maps to `false`; negation therefore fails closed exactly like
        // an explicit unmount instead of allowing a stale successful terminal.
        if status == ObbTerminalStatus::Success
            && control.storage_generation != 0
            && !self
                .storage
                .is_generation_mounted(user_id, control.storage_generation)
                .unwrap_or(false)
        {
            status = ObbTerminalStatus::StorageUnavailable;
        }
        let key = OperationKey {
            user_id,
            operation_id,
        };
        let removed = {
            let mut state = lock_unpoisoned(&self.state);
            match state.operations.get(&key) {
                Some(active) if Arc::ptr_eq(active, control) => state.operations.remove(&key),
                _ => None,
            }
        };
        if removed.is_some() {
            self.quiescent.notify_all();
            control.complete(status);
        }
    }

    #[cfg(test)]
    fn active_operation(&self, user_id: i32, operation_id: u64) -> bool {
        lock_unpoisoned(&self.state)
            .operations
            .contains_key(&OperationKey {
                user_id,
                operation_id,
            })
    }
}

fn validate_common(
    operation_id: u64,
    user_id: i32,
    package_name: &str,
) -> Result<(), ObbAuthorityError> {
    if operation_id == 0 {
        return Err(ObbAuthorityError::InvalidRequest(
            "zero OBB operation token".to_owned(),
        ));
    }
    if user_id < 0 {
        return Err(ObbAuthorityError::InvalidRequest(
            "negative OBB user ID".to_owned(),
        ));
    }
    if package_name.is_empty()
        || package_name.contains('/')
        || package_name.contains('\\')
        || package_name.contains('\0')
        || package_name == "."
        || package_name == ".."
    {
        return Err(ObbAuthorityError::InvalidRequest(
            "invalid OBB package name".to_owned(),
        ));
    }
    Ok(())
}

fn validate_relative_path(path: &str) -> Result<(), ObbAuthorityError> {
    if path.is_empty()
        || path.starts_with('/')
        || path.contains('\0')
        || path
            .split('/')
            .any(|component| component.is_empty() || component == "." || component == "..")
    {
        return Err(ObbAuthorityError::InvalidRequest(
            "OBB path is not a canonical relative path".to_owned(),
        ));
    }
    Ok(())
}

fn validate_root(root: &OpenObbRoot, package: &ObbPackageFacts) -> Result<(), ObbAuthorityError> {
    if root.storage_generation == 0
        || root.user_id != package.user_id
        || root.package_name != package.package_name
        || root.package_uid != package.uid
        || !root
            .directory
            .metadata()
            .map_err(|error| ObbAuthorityError::StorageUnavailable(error.to_string()))?
            .is_dir()
    {
        return Err(ObbAuthorityError::StorageUnavailable(
            "Storage returned mismatched or non-directory OBB root facts".to_owned(),
        ));
    }
    Ok(())
}

#[cfg(not(test))]
#[repr(C)]
struct NativeObbRestoreMetadata {
    operation_id: u64,
    size: u64,
    file_type: i32,
    mode: u64,
    modified_time_seconds: u64,
}

#[cfg(not(test))]
extern "C" {
    fn native_obb_finish_empty_backup(
        output_fd: i32,
        cancel_fd: i32,
        error: *mut i8,
        error_size: usize,
    ) -> i32;
    fn native_obb_backup_tree(
        root_fd: i32,
        output_fd: i32,
        package_name: *const i8,
        cancel_fd: i32,
        error: *mut i8,
        error_size: usize,
    ) -> i32;
    fn native_obb_discard_restore_payload(
        input_fd: i32,
        size: u64,
        cancel_fd: i32,
        error: *mut i8,
        error_size: usize,
    ) -> i32;
    fn native_obb_restore_file(
        root_fd: i32,
        input_fd: i32,
        relative_path: *const i8,
        metadata: *const NativeObbRestoreMetadata,
        cancel_fd: i32,
        error: *mut i8,
        error_size: usize,
    ) -> i32;
}

/// Production bridge to androidfw's mature chunk writer and the owner-local fd-safe adapter.
#[cfg(not(test))]
pub struct NativeObbIoBackend;

#[cfg(not(test))]
impl NativeObbIoBackend {
    fn call_result(status: i32, error: &[i8; ERROR_CAPACITY]) -> Result<(), ObbIoError> {
        if status == 0 {
            return Ok(());
        }
        let end = error
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(error.len());
        let bytes = error[..end]
            .iter()
            .map(|byte| *byte as u8)
            .collect::<Vec<_>>();
        let message = String::from_utf8_lossy(&bytes).into_owned();
        match status {
            -125 => Err(ObbIoError::Cancelled),
            -22 => Err(ObbIoError::InvalidInput(message)),
            -61 => Err(ObbIoError::InputTruncated),
            -19 | -107 => Err(ObbIoError::StorageUnavailable(message)),
            _ => Err(ObbIoError::Io(message)),
        }
    }
}

#[cfg(not(test))]
impl ObbIoBackend for NativeObbIoBackend {
    fn finish_empty_backup(&self, output: RawFd, cancel: RawFd) -> Result<(), ObbIoError> {
        let mut error = [0_i8; ERROR_CAPACITY];
        let status = unsafe {
            native_obb_finish_empty_backup(output, cancel, error.as_mut_ptr(), error.len())
        };
        Self::call_result(status, &error)
    }

    fn backup_tree(
        &self,
        root: RawFd,
        output: RawFd,
        package_name: &str,
        cancel: RawFd,
    ) -> Result<(), ObbIoError> {
        let package_name = std::ffi::CString::new(package_name)
            .map_err(|_| ObbIoError::InvalidInput("OBB package contains NUL".to_owned()))?;
        let mut error = [0_i8; ERROR_CAPACITY];
        let status = unsafe {
            native_obb_backup_tree(
                root,
                output,
                package_name.as_ptr(),
                cancel,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        Self::call_result(status, &error)
    }

    fn discard_restore_payload(
        &self,
        input: RawFd,
        size: u64,
        cancel: RawFd,
    ) -> Result<(), ObbIoError> {
        let mut error = [0_i8; ERROR_CAPACITY];
        let status = unsafe {
            native_obb_discard_restore_payload(input, size, cancel, error.as_mut_ptr(), error.len())
        };
        Self::call_result(status, &error)
    }

    fn restore_file(
        &self,
        root: RawFd,
        input: RawFd,
        request: &ObbRestoreRequest,
        cancel: RawFd,
    ) -> Result<(), ObbIoError> {
        let path = std::ffi::CString::new(request.path.as_str())
            .map_err(|_| ObbIoError::InvalidInput("OBB path contains NUL".to_owned()))?;
        let metadata = NativeObbRestoreMetadata {
            operation_id: request.operation_id,
            size: request.size,
            file_type: match request.file_type {
                ObbFileType::File => TYPE_FILE,
                ObbFileType::Directory => TYPE_DIRECTORY,
            },
            mode: request.mode,
            modified_time_seconds: request.modified_time_seconds,
        };
        let mut error = [0_i8; ERROR_CAPACITY];
        let status = unsafe {
            native_obb_restore_file(
                root,
                input,
                path.as_ptr(),
                &metadata,
                cancel,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        Self::call_result(status, &error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Read;
    use std::mem::ManuallyDrop;
    use std::os::unix::io::FromRawFd;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    static NEXT_TEMP_DIRECTORY: AtomicUsize = AtomicUsize::new(1);

    struct AllowSystem;

    impl ObbCallerPermissionSource for AllowSystem {
        fn has_confirm_full_backup(&self, caller: ObbCallerIdentity) -> Result<bool, String> {
            Ok(caller.uid == SYSTEM_UID)
        }
    }

    struct PackageFacts;

    impl ObbPackageFactsSource for PackageFacts {
        fn package_facts(
            &self,
            user_id: i32,
            package_name: &str,
        ) -> Result<Option<ObbPackageFacts>, String> {
            Ok(Some(ObbPackageFacts {
                user_id,
                package_name: package_name.to_owned(),
                uid: user_id as u32 * 100_000 + 10_123,
                installed: true,
            }))
        }
    }

    struct StorageFacts {
        path: std::path::PathBuf,
        mounted: Arc<Mutex<bool>>,
    }

    impl ObbStorageRootSource for StorageFacts {
        fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
            Ok(user_id >= 0 && *lock_unpoisoned(&self.mounted))
        }

        fn open_primary_app_obb_root(
            &self,
            user_id: i32,
            package_name: &str,
            package_uid: u32,
            _access: ObbRootAccess,
        ) -> Result<Option<OpenObbRoot>, String> {
            if !*lock_unpoisoned(&self.mounted) {
                return Err("unmounted".to_owned());
            }
            Ok(Some(OpenObbRoot {
                user_id,
                package_name: package_name.to_owned(),
                package_uid,
                storage_generation: 7,
                directory: File::open(&self.path).map_err(|error| error.to_string())?,
            }))
        }

        fn is_generation_mounted(&self, _user_id: i32, generation: u64) -> Result<bool, String> {
            Ok(generation == 7 && *lock_unpoisoned(&self.mounted))
        }
    }

    struct Deadline;

    impl ObbLifecycleDeadlineSource for Deadline {
        fn user_stop_drain_timeout(&self, _user_id: i32) -> Result<Duration, String> {
            Ok(Duration::from_secs(2))
        }
    }

    struct UnavailableStorage;

    impl ObbStorageRootSource for UnavailableStorage {
        fn is_user_ready(&self, _user_id: i32) -> Result<bool, String> {
            Ok(false)
        }

        fn open_primary_app_obb_root(
            &self,
            _user_id: i32,
            _package_name: &str,
            _package_uid: u32,
            _access: ObbRootAccess,
        ) -> Result<Option<OpenObbRoot>, String> {
            Err("primary shared storage is unavailable".to_owned())
        }

        fn is_generation_mounted(
            &self,
            _user_id: i32,
            _storage_generation: u64,
        ) -> Result<bool, String> {
            Ok(false)
        }
    }

    #[derive(Default)]
    struct TestIo {
        block_restore: bool,
        backup_calls: AtomicUsize,
        discard_calls: AtomicUsize,
    }

    impl ObbIoBackend for TestIo {
        fn finish_empty_backup(&self, _output: RawFd, _cancel: RawFd) -> Result<(), ObbIoError> {
            self.backup_calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn backup_tree(
            &self,
            _root: RawFd,
            _output: RawFd,
            _package_name: &str,
            _cancel: RawFd,
        ) -> Result<(), ObbIoError> {
            self.backup_calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn discard_restore_payload(
            &self,
            _input: RawFd,
            _size: u64,
            _cancel: RawFd,
        ) -> Result<(), ObbIoError> {
            self.discard_calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn restore_file(
            &self,
            _root: RawFd,
            _input: RawFd,
            _request: &ObbRestoreRequest,
            cancel: RawFd,
        ) -> Result<(), ObbIoError> {
            if self.block_restore {
                let mut cancel = ManuallyDrop::new(unsafe { UnixStream::from_raw_fd(cancel) });
                let mut byte = [0_u8; 1];
                cancel
                    .read_exact(&mut byte)
                    .map_err(|error| ObbIoError::Io(error.to_string()))?;
                return Err(ObbIoError::Cancelled);
            }
            Ok(())
        }
    }

    fn temp_directory() -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "native-obb-tests-{}-{}",
            std::process::id(),
            NEXT_TEMP_DIRECTORY.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        path
    }

    fn authority(io: Arc<dyn ObbIoBackend>) -> (Arc<NativeObbAuthority>, std::path::PathBuf) {
        let path = temp_directory();
        let authority = Arc::new(NativeObbAuthority::new(
            Arc::new(AllowSystem),
            Arc::new(PackageFacts),
            Arc::new(StorageFacts {
                path: path.clone(),
                mounted: Arc::new(Mutex::new(true)),
            }),
            Arc::new(Deadline),
            io,
        ));
        (authority, path)
    }

    fn restore_request(operation_id: u64, path: &str) -> ObbRestoreRequest {
        ObbRestoreRequest {
            operation_id,
            user_id: 0,
            package_name: "com.example.game".to_owned(),
            path: path.to_owned(),
            size: 3,
            file_type: ObbFileType::File,
            mode: 0o644,
            modified_time_seconds: 123,
        }
    }

    fn system_caller() -> ObbCallerIdentity {
        ObbCallerIdentity {
            uid: SYSTEM_UID,
            pid: 42,
        }
    }

    #[test]
    fn traversal_and_nonzero_directory_are_rejected_before_fd_transfer() {
        for path in ["../escape", "a/../escape", "/absolute", "a//b", "./a"] {
            assert!(
                NativeObbAuthority::validate_restore_request(&restore_request(1, path)).is_err()
            );
        }
        let mut request = restore_request(1, "directory");
        request.file_type = ObbFileType::Directory;
        assert!(NativeObbAuthority::validate_restore_request(&request).is_err());
    }

    #[test]
    fn system_uid_and_live_confirm_permission_are_both_required() {
        let (authority, path) = authority(Arc::new(TestIo::default()));
        let input = File::open("/dev/null").unwrap();
        let result = authority.restore_obb_file(
            ObbCallerIdentity { uid: 2_000, pid: 1 },
            restore_request(1, "main.obb"),
            input,
            Box::new(|_| panic!("unaccepted request completed")),
        );
        assert_eq!(result, Err(ObbAuthorityError::PermissionDenied));
        fs::remove_dir(path).unwrap();
    }

    #[test]
    fn successful_restore_completes_exactly_once() {
        let (authority, path) = authority(Arc::new(TestIo::default()));
        let terminals = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&terminals);
        authority
            .restore_obb_file(
                system_caller(),
                restore_request(11, "main.obb"),
                File::open("/dev/null").unwrap(),
                Box::new(move |status| lock_unpoisoned(&captured).push(status)),
            )
            .unwrap();
        authority.cancel_operation(0, 11, ObbTerminalStatus::TimedOut);
        assert_eq!(&*lock_unpoisoned(&terminals), &[ObbTerminalStatus::Success]);
        fs::remove_dir(path).unwrap();
    }

    #[test]
    fn accepted_backup_storage_failure_writes_eod_and_reports_failure() {
        let io = Arc::new(TestIo::default());
        let authority = NativeObbAuthority::new(
            Arc::new(AllowSystem),
            Arc::new(PackageFacts),
            Arc::new(UnavailableStorage),
            Arc::new(Deadline),
            io.clone(),
        );
        let terminals = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&terminals);
        authority
            .backup_obbs(
                system_caller(),
                ObbBackupRequest {
                    operation_id: 15,
                    user_id: 0,
                    package_name: "com.example.game".to_owned(),
                },
                File::options().write(true).open("/dev/null").unwrap(),
                Box::new(move |status| lock_unpoisoned(&captured).push(status)),
            )
            .unwrap();
        assert_eq!(io.backup_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            &*lock_unpoisoned(&terminals),
            &[ObbTerminalStatus::StorageUnavailable]
        );
    }

    #[test]
    fn accepted_restore_storage_failure_discards_payload_and_reports_failure() {
        let io = Arc::new(TestIo::default());
        let authority = NativeObbAuthority::new(
            Arc::new(AllowSystem),
            Arc::new(PackageFacts),
            Arc::new(UnavailableStorage),
            Arc::new(Deadline),
            io.clone(),
        );
        let terminals = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&terminals);
        authority
            .restore_obb_file(
                system_caller(),
                restore_request(16, "main.obb"),
                File::open("/dev/null").unwrap(),
                Box::new(move |status| lock_unpoisoned(&captured).push(status)),
            )
            .unwrap();
        assert_eq!(io.discard_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            &*lock_unpoisoned(&terminals),
            &[ObbTerminalStatus::StorageUnavailable]
        );
    }

    #[test]
    fn timeout_interrupts_only_matching_token_and_completes_once() {
        let (authority, path) = authority(Arc::new(TestIo {
            block_restore: true,
            ..TestIo::default()
        }));
        let terminals = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&terminals);
        let worker_authority = Arc::clone(&authority);
        let worker = thread::spawn(move || {
            worker_authority
                .restore_obb_file(
                    system_caller(),
                    restore_request(12, "main.obb"),
                    File::open("/dev/null").unwrap(),
                    Box::new(move |status| lock_unpoisoned(&captured).push(status)),
                )
                .unwrap();
        });
        while !authority.active_operation(0, 12) {
            thread::yield_now();
        }
        assert!(!authority.cancel_operation(0, 13, ObbTerminalStatus::TimedOut));
        assert!(authority.cancel_operation(0, 12, ObbTerminalStatus::TimedOut));
        worker.join().unwrap();
        assert_eq!(
            &*lock_unpoisoned(&terminals),
            &[ObbTerminalStatus::TimedOut]
        );
        fs::remove_dir(path).unwrap();
    }

    #[test]
    fn user_stop_cancels_and_drains_active_restore() {
        let (authority, path) = authority(Arc::new(TestIo {
            block_restore: true,
            ..TestIo::default()
        }));
        let terminals = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&terminals);
        let worker_authority = Arc::clone(&authority);
        let worker = thread::spawn(move || {
            worker_authority
                .restore_obb_file(
                    system_caller(),
                    restore_request(14, "main.obb"),
                    File::open("/dev/null").unwrap(),
                    Box::new(move |status| lock_unpoisoned(&captured).push(status)),
                )
                .unwrap();
        });
        while !authority.active_operation(0, 14) {
            thread::yield_now();
        }
        authority.stop_user(0).unwrap();
        worker.join().unwrap();
        assert_eq!(
            &*lock_unpoisoned(&terminals),
            &[ObbTerminalStatus::UserStopped]
        );
        fs::remove_dir(path).unwrap();
    }
}
