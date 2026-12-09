// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The narrow, late-attached Storage authority consumed by PackageInstaller.
//!
//! API 34 constructs PackageManager/PackageInstaller before `StorageManagerService` is started.
//! PackageInstaller therefore retains no Storage topology, path, volume, allocation, or stage
//! state.  The system-server composer attaches this one D05-owned endpoint after Storage starts
//! and before PackageManager drives PackageInstaller `systemReady`.

use super::binder_service::{OpenedStageWrite, StageWriteRequest};
use super::state::{StageLease, StageLeaseReceipt, StageLeaseRequest, StageLocation};
use binder::ParcelFileDescriptor;
#[cfg(target_os = "android")]
use native_framework::native_handler_runtime::CallbackFailure;
#[cfg(not(target_os = "android"))]
use native_handler_runtime::CallbackFailure;

/// Existing stage diagnostics remain distinct from an allocation call's
/// uncaught owner failure. The latter reaches the original Binder exit intact.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StageWriteFailure {
    Diagnostic(String),
    Original(CallbackFailure),
}
impl From<String> for StageWriteFailure {
    fn from(error: String) -> Self { Self::Diagnostic(error) }
}
impl From<CallbackFailure> for StageWriteFailure {
    fn from(error: CallbackFailure) -> Self { Self::Original(error) }
}
impl std::fmt::Display for StageWriteFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Diagnostic(error) => error.fmt(output),
            Self::Original(error) => error.fmt(output) }
    }
}
impl std::error::Error for StageWriteFailure {}
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallSessionParams::NativeInstallSessionParams;
use std::fmt;
use std::sync::{Arc, Mutex};

/// Stable identity of one stage file opened by D05 for PackageInstaller validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageInstallerValidationFileIdentity {
    device: u64,
    inode: u64,
    size: u64,
}

impl PackageInstallerValidationFileIdentity {
    pub fn new(device: u64, inode: u64, size: u64) -> Result<Self, String> {
        if device == 0 || inode == 0 {
            return Err("PackageInstaller validation file identity is invalid".to_owned());
        }
        Ok(Self {
            device,
            inode,
            size,
        })
    }

    pub fn device(self) -> u64 {
        self.device
    }

    pub fn inode(self) -> u64 {
        self.inode
    }

    pub fn size(self) -> u64 {
        self.size
    }
}

/// Lease-bound descriptor for one regular file in a sealed PackageInstaller stage.
pub struct PackageInstallerValidationFile {
    lease: StageLease,
    name: String,
    identity: PackageInstallerValidationFileIdentity,
    descriptor: ParcelFileDescriptor,
}

impl PackageInstallerValidationFile {
    pub fn new(
        lease: StageLease,
        name: String,
        identity: PackageInstallerValidationFileIdentity,
        descriptor: ParcelFileDescriptor,
    ) -> Result<Self, String> {
        if name.is_empty() || name == "." || name == ".." || name.contains('/') {
            return Err("PackageInstaller validation file name is invalid".to_owned());
        }
        Ok(Self {
            lease,
            name,
            identity,
            descriptor,
        })
    }

    pub fn lease(&self) -> &StageLease {
        &self.lease
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn identity(&self) -> PackageInstallerValidationFileIdentity {
        self.identity
    }

    pub fn descriptor(&self) -> &ParcelFileDescriptor {
        &self.descriptor
    }

    pub fn replace_name_and_identity(
        &mut self,
        name: String,
        identity: PackageInstallerValidationFileIdentity,
    ) -> Result<(), String> {
        if name.is_empty() || name == "." || name == ".." || name.contains('/') {
            return Err("PackageInstaller validation file name is invalid".to_owned());
        }
        self.name = name;
        self.identity = identity;
        Ok(())
    }
}

/// D05-owned inherited source descriptor. PackageInstaller never receives its absolute path.
pub struct PackageInstallerInheritedFileSource {
    identity: PackageInstallerValidationFileIdentity,
    descriptor: ParcelFileDescriptor,
}

impl PackageInstallerInheritedFileSource {
    pub fn new(
        identity: PackageInstallerValidationFileIdentity,
        descriptor: ParcelFileDescriptor,
    ) -> Self {
        Self {
            identity,
            descriptor,
        }
    }

    pub fn identity(&self) -> PackageInstallerValidationFileIdentity {
        self.identity
    }

    pub fn descriptor(&self) -> &ParcelFileDescriptor {
        &self.descriptor
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageInstallerInheritedMaterialization {
    ExactLink,
    AtomicCopy,
}

/// Lease-bound result of one D05 inherited-file materialization.
pub struct PackageInstallerMaterializedInheritedFile {
    target_relative: String,
    identity: PackageInstallerValidationFileIdentity,
    descriptor: ParcelFileDescriptor,
}

impl PackageInstallerMaterializedInheritedFile {
    pub fn new(
        target_relative: String,
        identity: PackageInstallerValidationFileIdentity,
        descriptor: ParcelFileDescriptor,
    ) -> Result<Self, String> {
        if target_relative.is_empty()
            || target_relative.starts_with('/')
            || target_relative
                .split('/')
                .any(|part| part.is_empty() || part == "." || part == "..")
        {
            return Err("PackageInstaller inherited target is invalid".to_owned());
        }
        Ok(Self {
            target_relative,
            identity,
            descriptor,
        })
    }

    pub fn target_relative(&self) -> &str {
        &self.target_relative
    }

    pub fn identity(&self) -> PackageInstallerValidationFileIdentity {
        self.identity
    }

    pub fn descriptor(&self) -> &ParcelFileDescriptor {
        &self.descriptor
    }
}

/// Typed D05 boundary failures. In particular, IncFS is an ownership handoff, not generic I/O.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageInstallerValidationStorageError {
    InvalidName,
    StaleCapability,
    NotFound,
    DestinationExists,
    IncrementalOwnerRequired,
    AuthorityUnavailable(String),
    Filesystem { status: i32, message: String },
}

impl fmt::Display for PackageInstallerValidationStorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => formatter.write_str("invalid PackageInstaller validation name"),
            Self::StaleCapability => {
                formatter.write_str("PackageInstaller validation capability is stale")
            }
            Self::NotFound => formatter.write_str("PackageInstaller validation file was not found"),
            Self::DestinationExists => {
                formatter.write_str("PackageInstaller validation destination already exists")
            }
            Self::IncrementalOwnerRequired => formatter.write_str(
                "PackageInstaller validation operation requires its live Incremental owner",
            ),
            Self::AuthorityUnavailable(message) => formatter.write_str(message),
            Self::Filesystem { status, message } => {
                write!(formatter, "{message} (status {status})")
            }
        }
    }
}

impl std::error::Error for PackageInstallerValidationStorageError {}

/// D05's complete narrow authority required for PackageInstaller stage placement and I/O.
///
/// Every method operates on explicit immutable PackageInstaller facts.  Implementations must
/// consult their live Storage/vold/installd authority for each operation and must not infer a
/// stage path, lease, or allocation decision from PackageInstaller state. Automatic install-volume
/// policy remains in PackageInstaller and consumes a separate policy-free Storage capability.
pub trait PackageInstallerStorage: Send + Sync {
    /// Verifies that the attached Storage authority has reached the API-34 readiness point used
    /// by PackageInstaller recovery.  This call creates no worker and retains no snapshot.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Resolves the one persisted stage location after PackageInstaller reserves its session ID.
    fn resolve_stage_location(
        &self,
        session_id: i32,
        params: &NativeInstallSessionParams,
    ) -> Result<Option<StageLocation>, String>;

    /// Resolves a base-code path only for a caller already authorized by PackageInstaller.
    fn resolved_base_code_path(
        &self,
        session_id: i32,
        stage: Option<&StageLocation>,
    ) -> Result<Option<String>, String>;

    /// Creates or reopens a verified directory stage and returns Storage's identity receipt.
    fn ensure_stage(&self, request: &StageLeaseRequest) -> Result<StageLeaseReceipt, String>;
    fn discard_stage_receipt(&self, receipt: StageLeaseReceipt) -> Result<(), String>;

    /// Opens Storage's revocable `FileBridge`/descriptor for an exact stage-write capability.
    fn open_write(
        &self,
        request: StageWriteRequest,
        on_closed: Box<dyn FnOnce(Result<(), String>) + Send>,
    ) -> Result<OpenedStageWrite, StageWriteFailure>;
    fn stage_file(
        &self,
        request: StageWriteRequest,
        source: &ParcelFileDescriptor,
        sensitive: bool,
    ) -> Result<(), StageWriteFailure>;
    fn stage_via_hard_link(&self, stage: &StageLease, target: &str) -> Result<(), String>;
    fn open_read(&self, stage: &StageLease, name: &str) -> Result<ParcelFileDescriptor, String>;
    fn list_stage(&self, stage: &StageLease) -> Result<Vec<String>, String>;
    fn create_remove_marker(&self, stage: &StageLease, marker_name: &str) -> Result<(), String>;
    fn remove_path(&self, stage: &StageLease, name: &str) -> Result<(), String>;

    /// Enumerates and opens every regular entry against one exact sealed-stage lease.
    fn enumerate_validation_files(
        &self,
        stage: &StageLease,
    ) -> Result<Vec<PackageInstallerValidationFile>, PackageInstallerValidationStorageError>;

    /// Rechecks that an already-open validation descriptor still names the same stage entry.
    fn revalidate_validation_file(
        &self,
        file: &mut PackageInstallerValidationFile,
    ) -> Result<(), PackageInstallerValidationStorageError>;

    /// Performs the canonical APK/APEX rename without resolving a path in PackageInstaller.
    fn rename_validation_file(
        &self,
        file: &mut PackageInstallerValidationFile,
        target_name: &str,
    ) -> Result<(), PackageInstallerValidationStorageError>;

    /// Creates a generated checksum/dex-metadata sidecar in a regular stage.
    fn write_validation_sidecar(
        &self,
        stage: &StageLease,
        name: &str,
        bytes: &[u8],
    ) -> Result<PackageInstallerValidationFile, PackageInstallerValidationStorageError>;

    /// Opens an installed base/split source after Package has supplied its canonical code path.
    fn open_inherited_validation_source(
        &self,
        canonical_path: &str,
    ) -> Result<PackageInstallerInheritedFileSource, PackageInstallerValidationStorageError>;

    /// Links or copies one inherited source into a regular stage atomically.
    fn materialize_inherited_validation_file(
        &self,
        stage: &StageLease,
        source: &PackageInstallerInheritedFileSource,
        target_relative: &str,
        materialization: PackageInstallerInheritedMaterialization,
    ) -> Result<PackageInstallerMaterializedInheritedFile, PackageInstallerValidationStorageError>;

    /// Reconciles one private volume's stages against PackageInstaller's claimed capabilities.
    fn reconcile_stages(
        &self,
        volume_uuid: Option<&str>,
        claimed: Vec<StageLeaseRequest>,
    ) -> Result<Vec<StageLeaseReceipt>, String>;
    /// Reclaims every discovered stage on one volume except the exact younger sessions retained
    /// by PackageInstaller's low-storage policy. Storage owns discovery, writer revocation,
    /// Incremental cleanup, inode revalidation, and deletion; PackageInstaller supplies no paths.
    fn free_stage_dirs(
        &self,
        volume_uuid: Option<&str>,
        retained: Vec<StageLeaseRequest>,
    ) -> Result<(), String>;
    fn release_stage_lease(&self, lease: StageLease) -> Result<(), String>;
    fn remove_stage(&self, session_id: i32, stage: StageLease) -> Result<(), String>;
}

/// One-way composition cell for the D05 Storage endpoint.
///
/// The mutex protects only attachment and cloning the `Arc`; it is never held across a D05 call.
/// There is deliberately no detach/replacement operation: a replacement Storage authority could
/// act on a lease minted by a different authority incarnation.
#[derive(Default)]
pub(crate) struct LatePackageInstallerStorage {
    endpoint: Mutex<Option<Arc<dyn PackageInstallerStorage>>>,
}

impl LatePackageInstallerStorage {
    /// Attaches the sole D05 endpoint exactly once before PackageInstaller systemReady.
    pub(crate) fn attach(&self, storage: Arc<dyn PackageInstallerStorage>) -> Result<(), String> {
        let mut endpoint = self
            .endpoint
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if endpoint.is_some() {
            return Err("PackageInstaller Storage was already attached".to_owned());
        }
        *endpoint = Some(storage);
        Ok(())
    }

    pub(crate) fn can_attach(&self) -> Result<(), String> {
        let endpoint = self
            .endpoint
            .lock()
            .map_err(|_| "PackageInstaller Storage attachment lock is poisoned".to_owned())?;
        if endpoint.is_some() {
            Err("PackageInstaller Storage was already attached".to_owned())
        } else {
            Ok(())
        }
    }

    /// Returns the attached endpoint or fails closed before any Storage operation is attempted.
    pub(crate) fn require(
        &self,
        operation: &str,
    ) -> Result<Arc<dyn PackageInstallerStorage>, String> {
        self.endpoint
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .cloned()
            .ok_or_else(|| format!("PackageInstaller Storage is not attached for {operation}"))
    }

    pub(crate) fn is_attached(&self) -> bool {
        self.endpoint
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestStorage(&'static str);

    impl PackageInstallerStorage for TestStorage {
        fn ensure_ready(&self) -> Result<(), String> {
            Err(self.0.to_owned())
        }

        fn resolve_stage_location(
            &self,
            _: i32,
            _: &NativeInstallSessionParams,
        ) -> Result<Option<StageLocation>, String> {
            Err("unexpected test Storage call".to_owned())
        }

        fn resolved_base_code_path(
            &self,
            _: i32,
            _: Option<&StageLocation>,
        ) -> Result<Option<String>, String> {
            Err("unexpected test Storage call".to_owned())
        }

        fn ensure_stage(&self, _: &StageLeaseRequest) -> Result<StageLeaseReceipt, String> {
            Err("unexpected test Storage call".to_owned())
        }

        fn discard_stage_receipt(&self, _: StageLeaseReceipt) -> Result<(), String> {
            Err("unexpected test Storage call".to_owned())
        }

        fn open_write(
            &self,
            _: StageWriteRequest,
            _: Box<dyn FnOnce(Result<(), String>) + Send>,
        ) -> Result<OpenedStageWrite, StageWriteFailure> {
            Err("unexpected test Storage call".to_owned().into())
        }

        fn stage_file(
            &self,
            _: StageWriteRequest,
            _: &ParcelFileDescriptor,
            _: bool,
        ) -> Result<(), StageWriteFailure> {
            Err("unexpected test Storage call".to_owned().into())
        }

        fn stage_via_hard_link(&self, _: &StageLease, _: &str) -> Result<(), String> {
            Err("unexpected test Storage call".to_owned())
        }

        fn open_read(&self, _: &StageLease, _: &str) -> Result<ParcelFileDescriptor, String> {
            Err("unexpected test Storage call".to_owned())
        }

        fn list_stage(&self, _: &StageLease) -> Result<Vec<String>, String> {
            Err("unexpected test Storage call".to_owned())
        }

        fn create_remove_marker(&self, _: &StageLease, _: &str) -> Result<(), String> {
            Err("unexpected test Storage call".to_owned())
        }

        fn remove_path(&self, _: &StageLease, _: &str) -> Result<(), String> {
            Err("unexpected test Storage call".to_owned())
        }

        fn enumerate_validation_files(
            &self,
            _: &StageLease,
        ) -> Result<Vec<PackageInstallerValidationFile>, PackageInstallerValidationStorageError>
        {
            Err(
                PackageInstallerValidationStorageError::AuthorityUnavailable(
                    "unexpected test Storage call".to_owned(),
                ),
            )
        }

        fn revalidate_validation_file(
            &self,
            _: &mut PackageInstallerValidationFile,
        ) -> Result<(), PackageInstallerValidationStorageError> {
            Err(
                PackageInstallerValidationStorageError::AuthorityUnavailable(
                    "unexpected test Storage call".to_owned(),
                ),
            )
        }

        fn rename_validation_file(
            &self,
            _: &mut PackageInstallerValidationFile,
            _: &str,
        ) -> Result<(), PackageInstallerValidationStorageError> {
            Err(
                PackageInstallerValidationStorageError::AuthorityUnavailable(
                    "unexpected test Storage call".to_owned(),
                ),
            )
        }

        fn write_validation_sidecar(
            &self,
            _: &StageLease,
            _: &str,
            _: &[u8],
        ) -> Result<PackageInstallerValidationFile, PackageInstallerValidationStorageError>
        {
            Err(
                PackageInstallerValidationStorageError::AuthorityUnavailable(
                    "unexpected test Storage call".to_owned(),
                ),
            )
        }

        fn open_inherited_validation_source(
            &self,
            _: &str,
        ) -> Result<PackageInstallerInheritedFileSource, PackageInstallerValidationStorageError>
        {
            Err(
                PackageInstallerValidationStorageError::AuthorityUnavailable(
                    "unexpected test Storage call".to_owned(),
                ),
            )
        }

        fn materialize_inherited_validation_file(
            &self,
            _: &StageLease,
            _: &PackageInstallerInheritedFileSource,
            _: &str,
            _: PackageInstallerInheritedMaterialization,
        ) -> Result<PackageInstallerMaterializedInheritedFile, PackageInstallerValidationStorageError>
        {
            Err(
                PackageInstallerValidationStorageError::AuthorityUnavailable(
                    "unexpected test Storage call".to_owned(),
                ),
            )
        }

        fn reconcile_stages(
            &self,
            _: Option<&str>,
            _: Vec<StageLeaseRequest>,
        ) -> Result<Vec<StageLeaseReceipt>, String> {
            Err("unexpected test Storage call".to_owned())
        }

        fn free_stage_dirs(
            &self,
            _: Option<&str>,
            _: Vec<StageLeaseRequest>,
        ) -> Result<(), String> {
            Err("unexpected test Storage call".to_owned())
        }

        fn release_stage_lease(&self, _: StageLease) -> Result<(), String> {
            Err("unexpected test Storage call".to_owned())
        }

        fn remove_stage(&self, _: i32, _: StageLease) -> Result<(), String> {
            Err("unexpected test Storage call".to_owned())
        }
    }

    #[test]
    fn storage_attachment_is_required_and_exact_once() {
        let attachment = LatePackageInstallerStorage::default();
        assert!(attachment.require("test").is_err());

        attachment.attach(Arc::new(TestStorage("first"))).unwrap();
        assert!(attachment.is_attached());
        assert_eq!(
            attachment.require("test").unwrap().ensure_ready(),
            Err("first".to_owned())
        );
        assert!(attachment
            .attach(Arc::new(TestStorage("replacement")))
            .is_err());
        assert_eq!(
            attachment.require("test").unwrap().ensure_ready(),
            Err("first".to_owned())
        );
    }
}
