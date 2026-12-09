// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder transport and owner-thread/effect integration for PackageInstaller.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::persistence::{SessionSnapshot, SessionStore};
use super::streaming::{
    IncrementalInstallFinalizationCapability, PackageInstallerStreamingExecutor,
};
use super::storage::{LatePackageInstallerStorage, PackageInstallerStorage, StageWriteFailure};
use super::state::{
    AuthorityUpdate, DataLoaderPreparationResult, DataLoaderReleaseReason,
    InstallCompletion, InstallerWork, InstallerWorkResult, NativePackageInstallerAuthority,
    PackageInstallerEnvironment, PackageInstallerInstallVolumeCallerContext,
    PackageSessionCommitEvent, PersistMode, ReadyStagedApexSession, SessionEvent,
    SessionEventKind, SessionInstallWork, SessionSetWork, StageLease, StageLeaseAcquire,
    StageLeaseReceipt, StageLeaseRequest, StageLocation, StageWritePermit,
    INSTALL_FAILED_INTERNAL_ERROR, INVALID_SESSION_ID, MAX_APP_METADATA_BYTES,
    resolve_install_volume,
};
use binder::{
    BinderFeatures, DeathRecipient, ExceptionCode, IBinder, Interface, ParcelFileDescriptor,
    SpIBinder, Status, StatusCode, Strong,
};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::INativeInstallConstraintsCallback::INativeInstallConstraintsCallback;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::INativeChecksumsReadyCallback::INativeChecksumsReadyCallback;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::INativePackageInstaller::{BnNativePackageInstaller, INativePackageInstaller};
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::INativePackageInstallerCallback::INativePackageInstallerCallback;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::INativePackageInstallerSession::{
    BnNativePackageInstallerSession, INativePackageInstallerSession,
    CHECKSUM_START_ERROR_FILE_NOT_FOUND, CHECKSUM_START_ERROR_OWNER_UNAVAILABLE,
};
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::INativePackageInstallerStatusCallback::INativePackageInstallerStatusCallback;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeApkChecksum::NativeApkChecksum;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeChecksum::NativeChecksum;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeDataLoaderParams::NativeDataLoaderParams;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallConstraints::NativeInstallConstraints;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallResult::NativeInstallResult;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallSessionInfo::NativeInstallSessionInfo;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallSessionParams::NativeInstallSessionParams;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallationFile::NativeInstallationFile;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativePreapprovalDetails::NativePreapprovalDetails;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeTrustedInstaller::NativeTrustedInstaller;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub const APP_METADATA_FILE_NAME: &str = "app.metadata";

/// Existing PackageInstaller/IoThread scheduling boundary. Implementations attach to the AOSP
/// owner loopers and must not create a process-global replacement queue.  `post` must preserve
/// FIFO and remain available after service publication; an implementation may not substitute a
/// Binder thread or a fallback executor when its owner looper is unavailable.
pub trait PackageInstallerScheduler: Send + Sync {
    fn is_owner_thread(&self) -> bool;
    fn post(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), String>;
    /// Runs one boot/lifecycle barrier on PackageInstaller's existing Handler and returns only
    /// after it completes. Implementations must execute inline when already on that Handler to
    /// avoid self-deadlock; they may not create a fallback thread.
    fn run_sync(&self, task: Box<dyn FnOnce() -> Result<(), String> + Send>) -> Result<(), String>;
    /// Attaches to AOSP IoThread's coalescing settings writer. Implementations must serialize
    /// snapshots and must never allow an older queued snapshot to overwrite a newer one.
    fn schedule_persist(
        &self,
        store: Arc<SessionStore>,
        snapshot: SessionSnapshot,
    ) -> Result<(), String>;
    /// Runs API-34 `RequestThrottle.runNow()` on the calling thread. The implementation shares
    /// request/commit/retry state with `schedule_persist`, so an older queued write cannot replace
    /// this snapshot and a failed write receives the same IoThread exponential retry policy.
    fn persist_now(
        &self,
        store: Arc<SessionStore>,
        snapshot: SessionSnapshot,
    ) -> Result<(), String>;
}

struct OwnerStreamingExecutor {
    scheduler: Arc<dyn PackageInstallerScheduler>,
}

impl PackageInstallerStreamingExecutor for OwnerStreamingExecutor {
    fn post(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        self.scheduler.post(task)
    }
}

/// API-34 trust policy for installer-provided checksums. `TrustAll` is the public API's sentinel
/// list translated to Binder null, while `TrustNone` is translated to a present empty list.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TrustedInstallerPolicy {
    TrustAll,
    TrustNone,
    Certificates(Vec<Vec<u8>>),
}

/// Converts AIDL's nullable parcelable-array shape without collapsing API-34's two sentinels.
///
/// Rust AIDL represents a nullable `NativeTrustedInstaller[]` as an optional slice whose
/// parcelable elements are themselves optional. A null element is neither of the public
/// sentinels nor a certificate, so reject it instead of silently turning it into TRUST_NONE.
fn trusted_installer_policy(
    trusted_installers: Option<&[Option<NativeTrustedInstaller>]>,
) -> binder::Result<TrustedInstallerPolicy> {
    match trusted_installers {
        None => Ok(TrustedInstallerPolicy::TrustAll),
        Some([]) => Ok(TrustedInstallerPolicy::TrustNone),
        Some(installers) => installers
            .iter()
            .map(|installer| {
                installer
                    .as_ref()
                    .map(|installer| installer.certificateDer.clone())
                    .ok_or_else(|| {
                        illegal_argument("trusted installer certificate must not be null")
                    })
            })
            .collect::<binder::Result<Vec<_>>>()
            .map(TrustedInstallerPolicy::Certificates),
    }
}

/// Typed failures which can reject checksum work before PackageManagerBg accepts it. These remain
/// distinct on the owner-specific Binder surface; calculation failures after acceptance are part
/// of Package's asynchronous checksum semantics.
pub use native_framework::native_package_installer_client::PackageChecksumStartError;

/// Immutable Package-owned checksum computation request.
pub struct PackageChecksumRequest {
    /// Storage-owned session stage containing the requested file.
    pub stage: StageLease,
    /// Validated external filename inside `stage`.
    pub name: String,
    /// Initiating or recorded installer package used for signing trust.
    pub installer_package: Option<String>,
    /// Optional checksum type mask.
    pub optional: i32,
    /// Required checksum type mask.
    pub required: i32,
    /// Exact API-34 trust policy for installer-provided checksum identity.
    pub trusted_installer_policy: TrustedInstallerPolicy,
}

/// The only op-package shape used by API-34's PackageInstallerSession: its service is built from
/// SystemServer's `mSystemContext`, whose platform LoadedApk package is `android`.  This is not
/// the installer package and callers cannot substitute a package string into a write request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PackageInstallerSystemContextOpPackage {
    Android,
}

impl PackageInstallerSystemContextOpPackage {
    fn as_str(self) -> &'static str {
        match self {
            Self::Android => "android",
        }
    }
}

/// Explicit allocation facts frozen by PackageInstaller under the session lock and at the Binder
/// boundary.  The type is private so a consumer cannot manufacture or replace these facts; the
/// public request accessors let Storage validate every field against the supplied lease.
#[derive(Clone, Debug, Eq, PartialEq)]
struct StageWriteAllocationFacts {
    session_id: i32,
    session_generation: u64,
    lease_generation: u64,
    storage_generation: u64,
    lease_owner_uid: i32,
    calling_uid: i32,
    op_package: PackageInstallerSystemContextOpPackage,
    storage_allocate_flags: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StageWriteRequest {
    pub lease: StageLease,
    pub writer_generation: u64,
    pub name: String,
    pub offset_bytes: i64,
    pub length_bytes: i64,
    pub mode: u32,
    allocation: StageWriteAllocationFacts,
}

impl StageWriteRequest {
    fn from_stage_write_permit(
        permit: StageWritePermit,
        writer_generation: u64,
        name: String,
        offset_bytes: i64,
        length_bytes: i64,
        mode: u32,
        calling_uid: i32,
    ) -> Self {
        let lease = permit.lease;
        Self {
            allocation: StageWriteAllocationFacts {
                session_id: lease.request.session_id,
                session_generation: lease.request.session_generation,
                lease_generation: lease.lease_generation,
                storage_generation: lease.storage_generation,
                lease_owner_uid: lease.request.installer_uid,
                calling_uid,
                op_package: PackageInstallerSystemContextOpPackage::Android,
                storage_allocate_flags: permit.storage_allocate_flags,
            },
            lease,
            writer_generation,
            name,
            offset_bytes,
            length_bytes,
            mode,
        }
    }

    /// Exact session identity frozen with the allocation decision.
    pub fn allocation_session_id(&self) -> i32 {
        self.allocation.session_id
    }

    /// Exact runtime session incarnation frozen with the allocation decision.
    pub fn allocation_session_generation(&self) -> u64 {
        self.allocation.session_generation
    }

    /// Exact Storage capability incarnation frozen with the allocation decision.
    pub fn allocation_lease_generation(&self) -> u64 {
        self.allocation.lease_generation
    }

    /// Exact mounted Storage generation frozen with the allocation decision.
    pub fn allocation_storage_generation(&self) -> u64 {
        self.allocation.storage_generation
    }

    /// Owner UID of the exact lease against which the write was authorized.
    pub fn allocation_lease_owner_uid(&self) -> i32 {
        self.allocation.lease_owner_uid
    }

    /// UID captured from the inbound write Binder transaction before any identity clearance.
    pub fn allocation_calling_uid(&self) -> i32 {
        self.allocation.calling_uid
    }

    /// API-34 `mContext.getOpPackageName()` for PackageInstaller's SystemServer context.
    pub fn allocation_op_package_name(&self) -> &'static str {
        self.allocation.op_package.as_str()
    }

    /// API-34 `InstallLocationUtils.translateAllocateFlags()` output in StorageManager's flag
    /// domain. This is only `0` or `StorageManager.FLAG_ALLOCATE_AGGRESSIVE` (`1`).
    pub fn storage_allocate_flags(&self) -> i32 {
        self.allocation.storage_allocate_flags
    }

    /// Storage must invoke this before performing allocation. It is intentionally pure: no
    /// mutable PackageInstaller session state or ambient Binder identity is consulted.
    pub fn validate_allocation_facts(&self) -> Result<(), String> {
        if self.allocation.session_id != self.lease.request.session_id
            || self.allocation.session_generation != self.lease.request.session_generation
            || self.allocation.lease_generation != self.lease.lease_generation
            || self.allocation.storage_generation != self.lease.storage_generation
            || self.allocation.lease_owner_uid != self.lease.request.installer_uid
        {
            return Err(
                "PackageInstaller write allocation facts do not match the Storage lease".to_owned(),
            );
        }
        if self.allocation.calling_uid < 0
            || (self.allocation.calling_uid != super::state::ROOT_UID
                && self.allocation.calling_uid != self.allocation.lease_owner_uid)
        {
            return Err(
                "PackageInstaller write allocation caller does not own the Storage lease"
                    .to_owned(),
            );
        }
        if self.allocation.op_package != PackageInstallerSystemContextOpPackage::Android
            || !matches!(self.allocation.storage_allocate_flags, 0 | 1)
        {
            return Err("invalid PackageInstaller write allocation facts".to_owned());
        }
        Ok(())
    }
}

/// Storage-owned revocation edge for one openWrite descriptor or FileBridge. Every method must be
/// idempotent; PackageInstaller invokes `revoke` on abandon, terminal failure, session-Binder
/// death, and shutdown without holding its session/runtime locks.
pub trait StageWriteControl: Send + Sync {
    fn fsync(&self) -> Result<(), String>;
    fn close(&self) -> Result<(), String>;
    fn revoke(&self) -> Result<(), String>;
}

pub struct OpenedStageWrite {
    pub client_fd: ParcelFileDescriptor,
    pub control: Arc<dyn StageWriteControl>,
}

/// PackageInstaller-owned one-shot acknowledgement consumed by Package's replacement dispatch.
///
/// Package supplies a narrow adapter at its install boundary; this callback deliberately lives
/// with the session/result authority and exposes no Package registry or Package-owned type.
pub trait PackageInstallerNoKillInstallObserver: Send + Sync + 'static {
    fn on_package_replaced_received(&self, package_name: &str) -> Result<(), String>;
}

/// PackageInstaller-owned capability supplied to one real Package install request.
///
/// Package's install authority may register this observer only after the matching leaf has
/// succeeded as a replacement with effective `killApp == false`, and must do so before handing
/// replacement dispatch to D03. It then lists the same `session_id` in
/// [`InstallCompletion::pending_no_kill_observer_session_ids`]. All other paths drop the unused
/// capability. PackageInstaller retains the install result until Package consumes the observer
/// through its API-34 `mNoKillInstallObservers` endpoint.
pub struct PackageInstallerNoKillInstallObserverRegistration {
    session_id: i32,
    user_id: i32,
    installer_uid: i32,
    original_installer_uid: i32,
    generation: u64,
    package_name: String,
    observer: Arc<dyn PackageInstallerNoKillInstallObserver>,
}

/// Boot facts captured by system_server at API-34's single
/// `restoreAndApplyStagedSessionIfNeeded()` call.
///
/// PackageInstaller does not derive or cache either value. `is_device_upgrading` is the Package
/// owner fact passed by PMS, while `boot_completed` is the live `sys.boot_completed` property
/// consumed by StagingManager before it mutates a recovered session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StagedRestoreBootFacts {
    pub is_device_upgrading: bool,
    pub boot_completed: bool,
}

/// One root in the authoritative recovered staged-session batch.
///
/// The immutable session set is moved directly from PackageInstaller's current generation. The
/// observer capabilities are the same per-leaf capabilities used by ordinary Package installs;
/// StagingManager passes them to Package's one restore-install authority without retaining them.
pub struct StagedSessionRestoreBatchEntry {
    pub sessions: SessionSetWork,
    pub no_kill_observers: Vec<PackageInstallerNoKillInstallObserverRegistration>,
}

/// The sole API-34 boot restore invocation handed to StagingManager.
pub struct StagedSessionRestoreBatch {
    pub generation: u64,
    pub boot: StagedRestoreBootFacts,
    pub entries: Vec<StagedSessionRestoreBatchEntry>,
}

/// One authoritative outcome for every root supplied in [`StagedSessionRestoreBatch`].
#[derive(Clone, Debug)]
pub enum StagedSessionRestoreOutcome {
    /// StagingManager completed Package's staged restore-install path for this root.
    Applied {
        root_session_id: i32,
        completion: InstallCompletion,
    },
    /// StagingManager applied the exact API-34 failure to this root.
    Failed {
        root_session_id: i32,
        error_code: i32,
        message: String,
    },
    /// The recovered root was not ready; verification resumes only after BOOT_COMPLETED.
    DeferredVerification { root_session_id: i32 },
    /// `sys.boot_completed` was already true, so API 34 returns without resuming this root.
    BootCompletedUnchanged { root_session_id: i32 },
    /// A batch-wide checkpoint abort or reboot left this root unchanged, matching API 34's early
    /// return rather than fabricating an install failure for it.
    TerminalActionUnchanged { root_session_id: i32 },
}

/// Cross-owner terminal action already issued by StagingManager during batch recovery.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StagedSessionRestoreTerminalAction {
    None,
    AbortRequested,
    RebootRequested,
}

/// Complete StagingManager response for one batch generation.
#[derive(Clone, Debug)]
pub struct StagedSessionRestoreBatchResult {
    pub generation: u64,
    pub outcomes: Vec<StagedSessionRestoreOutcome>,
    pub terminal_action: StagedSessionRestoreTerminalAction,
}

impl PackageInstallerNoKillInstallObserverRegistration {
    pub fn session_id(&self) -> i32 {
        self.session_id
    }

    pub fn user_id(&self) -> i32 {
        self.user_id
    }

    /// The session owner UID which API 34 passes into `InstallingSession` as the installer UID.
    pub fn installer_uid(&self) -> i32 {
        self.installer_uid
    }

    pub fn original_installer_uid(&self) -> i32 {
        self.original_installer_uid
    }

    /// Runtime-only generation preventing an acknowledgement from completing another install.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    pub fn observer(&self) -> Arc<dyn PackageInstallerNoKillInstallObserver> {
        self.observer.clone()
    }
}

/// Narrow non-Storage effects that remain with Package verification/install, apexd/DataLoader,
/// PendingIntent/UI, and D03 broadcast consumers.  D05 stage operations below retain
/// fail-closed compatibility defaults only so an existing Package-owned adapter need not be
/// rebuilt atomically; production PackageInstaller calls the separately attached
/// [`PackageInstallerStorage`] authority for every one of them.  Each operation names the real
/// owner and receives an immutable D02 snapshot; there is intentionally no generic `execute`
/// escape hatch and no callback into mutable PackageInstaller state.
pub trait PackageInstallerEffects: Send + Sync {
    /// Mandatory final staged-restore barrier. Operation-specific UI and constraint consumers
    /// remain late and fail only their own calls.
    fn ensure_ready(&self) -> Result<(), String>;
    /// Readiness needed before session-file recovery, expiry, and committed-staged aborts.
    fn ensure_system_ready(&self) -> Result<(), String> {
        self.ensure_ready()
    }
    /// Readiness needed by the final PMS staged-session restoration phase. An empty recovered
    /// root set still enters StagingManager, but cannot execute Package install, verification,
    /// streaming, or D03 session effects.
    fn ensure_staged_restore_ready(&self, has_staged_roots: bool) -> Result<(), String> {
        let _ = has_staged_roots;
        self.ensure_ready()
    }
    /// Cancels DataLoader/Incremental generations and releases external owner capabilities before
    /// PackageInstaller's Handler quits. It must be idempotent.
    fn shutdown(&self) -> Result<(), String>;
    fn normalize_icon(&self, icon_png: &[u8]) -> Result<Vec<u8>, String>;
    /// Compatibility-only D05 stage method.  Production calls the late-attached
    /// [`PackageInstallerStorage`] endpoint instead.
    fn ensure_stage(&self, _: &StageLeaseRequest) -> Result<StageLeaseReceipt, String> {
        Err("PackageInstaller Storage must be attached for ensure_stage".to_owned())
    }
    fn discard_stage_receipt(&self, _: StageLeaseReceipt) -> Result<(), String> {
        Err("PackageInstaller Storage must be attached for discard_stage_receipt".to_owned())
    }
    /// Compatibility-only D05 stage method.  The production adapter must receive this request
    /// through [`PackageInstallerStorage`] so it cannot be supplied by a Package composite.
    fn open_write(
        &self,
        _: StageWriteRequest,
        _: Box<dyn FnOnce(Result<(), String>) + Send>,
    ) -> Result<OpenedStageWrite, String> {
        Err("PackageInstaller Storage must be attached for open_write".to_owned())
    }
    fn stage_file(
        &self,
        _: StageWriteRequest,
        _: &ParcelFileDescriptor,
        _: bool,
    ) -> Result<(), String> {
        Err("PackageInstaller Storage must be attached for stage_file".to_owned())
    }
    fn stage_via_hard_link(&self, _: &StageLease, _: &str) -> Result<(), String> {
        Err("PackageInstaller Storage must be attached for stage_via_hard_link".to_owned())
    }
    fn open_read(&self, _: &StageLease, _: &str) -> Result<ParcelFileDescriptor, String> {
        Err("PackageInstaller Storage must be attached for open_read".to_owned())
    }
    fn list_stage(&self, _: &StageLease) -> Result<Vec<String>, String> {
        Err("PackageInstaller Storage must be attached for list_stage".to_owned())
    }
    fn create_remove_marker(&self, _: &StageLease, _: &str) -> Result<(), String> {
        Err("PackageInstaller Storage must be attached for create_remove_marker".to_owned())
    }
    fn remove_path(&self, _: &StageLease, _: &str) -> Result<(), String> {
        Err("PackageInstaller Storage must be attached for remove_path".to_owned())
    }
    fn verify_checksum_signature(
        &self,
        checksums: &[NativeChecksum],
        signature: &[u8],
    ) -> Result<(), String>;
    /// Package owner's exact staged-file checksum path, including installer signing trust and
    /// required/optional type masks. Package accepts the request synchronously, runs it on
    /// PackageManagerBg, and invokes `completion` exactly once directly from that owner boundary.
    fn request_checksums(
        &self,
        request: PackageChecksumRequest,
        completion: Box<dyn FnOnce(Vec<NativeApkChecksum>) + Send>,
    ) -> Result<(), PackageChecksumStartError>;
    fn reconcile_stages(
        &self,
        _: Option<&str>,
        _: Vec<StageLeaseRequest>,
    ) -> Result<Vec<StageLeaseReceipt>, String> {
        Err("PackageInstaller Storage must be attached for reconcile_stages".to_owned())
    }
    fn release_stage_lease(&self, _: StageLease) -> Result<(), String> {
        Err("PackageInstaller Storage must be attached for release_stage_lease".to_owned())
    }

    /// Canonical DataLoader/Incremental stream preparation boundary. Streaming implementations
    /// use the existing DataLoader manager client and the API-34 bind -> get -> create -> start ->
    /// prepareImage protocol with canonical params/files/control, destroying/unbinding the regular
    /// loader before completing Ready or Failed. Unavailable keeps the session retryable.
    /// Incremental implementations call the mature IncrementalFileStorages/IncrementalService
    /// owner through its pure-native ABI; they must not reproduce the IncFS FSM here.
    fn prepare_data_loader(
        &self,
        sessions: SessionSetWork,
        generation: u64,
        progress: Arc<dyn Fn(i32, f32) + Send + Sync>,
        fatal: Arc<dyn Fn(i32, String) + Send + Sync>,
        system_unrecoverable: Arc<dyn Fn(i32) + Send + Sync>,
        completion: Box<dyn FnOnce(DataLoaderPreparationResult) + Send>,
    ) -> Result<(), String>;
    /// Exact-once terminal release. Complete and abandon/failure/death/expiry use the frozen
    /// Incremental finalize ABI for the exact generation. A still-active regular generation is
    /// cancelled through the canonical manager's one unbind edge.
    fn release_data_loader(
        &self,
        session: SessionInstallWork,
        reason: DataLoaderReleaseReason,
    ) -> Result<(), String>;
    /// Retains PackageInstaller's real Incremental session handle for the exact IMAGE_READY
    /// generation. Implementations forward to the existing streaming adapter and return `None`
    /// for every non-Incremental session.
    fn incremental_finalization_capability(
        &self,
        session_id: i32,
        generation: u64,
    ) -> Result<Option<IncrementalInstallFinalizationCapability>, String>;
    /// IncFS counterpart of D05's generated-sidecar operation. It must use the already retained
    /// IMAGE_READY Incremental session handle, never reopen an IncFS stage as regular storage.
    fn make_incremental_validation_file(
        &self,
        session_id: i32,
        name: &str,
        content: &[u8],
        mode: i32,
    ) -> Result<(), String> {
        let _ = (session_id, name, content, mode);
        Err("PackageInstaller Incremental validation owner is not attached".to_owned())
    }
    /// IncFS counterpart of inherited-file materialization, using the live generation handle and
    /// the D05-resolved relative source/target bases already owned by the streaming adapter.
    fn make_incremental_validation_link(
        &self,
        session_id: i32,
        relative_path: &str,
    ) -> Result<bool, String> {
        let _ = (session_id, relative_path);
        Err("PackageInstaller Incremental validation owner is not attached".to_owned())
    }
    /// Package's DeletePackageHelper spelling for a system DataLoader which becomes
    /// unrecoverable after its image was already accepted.
    fn on_system_data_loader_unrecoverable(
        &self,
        session: SessionInstallWork,
    ) -> Result<(), String>;
    /// Verification owner, including verifier/DataLoader policy.  It must not install.
    fn verify_session(
        &self,
        sessions: SessionSetWork,
        completion: Box<dyn FnOnce(Result<(), (i32, String)>) + Send>,
    ) -> Result<(), String>;
    /// Package installer owner for a non-staged session set. Every Incremental leaf carries its
    /// retained generation-bound finalization capability; Package must call `handoff` with the
    /// final code path at its doRename transaction and may call `complete`/`cancel` only at the
    /// matching terminal edge.
    fn install_session(
        &self,
        sessions: SessionSetWork,
        no_kill_observers: Vec<PackageInstallerNoKillInstallObserverRegistration>,
        completion: Box<dyn FnOnce(Result<InstallCompletion, (i32, String)>) + Send>,
    ) -> Result<(), String>;
    /// StagingManager/apexd recovery of a committed staged session set, with the same per-leaf
    /// Incremental finalization contract as `install_session`.
    fn restore_staged_session(
        &self,
        sessions: SessionSetWork,
        no_kill_observers: Vec<PackageInstallerNoKillInstallObserverRegistration>,
        completion: Box<dyn FnOnce(Result<InstallCompletion, (i32, String)>) + Send>,
    ) -> Result<(), String>;
    /// API-34 boot recovery is one synchronous StagingManager batch, not a collection of
    /// independent per-root installs. Production overrides this method. The default preserves
    /// source compatibility for non-production decorators while failing closed if one is
    /// accidentally installed in the boot graph.
    fn restore_staged_sessions(
        &self,
        _batch: StagedSessionRestoreBatch,
        _completion: Box<dyn FnOnce(Result<StagedSessionRestoreBatchResult, String>) + Send>,
    ) -> Result<(), String> {
        Err("PackageInstaller staged restore requires the production batch authority".to_owned())
    }
    fn on_staged_boot_completed(
        &self,
        _deferred_session_ids: Vec<i32>,
    ) -> Result<Vec<i32>, String> {
        Err(
            "PackageInstaller BOOT_COMPLETED requires the production StagingManager authority"
                .to_owned(),
        )
    }
    /// Existing PackageInstaller UI / PendingIntent owner; it returns only whether user action
    /// is still required.  UI itself is not reimplemented here.
    fn request_preapproval(
        &self,
        session: SessionInstallWork,
        details: NativePreapprovalDetails,
        completion: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String>;
    /// StagingManager's durable abort of a committed staged session.  It runs before storage
    /// cleanup and is synchronous at the PackageInstaller owner boundary, matching AOSP's
    /// abandon path after it clears Binder identity.
    fn abort_staged_session(&self, session_id: i32, stages: Vec<StageLease>) -> Result<(), String>;
    /// Compatibility-only D05 cleanup method; production uses the late Storage attachment.
    fn remove_stage(&self, _: i32, _: StageLease) -> Result<(), String> {
        Err("PackageInstaller Storage must be attached for remove_stage".to_owned())
    }
    /// Durable D02 -> D03 handoff.  Return only after D03 has accepted the event for its own
    /// ordered queue; D03 owns all broadcast dispatch and receiver behavior.
    fn handoff_package_session_committed(
        &self,
        event: PackageSessionCommitEvent,
    ) -> Result<(), String>;
    /// Package owner uninstall result path.  The Package owner must atomically emit its D02
    /// package-removal fact to D03 before invoking this completion; PackageInstaller never
    /// fabricates a removal broadcast from a status callback.
    #[allow(clippy::too_many_arguments)]
    fn uninstall(
        &self,
        package_name: String,
        version_code: i64,
        caller_package: String,
        flags: i32,
        user_id: i32,
        calling_uid: i32,
        silent: bool,
        existing_only: bool,
        completion: Box<dyn FnOnce(NativeInstallResult) + Send>,
    ) -> Result<(), String>;
    /// Package owner existing-install path, including its real D02 -> D03 package-change
    /// handoff before completion.
    #[allow(clippy::too_many_arguments)]
    fn install_existing(
        &self,
        package_name: String,
        install_flags: i32,
        install_reason: i32,
        user_id: i32,
        calling_uid: i32,
        install_restricted: bool,
        allowlisted_permissions: Vec<String>,
        completion: Box<dyn FnOnce(NativeInstallResult) + Send>,
    ) -> Result<(), String>;
    /// Package/DeviceConfig constraint evaluation path.
    fn check_install_constraints(
        &self,
        request_id: u64,
        package_names: Vec<String>,
        constraints: NativeInstallConstraints,
        timeout_millis: i64,
        completion: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String>;
}

/// Read-only PackageInstaller authority edge consumed by PackageManagerNative/StagingManager.
///
/// The implementation owns neither a parser nor a registry: every query takes a fresh projection
/// of PackageInstallerService's restored `mSessions` equivalent. This is deliberately separate
/// from [`PackageInstallerEffects`], whose StagingManager callbacks perform external work.
pub trait PackageInstallerStagedSessionSource: Send + Sync {
    /// Returns ready staged roots containing APEX, or fails closed until the one authoritative
    /// `install_sessions.xml` restore and the final PMS staged-session reconciliation have
    /// completed.
    fn ready_staged_apex_sessions(&self) -> Result<Vec<ReadyStagedApexSession>, String>;
}

/// PackageManager's private low-storage edge into its one nested PackageInstallerService.
///
/// This is an in-process owner-specific capability, matching API 34's direct PMS call. It is not
/// a Binder service and exposes neither the session registry nor a generic cleanup primitive.
pub trait PackageInstallerLowStorageSource: Send + Sync {
    /// Abandons obsolete sessions and reclaims unclaimed stages on the exact private volume.
    fn free_stage_dirs(&self, volume_uuid: Option<&str>) -> Result<(), String>;
}

/// Payload-free edge from PackageInstaller's sole session authority to PackageManagerNative's
/// staged-APEX observer facade. Implementations must query [`PackageInstallerStagedSessionSource`]
/// when invoked; they may not retain a session snapshot supplied by this producer.
pub trait PackageInstallerStagedApexTransitionObserver: Send + Sync {
    fn on_staged_apex_transition(&self) -> Result<(), String>;
}

struct StagedSessionSource {
    inner: Weak<ServiceInner>,
}

impl PackageInstallerStagedSessionSource for StagedSessionSource {
    fn ready_staged_apex_sessions(&self) -> Result<Vec<ReadyStagedApexSession>, String> {
        let inner = self
            .inner
            .upgrade()
            .ok_or_else(|| "PackageInstaller staged-session authority was released".to_owned())?;
        if !inner.ready.load(Ordering::Acquire) {
            return Err("PackageInstaller staged-session authority is not system-ready".to_owned());
        }
        if inner.shutting_down.load(Ordering::Acquire) {
            return Err("PackageInstaller staged-session authority is shutting down".to_owned());
        }
        Ok(inner.authority.ready_staged_apex_sessions())
    }
}

/// One observer-list entry. Duplicate registrations intentionally receive independent entries,
/// matching API-34 StagingManager's list behavior. Dropping or explicitly unregistering this
/// handle removes only this entry; dropping the observer itself is detected through its Weak.
#[must_use = "retain the registration for as long as staged-APEX transitions are required"]
pub struct StagedApexTransitionRegistration {
    inner: Weak<ServiceInner>,
    id: u64,
    registered: bool,
}

impl StagedApexTransitionRegistration {
    pub fn unregister(mut self) {
        self.unregister_inner();
    }

    fn unregister_inner(&mut self) {
        if !self.registered {
            return;
        }
        self.registered = false;
        if let Some(inner) = self.inner.upgrade() {
            inner.runtime().staged_apex_observers.remove(&self.id);
        }
    }
}

impl Drop for StagedApexTransitionRegistration {
    fn drop(&mut self) {
        self.unregister_inner();
    }
}

/// Original BroadcastCookie. The predicate is the actual original caller's closure, not a
/// cached profile list or a second LauncherApps callback transport.
pub type PackageInstallerUserPredicate =
    Arc<dyn Fn(i32) -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> + Send + Sync>;

struct CallbackCookie {
    calling_uid: i32,
    user_check: PackageInstallerUserPredicate,
}

struct StatusRegistration {
    id: u64,
    callback: Strong<dyn INativePackageInstallerStatusCallback>,
    binder: SpIBinder,
    death: Option<DeathRecipient>,
}

struct NoKillInstallCompletionState {
    result: Option<Result<InstallCompletion, (i32, String)>>,
    pending_session_ids: Option<BTreeSet<i32>>,
    acknowledged_session_ids: BTreeSet<i32>,
    dispatch: Option<Box<dyn FnOnce(Result<InstallCompletion, (i32, String)>) + Send + 'static>>,
}

struct NoKillInstallCompletionCoordinator {
    generation: u64,
    candidates: BTreeMap<i32, String>,
    state: Mutex<NoKillInstallCompletionState>,
}

impl NoKillInstallCompletionCoordinator {
    fn new(
        generation: u64,
        candidates: BTreeMap<i32, String>,
        dispatch: Box<dyn FnOnce(Result<InstallCompletion, (i32, String)>) + Send + 'static>,
    ) -> Self {
        Self {
            generation,
            candidates,
            state: Mutex::new(NoKillInstallCompletionState {
                result: None,
                pending_session_ids: None,
                acknowledged_session_ids: BTreeSet::new(),
                dispatch: Some(dispatch),
            }),
        }
    }

    fn record_result(
        &self,
        result: Result<InstallCompletion, (i32, String)>,
    ) -> Result<(), String> {
        let (result, pending) = match result {
            Err(error) => (Err(error), BTreeSet::new()),
            Ok(completion) => match self.validate_pending(&completion) {
                Ok(pending) => (Ok(completion), pending),
                Err(error) => (
                    Err((
                        INSTALL_FAILED_INTERNAL_ERROR,
                        format!("invalid Package no-kill install completion: {error}"),
                    )),
                    BTreeSet::new(),
                ),
            },
        };
        let ready = {
            let mut state = self.lock_state()?;
            if state.result.is_some() {
                return Err(format!(
                    "duplicate Package install completion for no-kill generation {}",
                    self.generation
                ));
            }
            state.pending_session_ids = Some(pending);
            state.result = Some(result);
            Self::take_ready(&mut state)
        };
        if let Some((dispatch, result)) = ready {
            dispatch(result);
        }
        Ok(())
    }

    fn acknowledge(&self, generation: u64, session_id: i32) -> Result<(), String> {
        if generation != self.generation || !self.candidates.contains_key(&session_id) {
            return Err("stale Package no-kill install acknowledgement".to_owned());
        }
        let ready = {
            let mut state = self.lock_state()?;
            state.acknowledged_session_ids.insert(session_id);
            Self::take_ready(&mut state)
        };
        if let Some((dispatch, result)) = ready {
            dispatch(result);
        }
        Ok(())
    }

    fn validate_pending(&self, completion: &InstallCompletion) -> Result<BTreeSet<i32>, String> {
        let mut pending = BTreeSet::new();
        for session_id in &completion.pending_no_kill_observer_session_ids {
            if !pending.insert(*session_id) {
                return Err(format!(
                    "Package repeated no-kill observer session {session_id} in generation {}",
                    self.generation
                ));
            }
            let package_name = self.candidates.get(session_id).ok_or_else(|| {
                format!("Package reported an unissued no-kill observer for session {session_id}")
            })?;
            let installed = completion
                .sessions
                .iter()
                .find(|installed| installed.session_id == *session_id)
                .ok_or_else(|| {
                    format!(
                        "Package reported a no-kill observer without installed session {session_id}"
                    )
                })?;
            if !installed.replacing || installed.package_name.as_deref() != Some(package_name) {
                return Err(format!(
                    "Package reported a no-kill observer for non-matching session {session_id}"
                ));
            }
        }
        Ok(pending)
    }

    fn take_ready(
        state: &mut NoKillInstallCompletionState,
    ) -> Option<(
        Box<dyn FnOnce(Result<InstallCompletion, (i32, String)>) + Send + 'static>,
        Result<InstallCompletion, (i32, String)>,
    )> {
        let pending = state.pending_session_ids.as_ref()?;
        if !pending.is_subset(&state.acknowledged_session_ids) {
            return None;
        }
        Some((state.dispatch.take()?, state.result.take()?))
    }

    fn lock_state(&self) -> Result<MutexGuard<'_, NoKillInstallCompletionState>, String> {
        self.state
            .lock()
            .map_err(|_| "PackageInstaller no-kill completion lock is poisoned".to_owned())
    }
}

struct NoKillInstallObserver {
    generation: u64,
    session_id: i32,
    package_name: String,
    coordinator: Arc<NoKillInstallCompletionCoordinator>,
}

struct PreparedStagedRestoreEntry {
    entry: StagedSessionRestoreBatchEntry,
    coordinator: Arc<NoKillInstallCompletionCoordinator>,
}

#[derive(Clone, Copy)]
struct ExpectedStagedRestoreEntry {
    session_generation: u64,
    session_ready: bool,
}

/// Transient fence for API-34's one boot restore call. It retains generation IDs, callbacks and
/// immutable work only until that call completes; PackageInstaller's session authority remains
/// the sole owner of the live graph and persistence.
struct PendingStagedRestore {
    generation: u64,
    boot: StagedRestoreBootFacts,
    expected: BTreeMap<i32, ExpectedStagedRestoreEntry>,
    remaining: BTreeSet<i32>,
    prepared: BTreeMap<i32, PreparedStagedRestoreEntry>,
    coordinators: BTreeMap<i32, Arc<NoKillInstallCompletionCoordinator>>,
    effect_dispatched: bool,
    result_received: bool,
    terminal_action: StagedSessionRestoreTerminalAction,
    completion: Option<SyncSender<Result<(), String>>>,
}

impl PackageInstallerNoKillInstallObserver for NoKillInstallObserver {
    fn on_package_replaced_received(&self, package_name: &str) -> Result<(), String> {
        if package_name != self.package_name {
            return Err(format!(
                "Package no-kill acknowledgement changed session {} package from {:?} to {:?}",
                self.session_id, self.package_name, package_name
            ));
        }
        self.coordinator
            .acknowledge(self.generation, self.session_id)
    }
}

#[derive(Default)]
struct RuntimeState {
    status: BTreeMap<i32, StatusRegistration>,
    staged_apex_observers: BTreeMap<u64, Weak<dyn PackageInstallerStagedApexTransitionObserver>>,
    opening_writers: BTreeMap<u64, OpeningWriterRegistration>,
    open_writers: BTreeMap<u64, OpenWriterRegistration>,
    staged_restore: Option<PendingStagedRestore>,
    deferred_staged_verifications: BTreeMap<i32, u64>,
}

struct OpeningWriterRegistration {
    writer_generation: u64,
    transport_generation: u64,
    session_id: i32,
    session_generation: u64,
    lease_generation: u64,
    early_completion: Option<Result<(), String>>,
}

struct OpenWriterRegistration {
    writer_generation: u64,
    transport_generation: u64,
    session_id: i32,
    session_generation: u64,
    lease_generation: u64,
    control: Arc<dyn StageWriteControl>,
}

struct ServiceInner {
    authority: Arc<NativePackageInstallerAuthority>,
    store: Arc<SessionStore>,
    scheduler: Arc<dyn PackageInstallerScheduler>,
    effects: Arc<dyn PackageInstallerEffects>,
    storage: Arc<LatePackageInstallerStorage>,
    callbacks: Arc<native_framework::native_remote_callback_list::RemoteCallbackList>,
    runtime: Mutex<RuntimeState>,
    next_callback_id: AtomicU64,
    next_transport_generation: AtomicU64,
    next_writer_generation: AtomicU64,
    next_staged_restore_generation: AtomicU64,
    recovery_dispatched: AtomicBool,
    system_ready_complete: AtomicBool,
    staged_restore_dispatched: AtomicBool,
    ready: AtomicBool,
    broadcasts_ready: AtomicBool,
    shutting_down: AtomicBool,
}

impl Drop for ServiceInner {
    fn drop(&mut self) {
        let runtime = self
            .runtime
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for (_, mut registration) in std::mem::take(&mut runtime.status) {
            if let Some(mut death) = registration.death.take() {
                let _ = registration.binder.unlink_to_death(&mut death);
            }
        }
        for (_, writer) in std::mem::take(&mut runtime.open_writers) {
            let _ = writer.control.revoke();
        }
    }
}

impl ServiceInner {
    /// Clones the one late-attached D05 endpoint without holding its attachment mutex across any
    /// Storage/vold/installd work.
    fn require_storage(&self, operation: &str) -> Result<Arc<dyn PackageInstallerStorage>, String> {
        self.storage.require(operation)
    }

    fn runtime(&self) -> MutexGuard<'_, RuntimeState> {
        self.runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn snapshot(&self) -> SessionSnapshot {
        SessionSnapshot::new(self.authority.snapshot())
    }

    fn next_nonzero(counter: &AtomicU64, description: &str) -> Result<u64, String> {
        counter
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                (value != 0 && value != u64::MAX).then_some(value + 1)
            })
            .map_err(|_| format!("PackageInstaller {description} generation exhausted"))
    }

    fn next_transport_generation(&self) -> Result<u64, String> {
        Self::next_nonzero(&self.next_transport_generation, "session Binder")
    }

    fn next_writer_generation(&self) -> Result<u64, String> {
        Self::next_nonzero(&self.next_writer_generation, "open writer")
    }

    fn begin_open_writer_registration(
        &self,
        registration: OpeningWriterRegistration,
    ) -> Result<(), String> {
        let writer_generation = registration.writer_generation;
        if self.shutting_down.load(Ordering::Acquire)
            || self
                .runtime()
                .opening_writers
                .insert(writer_generation, registration)
                .is_some()
        {
            return Err(format!(
                "PackageInstaller cannot begin writer generation {writer_generation}"
            ));
        }
        Ok(())
    }

    fn register_open_writer(
        self: &Arc<Self>,
        writer_generation: u64,
        control: Arc<dyn StageWriteControl>,
    ) -> Result<(), String> {
        let early_completion = {
            let mut runtime = self.runtime();
            let opening = runtime
                .opening_writers
                .remove(&writer_generation)
                .ok_or_else(|| {
                    format!(
                        "PackageInstaller writer {writer_generation} lost its live session capability"
                    )
                })?;
            let early_completion = opening.early_completion;
            let registration = OpenWriterRegistration {
                writer_generation,
                transport_generation: opening.transport_generation,
                session_id: opening.session_id,
                session_generation: opening.session_generation,
                lease_generation: opening.lease_generation,
                control,
            };
            if runtime
                .open_writers
                .insert(writer_generation, registration)
                .is_some()
            {
                return Err(format!(
                    "PackageInstaller repeated writer generation {writer_generation}"
                ));
            }
            early_completion
        };
        if let Some(result) = early_completion {
            if let Err(error) = self.complete_open_writer(writer_generation, result) {
                log::error!("PackageInstaller early writer completion failed: {error}");
            }
        }
        Ok(())
    }

    fn cancel_opening_writer(&self, writer_generation: u64) -> Option<OpeningWriterRegistration> {
        self.runtime().opening_writers.remove(&writer_generation)
    }

    fn complete_open_writer(
        self: &Arc<Self>,
        writer_generation: u64,
        result: Result<(), String>,
    ) -> Result<(), String> {
        let writer = {
            let mut runtime = self.runtime();
            if let Some(writer) = runtime.open_writers.remove(&writer_generation) {
                Some(writer)
            } else if let Some(opening) = runtime.opening_writers.get_mut(&writer_generation) {
                if opening.early_completion.replace(result).is_some() {
                    return Err(format!(
                        "PackageInstaller writer {writer_generation} completed more than once"
                    ));
                }
                return Ok(());
            } else {
                // A Binder/session terminal edge already revoked this exact writer.
                None
            }
        };
        let Some(writer) = writer else { return Ok(()) };
        let update = self.authority.finish_stage_write(
            writer.session_id,
            writer.session_generation,
            writer.lease_generation,
            result.is_ok(),
        )?;
        self.apply(update)?;
        if let Err(error) = result {
            return Err(format!(
                "PackageInstaller writer {writer_generation} closed with error: {error}"
            ));
        }
        Ok(())
    }

    fn post_open_writer_closed(
        weak: Weak<Self>,
        writer_generation: u64,
        result: Result<(), String>,
    ) {
        let Some(inner) = weak.upgrade() else { return };
        let weak_inner = Arc::downgrade(&inner);
        if let Err(error) = inner.scheduler.post(Box::new(move || {
            let Some(inner) = weak_inner.upgrade() else { return };
            if let Err(error) = inner.complete_open_writer(writer_generation, result) {
                log::error!("PackageInstaller open writer completion failed: {error}");
            }
        })) {
            log::error!("PackageInstaller Handler rejected writer completion: {error}");
        }
    }

    fn revoke_transport_writers(self: &Arc<Self>, transport_generation: u64) -> Result<(), String> {
        let writers = {
            let mut runtime = self.runtime();
            let ids = runtime
                .open_writers
                .iter()
                .filter_map(|(id, writer)| {
                    (writer.transport_generation == transport_generation).then_some(*id)
                })
                .collect::<Vec<_>>();
            let writers = ids
                .into_iter()
                .filter_map(|id| runtime.open_writers.remove(&id))
                .collect::<Vec<_>>();
            let opening_ids = runtime
                .opening_writers
                .iter()
                .filter_map(|(id, writer)| {
                    (writer.transport_generation == transport_generation).then_some(*id)
                })
                .collect::<Vec<_>>();
            let opening = opening_ids
                .into_iter()
                .filter_map(|id| runtime.opening_writers.remove(&id))
                .collect::<Vec<_>>();
            (writers, opening)
        };
        let mut first_error = None;
        for writer in writers.0 {
            if let Err(error) = writer.control.revoke() {
                first_error.get_or_insert(error);
            }
            let update = self.authority.finish_stage_write(
                writer.session_id,
                writer.session_generation,
                writer.lease_generation,
                false,
            )?;
            self.apply(update)?;
        }
        for writer in writers.1 {
            let update = self.authority.finish_stage_write(
                writer.session_id,
                writer.session_generation,
                writer.lease_generation,
                false,
            )?;
            self.apply(update)?;
        }
        if let Some(error) = first_error {
            Err(format!("revoking PackageInstaller writer: {error}"))
        } else {
            Ok(())
        }
    }

    fn revoke_terminal_writers(&self, sessions: &[(i32, u64)]) {
        if sessions.is_empty() {
            return;
        }
        let writers = {
            let mut runtime = self.runtime();
            let ids = runtime
                .open_writers
                .iter()
                .filter_map(|(id, writer)| {
                    sessions
                        .contains(&(writer.session_id, writer.session_generation))
                        .then_some(*id)
                })
                .collect::<Vec<_>>();
            let writers = ids
                .into_iter()
                .filter_map(|id| runtime.open_writers.remove(&id))
                .collect::<Vec<_>>();
            runtime.opening_writers.retain(|_, writer| {
                !sessions.contains(&(writer.session_id, writer.session_generation))
            });
            writers
        };
        for writer in writers {
            if let Err(error) = writer.control.revoke() {
                log::error!(
                    "PackageInstaller failed revoking terminal writer {}: {error}",
                    writer.writer_generation
                );
            }
        }
    }

    fn revoke_all_writers(&self) {
        let writers = {
            let mut runtime = self.runtime();
            runtime.opening_writers.clear();
            std::mem::take(&mut runtime.open_writers)
        };
        for (_, writer) in writers {
            if let Err(error) = writer.control.revoke() {
                log::error!(
                    "PackageInstaller failed revoking writer {} during shutdown: {error}",
                    writer.writer_generation
                );
            }
        }
    }

    fn apply(self: &Arc<Self>, update: AuthorityUpdate) -> Result<(), String> {
        self.revoke_terminal_writers(&update.revoke_session_generations);
        let staged_apex_transition = update.staged_apex_transition;
        if update.persist == PersistMode::Blocking {
            self.scheduler
                .persist_now(self.store.clone(), self.snapshot())?;
        }
        // AOSP aborts a committed staged session through StagingManager before it publishes the
        // terminal callback or schedules storage cleanup.  Preserve that barrier even though
        // the rest of owner work is asynchronous.
        let mut deferred_work = Vec::new();
        for work in update.work {
            if matches!(&work, InstallerWork::AbortStaged { .. }) {
                self.submit(work)?;
            } else {
                deferred_work.push(work);
            }
        }
        let persist_scheduled_before_transition = staged_apex_transition
            && self.ready.load(Ordering::Acquire)
            && update.persist == PersistMode::Scheduled;
        if persist_scheduled_before_transition {
            // setSessionReady()/setSessionFailed() first publish the owner state and enqueue the
            // install_sessions.xml write through RequestThrottle; StagingManager notifies only
            // afterwards. Queue acceptance is therefore a barrier for this producer too.
            self.scheduler
                .schedule_persist(self.store.clone(), self.snapshot())?;
        }
        // Session mutation has already been published by NativePackageInstallerAuthority and a
        // staged abort has crossed the synchronous StagingManager/apexd barrier above. Queue the
        // payload-free transition before app-facing result events, matching API-34
        // handleCommittedSession()/abortCommittedSession ordering. During boot restore the live
        // source remains fail-closed and on_system_ready emits one reconciliation transition.
        let staged_apex_queue_error =
            if staged_apex_transition && self.ready.load(Ordering::Acquire) {
                self.post_staged_apex_transition().err()
            } else {
                None
            };
        // `PackageInstallerSession.dispatchSessionFinished()` invokes the committed-session
        // broadcast before `mCallback.onSessionFinished()`.  Keep the only matching PI work at
        // the head of this Handler FIFO; all other deferred effects retain their existing
        // callback-after-publication ordering below.
        let mut session_commit_work = Vec::new();
        let mut remaining_work = Vec::new();
        for work in deferred_work {
            if matches!(&work, InstallerWork::PackageSessionCommitted { .. }) {
                session_commit_work.push(work);
            } else {
                remaining_work.push(work);
            }
        }
        for work in session_commit_work {
            if let InstallerWork::PackageSessionCommitted { event } = &work {
                // PackageInstallerSession.dispatchSessionFinished sends this launcher broadcast
                // only for a successful non-staged new install and only after
                // PHASE_ACTIVITY_MANAGER_READY.  Do not retain/replay a pre-ready event: API 34
                // drops it at this point rather than rediscovering session or topology later.
                if !event.is_successful_new_install()
                    || !self.broadcasts_ready.load(Ordering::Acquire)
                {
                    continue;
                }
            }
            self.post_work(work)?;
        }
        for event in update.events {
            self.post_event(event)?;
        }
        for work in remaining_work {
            self.post_work(work)?;
        }
        if update.persist == PersistMode::Scheduled && !persist_scheduled_before_transition {
            self.scheduler
                .schedule_persist(self.store.clone(), self.snapshot())?;
        }
        // Observer queue rejection cannot roll back an already-published session transition and
        // must not skip app result delivery, stage cleanup, or persistence. Report it only after
        // all other update effects have been accepted; there is deliberately no Binder-thread or
        // fallback-executor delivery.
        if let Some(error) = staged_apex_queue_error {
            Err(error)
        } else {
            Ok(())
        }
    }

    fn register_staged_apex_transition_observer(
        self: &Arc<Self>,
        observer: &Arc<dyn PackageInstallerStagedApexTransitionObserver>,
    ) -> StagedApexTransitionRegistration {
        let id = self.next_callback_id.fetch_add(1, Ordering::Relaxed);
        self.runtime()
            .staged_apex_observers
            .insert(id, Arc::downgrade(observer));
        StagedApexTransitionRegistration {
            inner: Arc::downgrade(self),
            id,
            registered: true,
        }
    }

    fn post_staged_apex_transition(self: &Arc<Self>) -> Result<(), String> {
        // Capture only stable registration identities at transition time. No session IDs, module
        // names, or snapshots cross this queue boundary, and later registrations cannot receive
        // an event that predates them.
        let registration_ids = self
            .runtime()
            .staged_apex_observers
            .keys()
            .copied()
            .collect::<Vec<_>>();
        if registration_ids.is_empty() {
            return Ok(());
        }
        let weak = Arc::downgrade(self);
        self.scheduler
            .post(Box::new(move || {
                if let Some(inner) = weak.upgrade() {
                    inner.dispatch_staged_apex_transition(&registration_ids);
                }
            }))
            .map_err(|error| {
                format!(
                    "PackageInstaller Handler rejected staged-APEX transition after state publication: {error}"
                )
            })
    }

    fn dispatch_staged_apex_transition(&self, registration_ids: &[u64]) {
        let observers = {
            let mut runtime = self.runtime();
            let mut observers = Vec::with_capacity(registration_ids.len());
            for id in registration_ids {
                let observer = runtime
                    .staged_apex_observers
                    .get(id)
                    .and_then(|observer| observer.upgrade());
                match observer {
                    Some(observer) => observers.push(observer),
                    None => {
                        // Explicit unregister and observer death both suppress already queued
                        // work. A dead Weak is also removed so no owner resource is retained.
                        runtime.staged_apex_observers.remove(id);
                    }
                }
            }
            observers
        };
        let _identity = BinderCallingIdentity::clear();
        for observer in observers {
            if let Err(error) = observer.on_staged_apex_transition() {
                // AOSP isolates one observer failure from the remaining list. The transition has
                // already been published and must never be rolled back or delivered inline on a
                // fallback thread.
                log::error!("PackageInstaller staged-APEX observer failed: {error}");
            }
        }
    }

    fn teardown_staged_apex_transition_observers(&self) {
        self.runtime().staged_apex_observers.clear();
    }

    /// Mirrors `PackageInstallerService.systemReady()` on PackageInstaller's existing Handler.
    ///
    /// It restores the persisted session graph, repairs legacy session facts, expires stale
    /// sessions, and reconciles Storage stages. It deliberately does *not* resume committed
    /// staged sessions: API 34 defers that to
    /// `PackageManagerService.systemReady()`'s final
    /// `restoreAndApplyStagedSessionIfNeeded()` call, after the remaining Package/Permission
    /// lifecycle work is ready.
    fn restore_sessions_on_owner_handler(self: &Arc<Self>) -> Result<(), String> {
        let _identity = BinderCallingIdentity::clear();
        let recovered = match self.store.load() {
            Ok(recovered) => recovered,
            Err(error) => {
                // readSessionsLocked catches file/parser I/O failures, leaves the map empty, and
                // continues boot. The final blocking write repairs the authoritative file.
                log::error!("PackageInstaller: failed reading install sessions: {error}");
                Vec::new()
            }
        };
        self.authority.restore_recovered(recovered)?;
        let mut legacy_installer_uids = self.authority.resolve_recovered_installer_uids()?;
        legacy_installer_uids.persist = PersistMode::None;
        self.apply(legacy_installer_uids)?;

        // Match PackageInstallerService.systemReady ordering: expire owner state first, then let
        // Storage reconcile unclaimed directory stages. A legacy CID is neither claimed nor
        // passed to a Storage effect.
        let mut expiry = self.authority.expire_sessions();
        expiry.persist = PersistMode::None;
        self.apply(expiry)?;
        let claimed = self.authority.claimed_stage_requests(None)?;
        let storage = self.require_storage("systemReady stage reconciliation")?;
        let receipts = storage.reconcile_stages(None, claimed.clone())?;
        if let Err(error) = self
            .authority
            .install_reconciled_stage_leases(&claimed, receipts.clone())
        {
            for receipt in receipts {
                if let Err(discard) = storage.discard_stage_receipt(receipt) {
                    log::error!(
                        "PackageInstaller failed releasing rejected reconciliation receipt: {discard}"
                    );
                }
            }
            return Err(error);
        }
        // `readSessionsLocked()` recovery, installer-UID resolution, expiry, and stage
        // reconciliation must be durable before PackageManager advances to later systemReady
        // work. RequestThrottle.runNow() runs on this owner Handler, just as API 34's
        // `writeSessionsLocked()` is synchronized with the session graph; it does not create an
        // IoThread replacement or cache a session snapshot.
        self.scheduler
            .persist_now(self.store.clone(), self.snapshot())
    }

    /// Mirrors the final `PackageManagerService.systemReady()` call to
    /// `restoreAndApplyStagedSessionIfNeeded()`.
    ///
    /// Orphan checking and StagingManager restoration cannot run during ordinary
    /// PackageInstaller `systemReady`: API 34 deliberately performs them after all remaining
    /// Package/Permission lifecycle dependencies are ready. Selection and the synchronous
    /// StagingManager call remain on the lifecycle caller (SystemServer main), outside mSessions.
    /// Work actually posted by session callbacks retains its existing Handler destination.
    fn restore_and_apply_staged_sessions_on_lifecycle_thread(
        self: &Arc<Self>,
        boot: StagedRestoreBootFacts,
        completion: SyncSender<Result<(), String>>,
    ) -> Result<(), String> {
        let recovery = self
            .authority
            .resume_recovered(boot.boot_completed, boot.is_device_upgrading)?;
        let mut root_ids = BTreeSet::new();
        for work in &recovery.work {
            let root_id = match work {
                InstallerWork::RestoreStaged { session_id } => Some(*session_id),
                InstallerWork::PrepareDataLoader {
                    session_id,
                    continuation: super::state::DataLoaderContinuation::RestoreStaged,
                    ..
                } => Some(*session_id),
                _ => None,
            };
            if let Some(root_id) = root_id {
                if !root_ids.insert(root_id) {
                    return Err(format!(
                        "PackageInstaller recovery repeated staged root {root_id}"
                    ));
                }
            }
        }
        let mut expected = BTreeMap::new();
        for root_id in root_ids {
            let sessions = self
                .authority
                .session_set_work(root_id)?
                .ok_or_else(|| format!("recovered staged root {root_id} disappeared"))?;
            let root = sessions
                .sessions
                .first()
                .ok_or_else(|| format!("recovered staged root {root_id} has no root snapshot"))?;
            if root.session_id != root_id {
                return Err(format!(
                    "recovered staged batch root {root_id} starts with session {}",
                    root.session_id
                ));
            }
            expected.insert(
                root_id,
                ExpectedStagedRestoreEntry {
                    session_generation: root.session_generation,
                    session_ready: root.session_ready,
                },
            );
        }
        let generation = self
            .next_staged_restore_generation
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                current.checked_add(1)
            })
            .map_err(|_| "PackageInstaller staged-restore generation exhausted".to_owned())?;
        {
            let mut runtime = self.runtime();
            if runtime.staged_restore.is_some() {
                return Err("PackageInstaller staged restore batch is already active".to_owned());
            }
            runtime.staged_restore = Some(PendingStagedRestore {
                generation,
                boot,
                remaining: expected.keys().copied().collect(),
                expected,
                prepared: BTreeMap::new(),
                coordinators: BTreeMap::new(),
                effect_dispatched: false,
                result_received: false,
                terminal_action: StagedSessionRestoreTerminalAction::None,
                completion: Some(completion),
            });
        }
        // Preserve the mutation's original persistence request. Restoring an unchanged graph
        // does not write install_sessions.xml or wait for the Installer Handler.
        if let Err(error) = self.apply(recovery) {
            self.fail_staged_restore_batch(generation, error.clone());
            return Err(error);
        }
        self.maybe_dispatch_staged_restore_batch(generation)
    }

    fn has_recoverable_staged_roots(&self) -> bool {
        self.authority.snapshot().iter().any(|session| {
            session.params.staged
                && session.committed
                && !session.destroyed
                && !session.session_applied
                && !session.session_failed
                && session.parent_session_id == INVALID_SESSION_ID
        })
    }

    fn prepare_staged_restore_root(self: &Arc<Self>, root_session_id: i32) -> Result<(), String> {
        let (batch_generation, expected, boot) = {
            let runtime = self.runtime();
            let pending = runtime.staged_restore.as_ref().ok_or_else(|| {
                format!("staged restore root {root_session_id} arrived without an active batch")
            })?;
            let expected = *pending.expected.get(&root_session_id).ok_or_else(|| {
                format!(
                    "staged restore root {root_session_id} is outside batch {}",
                    pending.generation
                )
            })?;
            (pending.generation, expected, pending.boot)
        };
        let sessions = self
            .authority
            .session_set_work(root_session_id)?
            .ok_or_else(|| format!("recovered staged session {root_session_id} disappeared"))?;
        let sessions = if expected.session_ready && !boot.is_device_upgrading {
            self.attach_incremental_finalization_capabilities(sessions)?
        } else {
            sessions
        };
        let root = sessions
            .sessions
            .first()
            .ok_or_else(|| format!("staged restore root {root_session_id} has no root snapshot"))?;
        if root.session_id != root_session_id
            || root.session_generation != expected.session_generation
        {
            return Err(format!(
                "staged restore root {root_session_id} changed before batch dispatch"
            ));
        }
        let weak = Arc::downgrade(self);
        let scheduler = self.scheduler.clone();
        let (no_kill_observers, coordinator) = self.no_kill_install_coordinator(
            &sessions,
            Box::new(move |result| {
                let weak_inner = weak.clone();
                if let Err(error) = scheduler.post(Box::new(move || {
                    if let Some(inner) = weak_inner.upgrade() {
                        inner.complete_staged_restore_root(
                            batch_generation,
                            root_session_id,
                            result,
                        );
                    }
                })) {
                    if let Some(inner) = weak.upgrade() {
                        inner.fail_staged_restore_batch(
                            batch_generation,
                            format!(
                                "PackageInstaller Handler rejected staged root completion: {error}"
                            ),
                        );
                    }
                }
            }),
        );
        {
            let mut runtime = self.runtime();
            let pending = runtime.staged_restore.as_mut().ok_or_else(|| {
                format!("staged restore batch {batch_generation} ended before root preparation")
            })?;
            if pending.generation != batch_generation {
                return Err(format!(
                    "stale staged restore preparation for batch {batch_generation}"
                ));
            }
            if pending.prepared.contains_key(&root_session_id)
                || pending.coordinators.contains_key(&root_session_id)
            {
                return Err(format!(
                    "staged restore root {root_session_id} was prepared more than once"
                ));
            }
            pending.prepared.insert(
                root_session_id,
                PreparedStagedRestoreEntry {
                    entry: StagedSessionRestoreBatchEntry {
                        sessions,
                        no_kill_observers,
                    },
                    coordinator,
                },
            );
        }
        self.maybe_dispatch_staged_restore_batch(batch_generation)
    }

    fn maybe_dispatch_staged_restore_batch(
        self: &Arc<Self>,
        batch_generation: u64,
    ) -> Result<(), String> {
        let batch = {
            let mut runtime = self.runtime();
            let pending = runtime.staged_restore.as_mut().ok_or_else(|| {
                format!("staged restore batch {batch_generation} is no longer active")
            })?;
            if pending.generation != batch_generation {
                return Err(format!(
                    "stale staged restore dispatch for batch {batch_generation}"
                ));
            }
            if pending.effect_dispatched {
                return Ok(());
            }
            if pending.prepared.len() != pending.expected.len() {
                return Ok(());
            }
            if pending
                .expected
                .keys()
                .any(|root_id| !pending.prepared.contains_key(root_id))
            {
                return Err(format!(
                    "staged restore batch {batch_generation} prepared the wrong root set"
                ));
            }
            let prepared = std::mem::take(&mut pending.prepared);
            let mut entries = Vec::with_capacity(prepared.len());
            for (root_id, prepared) in prepared {
                pending.coordinators.insert(root_id, prepared.coordinator);
                entries.push(prepared.entry);
            }
            pending.effect_dispatched = true;
            StagedSessionRestoreBatch {
                generation: batch_generation,
                boot: pending.boot,
                entries,
            }
        };
        let weak = Arc::downgrade(self);
        let completion = Box::new(move |result| {
            if let Some(inner) = weak.upgrade() {
                inner.complete_staged_restore_batch(batch_generation, result);
            }
        });
        if let Err(error) = self.effects.restore_staged_sessions(batch, completion) {
            self.fail_staged_restore_batch(batch_generation, error.clone());
            return Err(error);
        }
        Ok(())
    }

    fn complete_staged_restore_batch(
        self: &Arc<Self>,
        batch_generation: u64,
        result: Result<StagedSessionRestoreBatchResult, String>,
    ) {
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                self.fail_staged_restore_batch(batch_generation, error);
                return;
            }
        };
        let validation = (|| {
            let mut runtime = self.runtime();
            let pending = runtime.staged_restore.as_mut().ok_or_else(|| {
                format!("staged restore batch {batch_generation} is no longer active")
            })?;
            if pending.generation != batch_generation || result.generation != batch_generation {
                return Err(format!(
                    "stale StagingManager batch result {} for active generation {}",
                    result.generation, pending.generation
                ));
            }
            if pending.result_received {
                return Err(format!(
                    "StagingManager completed batch {batch_generation} more than once"
                ));
            }
            let mut seen = BTreeSet::new();
            for outcome in &result.outcomes {
                let root_id = match outcome {
                    StagedSessionRestoreOutcome::Applied {
                        root_session_id, ..
                    }
                    | StagedSessionRestoreOutcome::Failed {
                        root_session_id, ..
                    }
                    | StagedSessionRestoreOutcome::DeferredVerification { root_session_id }
                    | StagedSessionRestoreOutcome::BootCompletedUnchanged { root_session_id }
                    | StagedSessionRestoreOutcome::TerminalActionUnchanged { root_session_id } => {
                        *root_session_id
                    }
                };
                let expected = pending.expected.get(&root_id).ok_or_else(|| {
                    format!("StagingManager returned unknown staged root {root_id}")
                })?;
                if !seen.insert(root_id) {
                    return Err(format!(
                        "StagingManager repeated staged root {root_id} in batch result"
                    ));
                }
                match outcome {
                    StagedSessionRestoreOutcome::BootCompletedUnchanged { .. }
                        if !pending.boot.boot_completed =>
                    {
                        return Err(format!(
                            "StagingManager skipped root {root_id} although boot is not complete"
                        ));
                    }
                    StagedSessionRestoreOutcome::DeferredVerification { .. }
                        if pending.boot.boot_completed || expected.session_ready =>
                    {
                        return Err(format!(
                            "StagingManager deferred ineligible staged root {root_id}"
                        ));
                    }
                    StagedSessionRestoreOutcome::Applied { .. }
                        if pending.boot.boot_completed || !expected.session_ready =>
                    {
                        return Err(format!(
                            "StagingManager applied ineligible staged root {root_id}"
                        ));
                    }
                    StagedSessionRestoreOutcome::Failed { .. } if pending.boot.boot_completed => {
                        return Err(format!(
                            "StagingManager failed root {root_id} after boot-completed early return"
                        ));
                    }
                    StagedSessionRestoreOutcome::TerminalActionUnchanged { .. }
                        if pending.boot.boot_completed
                            || result.terminal_action
                                == StagedSessionRestoreTerminalAction::None =>
                    {
                        return Err(format!(
                            "StagingManager left root {root_id} unchanged without a terminal batch action"
                        ));
                    }
                    _ => {}
                }
            }
            if seen != pending.expected.keys().copied().collect() {
                return Err(format!(
                    "StagingManager batch {batch_generation} did not cover every recovered root"
                ));
            }
            if pending.boot.boot_completed
                && result.terminal_action != StagedSessionRestoreTerminalAction::None
            {
                return Err(
                    "StagingManager requested a terminal action after boot-completed early return"
                        .to_owned(),
                );
            }
            pending.result_received = true;
            pending.terminal_action = result.terminal_action;
            Ok(())
        })();
        if let Err(error) = validation {
            self.fail_staged_restore_batch(batch_generation, error);
            return;
        }

        for outcome in result.outcomes {
            match outcome {
                StagedSessionRestoreOutcome::Applied {
                    root_session_id,
                    completion,
                } => self.record_staged_restore_install_result(
                    batch_generation,
                    root_session_id,
                    Ok(completion),
                ),
                StagedSessionRestoreOutcome::Failed {
                    root_session_id,
                    error_code,
                    message,
                } => self.record_staged_restore_install_result(
                    batch_generation,
                    root_session_id,
                    Err((error_code, message)),
                ),
                StagedSessionRestoreOutcome::DeferredVerification { root_session_id } => self
                    .complete_staged_restore_without_install(
                        batch_generation,
                        root_session_id,
                        true,
                    ),
                StagedSessionRestoreOutcome::BootCompletedUnchanged { root_session_id } => self
                    .complete_staged_restore_without_install(
                        batch_generation,
                        root_session_id,
                        false,
                    ),
                StagedSessionRestoreOutcome::TerminalActionUnchanged { root_session_id } => self
                    .complete_staged_restore_without_install(
                        batch_generation,
                        root_session_id,
                        false,
                    ),
            }
        }
        self.finish_staged_restore_batch_if_complete(batch_generation);
    }

    fn record_staged_restore_install_result(
        self: &Arc<Self>,
        batch_generation: u64,
        root_session_id: i32,
        result: Result<InstallCompletion, (i32, String)>,
    ) {
        let coordinator = {
            let runtime = self.runtime();
            let Some(pending) = runtime.staged_restore.as_ref() else {
                return;
            };
            if pending.generation != batch_generation {
                return;
            }
            pending.coordinators.get(&root_session_id).cloned()
        };
        let Some(coordinator) = coordinator else {
            self.fail_staged_restore_batch(
                batch_generation,
                format!("missing no-kill coordinator for staged root {root_session_id}"),
            );
            return;
        };
        if let Err(error) = coordinator.record_result(result) {
            self.fail_staged_restore_batch(batch_generation, error);
        }
    }

    fn complete_staged_restore_root(
        self: &Arc<Self>,
        batch_generation: u64,
        root_session_id: i32,
        result: Result<InstallCompletion, (i32, String)>,
    ) {
        let _identity = BinderCallingIdentity::clear();
        let expected = {
            let runtime = self.runtime();
            let Some(pending) = runtime.staged_restore.as_ref() else {
                return;
            };
            if pending.generation != batch_generation
                || !pending.remaining.contains(&root_session_id)
            {
                return;
            }
            pending.expected.get(&root_session_id).copied()
        };
        let Some(expected) = expected else {
            self.fail_staged_restore_batch(
                batch_generation,
                format!("unknown staged root {root_session_id} completion"),
            );
            return;
        };
        let update = self.authority.complete_recovered_staged_install(
            root_session_id,
            expected.session_generation,
            result,
        );
        match update.and_then(|update| self.apply(update)) {
            Ok(()) => self.mark_staged_restore_root_complete(batch_generation, root_session_id),
            Err(error) => self.fail_staged_restore_batch(batch_generation, error),
        }
    }

    fn complete_staged_restore_without_install(
        self: &Arc<Self>,
        batch_generation: u64,
        root_session_id: i32,
        deferred_verification: bool,
    ) {
        let _identity = BinderCallingIdentity::clear();
        let expected = {
            let runtime = self.runtime();
            let Some(pending) = runtime.staged_restore.as_ref() else {
                return;
            };
            if pending.generation != batch_generation
                || !pending.remaining.contains(&root_session_id)
            {
                return;
            }
            pending.expected.get(&root_session_id).copied()
        };
        let Some(expected) = expected else {
            self.fail_staged_restore_batch(
                batch_generation,
                format!("unknown staged root {root_session_id} deferral"),
            );
            return;
        };
        let update = self.authority.complete_recovered_staged_without_install(
            root_session_id,
            expected.session_generation,
        );
        match update.and_then(|update| self.apply(update)) {
            Ok(()) => {
                if deferred_verification {
                    self.runtime()
                        .deferred_staged_verifications
                        .insert(root_session_id, expected.session_generation);
                }
                self.mark_staged_restore_root_complete(batch_generation, root_session_id);
            }
            Err(error) => self.fail_staged_restore_batch(batch_generation, error),
        }
    }

    fn mark_staged_restore_root_complete(
        self: &Arc<Self>,
        batch_generation: u64,
        root_session_id: i32,
    ) {
        {
            let mut runtime = self.runtime();
            let Some(pending) = runtime.staged_restore.as_mut() else {
                return;
            };
            if pending.generation != batch_generation {
                return;
            }
            if !pending.remaining.remove(&root_session_id) {
                drop(runtime);
                self.fail_staged_restore_batch(
                    batch_generation,
                    format!("staged root {root_session_id} completed more than once"),
                );
                return;
            }
            pending.coordinators.remove(&root_session_id);
        }
        self.finish_staged_restore_batch_if_complete(batch_generation);
    }

    fn finish_staged_restore_batch_if_complete(self: &Arc<Self>, batch_generation: u64) {
        let (completion, terminal_action) = {
            let mut runtime = self.runtime();
            let ready = runtime.staged_restore.as_ref().map_or(false, |pending| {
                pending.generation == batch_generation
                    && pending.result_received
                    && pending.remaining.is_empty()
            });
            if !ready {
                return;
            }
            let mut pending = runtime
                .staged_restore
                .take()
                .expect("ready staged restore disappeared under its lock");
            (pending.completion.take(), pending.terminal_action)
        };
        let result = match terminal_action {
                StagedSessionRestoreTerminalAction::None => Ok(()),
                StagedSessionRestoreTerminalAction::AbortRequested => Err(
                    "StagingManager aborted checkpoint recovery; Package publication remains blocked"
                        .to_owned(),
                ),
                StagedSessionRestoreTerminalAction::RebootRequested => Err(
                    "StagingManager requested reboot during recovery; Package publication remains blocked"
                        .to_owned(),
                ),
            };
        if let Some(completion) = completion {
            let _ = completion.send(result);
        }
    }

    fn fail_staged_restore_batch(&self, batch_generation: u64, error: String) {
        let completion = {
            let mut runtime = self.runtime();
            let matches = runtime
                .staged_restore
                .as_ref()
                .map_or(false, |pending| pending.generation == batch_generation);
            if !matches {
                return;
            }
            runtime
                .staged_restore
                .take()
                .and_then(|mut pending| pending.completion.take())
        };
        if let Some(completion) = completion {
            let _ = completion.send(Err(error));
        }
    }

    fn active_staged_restore_generation_for_root(&self, root_session_id: i32) -> Option<u64> {
        self.runtime().staged_restore.as_ref().and_then(|pending| {
            pending
                .expected
                .contains_key(&root_session_id)
                .then_some(pending.generation)
        })
    }

    fn resume_deferred_staged_verifications_on_owner_handler(
        self: &Arc<Self>,
        session_ids: Vec<i32>,
    ) -> Result<(), String> {
        let _identity = BinderCallingIdentity::clear();
        let deferred = {
            let mut runtime = self.runtime();
            let expected = runtime
                .deferred_staged_verifications
                .keys()
                .copied()
                .collect::<BTreeSet<_>>();
            let supplied = session_ids.iter().copied().collect::<BTreeSet<_>>();
            if supplied.len() != session_ids.len() || supplied != expected {
                return Err(format!(
                    "StagingManager BOOT_COMPLETED returned deferred roots {supplied:?}, expected {expected:?}"
                ));
            }
            std::mem::take(&mut runtime.deferred_staged_verifications)
        };
        for session_id in session_ids {
            let generation = deferred
                .get(&session_id)
                .copied()
                .ok_or_else(|| format!("missing deferred generation for session {session_id}"))?;
            let update = self
                .authority
                .resume_deferred_staged_verification(session_id, generation)?;
            self.apply(update)?;
        }
        Ok(())
    }

    fn post_work(self: &Arc<Self>, work: InstallerWork) -> Result<(), String> {
        let weak = Arc::downgrade(self);
        self.scheduler.post(Box::new(move || {
            let Some(inner) = weak.upgrade() else { return };
            if let Err(error) = inner.submit(work) {
                log::error!("PackageInstaller: owner work submission failed: {error}");
            }
        }))
    }

    fn no_kill_install_bridge(
        self: &Arc<Self>,
        sessions: &SessionSetWork,
        work: InstallerWork,
    ) -> (
        Vec<PackageInstallerNoKillInstallObserverRegistration>,
        Box<dyn FnOnce(Result<InstallCompletion, (i32, String)>) + Send>,
    ) {
        let weak = Arc::downgrade(self);
        let completion_work = work.clone();
        let (registrations, coordinator) = self.no_kill_install_coordinator(
            sessions,
            Box::new(move |result| {
                Self::post_work_result_from_effect(
                    weak,
                    completion_work,
                    match work {
                        InstallerWork::Install { .. } => InstallerWorkResult::Installation(result),
                        InstallerWork::RestoreStaged { .. } => {
                            InstallerWorkResult::RestoredStaged(result)
                        }
                        _ => unreachable!("no-kill bridge used for non-install work"),
                    },
                );
            }),
        );
        let completion = Box::new(move |result| {
            if let Err(error) = coordinator.record_result(result) {
                log::error!("PackageInstaller: rejected no-kill install completion: {error}");
            }
        });
        (registrations, completion)
    }

    fn no_kill_install_coordinator(
        self: &Arc<Self>,
        sessions: &SessionSetWork,
        dispatch: Box<dyn FnOnce(Result<InstallCompletion, (i32, String)>) + Send + 'static>,
    ) -> (
        Vec<PackageInstallerNoKillInstallObserverRegistration>,
        Arc<NoKillInstallCompletionCoordinator>,
    ) {
        let generation = self.next_callback_id.fetch_add(1, Ordering::Relaxed);
        let candidates = sessions
            .sessions
            .iter()
            .filter_map(|session| {
                (session.params.installFlags & super::state::INSTALL_DONT_KILL_APP != 0)
                    .then(|| {
                        session
                            .package_name
                            .as_ref()
                            .map(|package_name| (session.session_id, package_name.clone()))
                    })
                    .flatten()
            })
            .collect::<BTreeMap<_, _>>();
        let coordinator = Arc::new(NoKillInstallCompletionCoordinator::new(
            generation,
            candidates.clone(),
            dispatch,
        ));
        let registrations = sessions
            .sessions
            .iter()
            .filter_map(|session| {
                let package_name = candidates.get(&session.session_id)?.clone();
                let observer: Arc<dyn PackageInstallerNoKillInstallObserver> =
                    Arc::new(NoKillInstallObserver {
                        generation,
                        session_id: session.session_id,
                        package_name: package_name.clone(),
                        coordinator: coordinator.clone(),
                    });
                Some(PackageInstallerNoKillInstallObserverRegistration {
                    session_id: session.session_id,
                    user_id: session.user_id,
                    installer_uid: session.installer_uid,
                    original_installer_uid: session.original_installer_uid,
                    generation,
                    package_name,
                    observer,
                })
            })
            .collect();
        (registrations, coordinator)
    }

    fn attach_incremental_finalization_capabilities(
        &self,
        mut sessions: SessionSetWork,
    ) -> Result<SessionSetWork, String> {
        for session in &mut sessions.sessions {
            let capability = self.effects.incremental_finalization_capability(
                session.session_id,
                session.data_loader_generation,
            )?;
            let incremental = session.params.dataLoaderType == 2;
            if incremental != capability.is_some() {
                return Err(format!(
                    "PackageInstaller session {} has an invalid Incremental finalization capability",
                    session.session_id
                ));
            }
            if let Some(capability) = capability.as_ref() {
                if !session.data_loader_finished
                    || capability.session_id() != session.session_id
                    || capability.generation() != session.data_loader_generation
                {
                    return Err(format!(
                        "PackageInstaller session {} has a stale Incremental finalization capability",
                        session.session_id
                    ));
                }
            }
            session.incremental_finalization = capability;
        }
        Ok(sessions)
    }

    fn submit(self: &Arc<Self>, work: InstallerWork) -> Result<(), String> {
        let _identity = BinderCallingIdentity::clear();
        match work {
            InstallerWork::PrepareDataLoader {
                session_id,
                generation,
                continuation,
            } => {
                let sessions = match self.authority.session_set_work(session_id) {
                    Ok(Some(sessions)) => sessions,
                    Ok(None) => {
                        return self.fail_session_work(
                            InstallerWork::PrepareDataLoader {
                                session_id,
                                generation,
                                continuation,
                            },
                            "session became unavailable before DataLoader preparation".to_owned(),
                        )
                    }
                    Err(error) => {
                        return self.fail_session_work(
                            InstallerWork::PrepareDataLoader {
                                session_id,
                                generation,
                                continuation,
                            },
                            error,
                        )
                    }
                };
                let weak = Arc::downgrade(self);
                let progress_weak = Arc::downgrade(self);
                let progress = Arc::new(move |progress_session_id: i32, progress_value: f32| {
                    let Some(inner) = progress_weak.upgrade() else {
                        return;
                    };
                    let weak_inner = Arc::downgrade(&inner);
                    if let Err(error) = inner.scheduler.post(Box::new(move || {
                        let Some(inner) = weak_inner.upgrade() else {
                            return;
                        };
                        match inner.authority.update_data_loader_progress(
                            progress_session_id,
                            generation,
                            progress_value,
                        ) {
                            Ok(update) => {
                                if let Err(error) = inner.apply(update) {
                                    log::error!(
                                        "PackageInstaller: failed applying Incremental progress: {error}"
                                    );
                                }
                            }
                            Err(error) => log::error!(
                                "PackageInstaller: rejected Incremental progress: {error}"
                            ),
                        }
                    })) {
                        log::error!(
                            "PackageInstaller: owner scheduler rejected Incremental progress: {error}"
                        );
                    }
                });
                let fatal_weak = Arc::downgrade(self);
                let fatal = Arc::new(move |failed_session_id: i32, message: String| {
                    let Some(inner) = fatal_weak.upgrade() else {
                        return;
                    };
                    let weak_inner = Arc::downgrade(&inner);
                    if let Err(error) = inner.scheduler.post(Box::new(move || {
                        let Some(inner) = weak_inner.upgrade() else {
                            return;
                        };
                        match inner.authority.fail_data_loader_generation(
                            failed_session_id,
                            generation,
                            &message,
                        ) {
                            Ok(update) => {
                                if let Err(error) = inner.apply(update) {
                                    log::error!(
                                        "PackageInstaller: failed applying late DataLoader failure: {error}"
                                    );
                                }
                            }
                            Err(error) => log::error!(
                                "PackageInstaller: rejected late DataLoader failure: {error}"
                            ),
                        }
                    })) {
                        log::error!(
                            "PackageInstaller: owner scheduler rejected late DataLoader failure: {error}"
                        );
                    }
                });
                let system_unrecoverable_weak = Arc::downgrade(self);
                let system_unrecoverable = Arc::new(move |failed_session_id: i32| {
                    let Some(inner) = system_unrecoverable_weak.upgrade() else {
                        return;
                    };
                    let weak_inner = Arc::downgrade(&inner);
                    if let Err(error) = inner.scheduler.post(Box::new(move || {
                        let Some(inner) = weak_inner.upgrade() else {
                            return;
                        };
                        let session = match inner.authority.session_work(failed_session_id) {
                            Ok(Some(session)) => session,
                            Ok(None) => return,
                            Err(error) => {
                                log::error!(
                                    "PackageInstaller: rejected stale system DataLoader session: {error}"
                                );
                                return;
                            }
                        };
                        if let Err(error) =
                            inner.effects.on_system_data_loader_unrecoverable(session)
                        {
                            log::error!(
                                "PackageInstaller: system DataLoader recovery action failed: {error}"
                            );
                        }
                    })) {
                        log::error!(
                            "PackageInstaller: owner scheduler rejected system DataLoader recovery: {error}"
                        );
                    }
                });
                let result = self.effects.prepare_data_loader(
                    sessions,
                    generation,
                    progress,
                    fatal,
                    system_unrecoverable,
                    Box::new(move |result| {
                        Self::post_work_result_from_effect(
                            weak,
                            InstallerWork::PrepareDataLoader {
                                session_id,
                                generation,
                                continuation,
                            },
                            InstallerWorkResult::DataLoader(result),
                        );
                    }),
                );
                result.or_else(|message| {
                    let failure = self.fail_session_work(
                        InstallerWork::PrepareDataLoader {
                            session_id,
                            generation,
                            continuation,
                        },
                        message.clone(),
                    );
                    if continuation == super::state::DataLoaderContinuation::RestoreStaged {
                        if let Some(batch_generation) =
                            self.active_staged_restore_generation_for_root(session_id)
                        {
                            self.fail_staged_restore_batch(
                                batch_generation,
                                format!(
                                    "DataLoader rejected recovered staged root {session_id}: {message}"
                                ),
                            );
                        }
                    }
                    failure
                })
            }
            InstallerWork::Validate { session_id } => {
                let sessions = match self.authority.session_set_work(session_id) {
                    Ok(Some(sessions)) => sessions,
                    Ok(None) => {
                        return self.fail_session_work(
                            InstallerWork::Validate { session_id },
                            "session became unavailable before validation".to_owned(),
                        )
                    }
                    Err(error) => {
                        return self
                            .fail_session_work(InstallerWork::Validate { session_id }, error)
                    }
                };
                // `submit` is dispatched by the sole PackageInstaller scheduler. Validation is
                // therefore synchronous with API-34's PackageInstaller Handler ordering; D05 is
                // called only through the exact leases captured above, and no PackageHandler
                // validation callback or validator registry exists.
                let result = match self.require_storage("session validation") {
                    Ok(storage) => super::validation::validate_session_set(
                        self.authority.environment().as_ref(),
                        storage.as_ref(),
                        &sessions,
                    )
                    .map_err(|error| error.into_legacy_failure()),
                    Err(message) => Err((INSTALL_FAILED_INTERNAL_ERROR, message)),
                };
                let update = self.authority.complete_validation(session_id, result)?;
                self.apply(update)
            }
            InstallerWork::Verify { session_id } => {
                let sessions = match self.authority.session_set_work(session_id) {
                    Ok(Some(sessions)) => sessions,
                    Ok(None) => {
                        return self.fail_session_work(
                            InstallerWork::Verify { session_id },
                            "session became unavailable before verification".to_owned(),
                        )
                    }
                    Err(error) => {
                        return self.fail_session_work(InstallerWork::Verify { session_id }, error)
                    }
                };
                let weak = Arc::downgrade(self);
                let result = self.effects.verify_session(
                    sessions,
                    Box::new(move |result| {
                        Self::post_work_result_from_effect(
                            weak,
                            InstallerWork::Verify { session_id },
                            InstallerWorkResult::Verification(result),
                        );
                    }),
                );
                result.or_else(|message| {
                    self.fail_session_work(InstallerWork::Verify { session_id }, message)
                })
            }
            InstallerWork::Install { session_id } => {
                let sessions = match self.authority.session_set_work(session_id) {
                    Ok(Some(sessions)) => sessions,
                    Ok(None) => {
                        return self.fail_session_work(
                            InstallerWork::Install { session_id },
                            "session became unavailable before installation".to_owned(),
                        )
                    }
                    Err(error) => {
                        return self.fail_session_work(InstallerWork::Install { session_id }, error)
                    }
                };
                let sessions = match self.attach_incremental_finalization_capabilities(sessions) {
                    Ok(sessions) => sessions,
                    Err(error) => {
                        return self.fail_session_work(InstallerWork::Install { session_id }, error)
                    }
                };
                let (no_kill_observers, completion) =
                    self.no_kill_install_bridge(&sessions, InstallerWork::Install { session_id });
                let result = self
                    .effects
                    .install_session(sessions, no_kill_observers, completion);
                result.or_else(|message| {
                    self.fail_session_work(InstallerWork::Install { session_id }, message)
                })
            }
            InstallerWork::RestoreStaged { session_id } => {
                // Every recovered root, including those whose DataLoader needed asynchronous
                // recreation, joins the one API-34 StagingManager batch. No root enters the
                // cross-owner restore effect independently.
                let result = self.prepare_staged_restore_root(session_id);
                if let Err(error) = &result {
                    if let Some(generation) =
                        self.active_staged_restore_generation_for_root(session_id)
                    {
                        self.fail_staged_restore_batch(generation, error.clone());
                    }
                }
                result
            }
            InstallerWork::Preapprove {
                session_id,
                details,
            } => {
                let session = match self.authority.session_work(session_id) {
                    Ok(Some(session)) => session,
                    Ok(None) => return Ok(()),
                    Err(error) => return Err(error),
                };
                let weak = Arc::downgrade(self);
                let work_details = details.clone();
                self.effects.request_preapproval(
                    session,
                    details,
                    Box::new(move |requires_user_action| {
                        Self::post_work_result_from_effect(
                            weak,
                            InstallerWork::Preapprove {
                                session_id,
                                details: work_details,
                            },
                            InstallerWorkResult::Preapproval {
                                requires_user_action,
                            },
                        );
                    }),
                )
            }
            InstallerWork::RemoveStage { session_id, lease } => {
                if let Some(lease) = lease {
                    self.require_storage("terminal stage removal")?
                        .remove_stage(session_id, lease)
                } else {
                    // No lease means this session never completed Storage create/recovery, so
                    // there is no capability against which a cleanup effect may legally run.
                    Ok(())
                }
            }
            InstallerWork::ReleaseDataLoader { session, reason } => {
                reject_legacy_external_stage(
                    session.session_id,
                    session.stage.as_ref(),
                    "data-loader release",
                )?;
                self.effects.release_data_loader(session, reason)
            }
            InstallerWork::ReleaseStageLease { lease } => self
                .require_storage("stage-lease release")?
                .release_stage_lease(lease),
            InstallerWork::AbortStaged { session_id, leases } => {
                if leases.is_empty() {
                    return Err(format!(
                        "staged abort for session {session_id} has no Storage leases"
                    ));
                }
                self.effects.abort_staged_session(session_id, leases)
            }
            InstallerWork::PackageSessionCommitted { event } => {
                if !self.scheduler.is_owner_thread() {
                    return Err(
                        "PackageInstaller committed-session projection escaped its owner Handler"
                            .to_owned(),
                    );
                }
                self.effects.handoff_package_session_committed(event)
            }
            InstallerWork::RetireSessionSet { root_session_id } => {
                let update = self.authority.retire_session_set(root_session_id);
                self.apply(update)
            }
            InstallerWork::Uninstall { .. }
            | InstallerWork::InstallExisting { .. }
            | InstallerWork::CheckConstraints { .. } => {
                Err("external PackageInstaller work submitted through owner queue".to_owned())
            }
        }
    }

    fn fail_session_work(
        self: &Arc<Self>,
        work: InstallerWork,
        message: String,
    ) -> Result<(), String> {
        let message = format!("PackageInstaller dependency rejected work: {message}");
        let update = match work {
            InstallerWork::PrepareDataLoader {
                session_id,
                generation,
                continuation,
            } => self.authority.complete_data_loader(
                session_id,
                generation,
                continuation,
                DataLoaderPreparationResult::Failed(message),
            ),
            InstallerWork::Validate { session_id } => self
                .authority
                .complete_validation(session_id, Err((INSTALL_FAILED_INTERNAL_ERROR, message))),
            InstallerWork::Verify { session_id } => self
                .authority
                .complete_verification(session_id, Err((INSTALL_FAILED_INTERNAL_ERROR, message))),
            InstallerWork::Install { session_id } | InstallerWork::RestoreStaged { session_id } => {
                self.authority
                    .complete_install(session_id, Err((INSTALL_FAILED_INTERNAL_ERROR, message)))
            }
            _ => return Err("non-session work rejected by session failure path".to_owned()),
        }?;
        self.apply(update)
    }

    fn post_work_result_from_effect(
        weak: Weak<ServiceInner>,
        work: InstallerWork,
        result: InstallerWorkResult,
    ) {
        let Some(inner) = weak.upgrade() else { return };
        let weak_inner = Arc::downgrade(&inner);
        // Effect implementations may complete on their own owner thread.  All session mutation
        // returns to the existing PackageInstaller scheduler, preserving AOSP handler FIFO.
        if let Err(error) = inner.scheduler.post(Box::new(move || {
            if let Some(inner) = weak_inner.upgrade() {
                inner.complete_work(work, result);
            }
        })) {
            log::error!(
                "PackageInstaller: owner scheduler rejected a dependency completion: {error}"
            );
        }
    }

    fn complete_work(self: &Arc<Self>, work: InstallerWork, result: InstallerWorkResult) {
        let _identity = BinderCallingIdentity::clear();
        let failed_restore_data_loader = match (&work, &result) {
            (
                InstallerWork::PrepareDataLoader {
                    session_id,
                    continuation: super::state::DataLoaderContinuation::RestoreStaged,
                    ..
                },
                InstallerWorkResult::DataLoader(DataLoaderPreparationResult::Ready),
            ) => Some((*session_id, false)),
            (
                InstallerWork::PrepareDataLoader {
                    session_id,
                    continuation: super::state::DataLoaderContinuation::RestoreStaged,
                    ..
                },
                InstallerWorkResult::DataLoader(_),
            ) => Some((*session_id, true)),
            _ => None,
        };
        let update = match (work, result) {
            (
                InstallerWork::PrepareDataLoader {
                    session_id,
                    generation,
                    continuation,
                },
                InstallerWorkResult::DataLoader(result),
            ) => self
                .authority
                .complete_data_loader(session_id, generation, continuation, result),
            (InstallerWork::Validate { session_id }, InstallerWorkResult::Validation(result)) => {
                self.authority.complete_validation(session_id, result)
            }
            (InstallerWork::Verify { session_id }, InstallerWorkResult::Verification(result)) => {
                self.authority.complete_verification(session_id, result)
            }
            (InstallerWork::Install { session_id }, InstallerWorkResult::Installation(result)) => {
                self.authority.complete_install(session_id, result)
            }
            (
                InstallerWork::RestoreStaged { session_id },
                InstallerWorkResult::RestoredStaged(result),
            ) => self.authority.complete_install(session_id, result),
            (
                InstallerWork::Preapprove { session_id, .. },
                InstallerWorkResult::Preapproval {
                    requires_user_action,
                },
            ) => self
                .authority
                .complete_preapproval(session_id, requires_user_action),
            _ => return,
        };
        match update {
            Ok(update) => {
                if let Err(error) = self.apply(update) {
                    log::error!("PackageInstaller: failed applying dependency completion: {error}");
                    if let Some((session_id, _)) = failed_restore_data_loader {
                        if let Some(generation) =
                            self.active_staged_restore_generation_for_root(session_id)
                        {
                            self.fail_staged_restore_batch(generation, error);
                        }
                    }
                    return;
                }
                if let Some((session_id, true)) = failed_restore_data_loader {
                    if let Some(generation) =
                        self.active_staged_restore_generation_for_root(session_id)
                    {
                        self.fail_staged_restore_batch(
                            generation,
                            format!(
                                "DataLoader failed while preparing recovered staged root {session_id}"
                            ),
                        );
                    }
                }
            }
            Err(error) => {
                log::error!("PackageInstaller: rejected dependency completion: {error}");
                if let Some((session_id, _)) = failed_restore_data_loader {
                    if let Some(generation) =
                        self.active_staged_restore_generation_for_root(session_id)
                    {
                        self.fail_staged_restore_batch(generation, error);
                    }
                }
            }
        }
    }

    fn post_event(self: &Arc<Self>, event: SessionEvent) -> Result<(), String> {
        // The original non-static Callbacks Handler and its queued Message retain this whole
        // PackageInstallerService, not just a Weak or an event's copied scalar fields.
        let inner = self.clone();
        self.scheduler.post(Box::new(move || {
            if let Err(original) = inner.dispatch_event(event) {
                // The existing owner queue does not turn an unchecked callback/predicate
                // failure into success. Retain its same Throwable at the attached Thread's
                // pending-exception boundary; no text projection or fallback executor.
                unsafe { native_framework::native_handler_runtime_owner::pend_callback_failure(
                    original.into_owned_handle()); }
            }
        }))
    }

    fn dispatch_event(&self, event: SessionEvent)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::{native_binder_failure_sdk as failures,
            native_remote_callback_list::BroadcastFailure, native_throwable_sdk};
        if matches!(&event.kind, SessionEventKind::Created | SessionEventKind::BadgingChanged
            | SessionEventKind::ActiveChanged(_) | SessionEventKind::ProgressChanged(_)
            | SessionEventKind::Finished(_)) {
            let broadcast_failure = |failure: BroadcastFailure| match failure {
                BroadcastFailure::AlreadyBroadcasting | BroadcastFailure::NotBroadcasting =>
                    native_throwable_sdk::illegal_state_message(
                        Some(&failure.to_string().to_utf16_vec())),
                BroadcastFailure::LockPoisoned => native_framework::native_handler_runtime::CallbackFailure::new(failure),
            };
            // API-34 Callbacks.handleMessage has explicit finishBroadcast, NOT a finally.
            // An unchecked predicate/callback error leaves this same active snapshot intact.
            let callbacks = self.callbacks.begin_broadcast_explicit_typed()
                .map_err(broadcast_failure)?;
            let package_snapshot = self.authority.environment().callback_computer()?;
            for (index, binder) in callbacks.callbacks().iter().enumerate() {
                let cookie = callbacks.cookie(index).and_then(|cookie| cookie.downcast_ref::<CallbackCookie>())
                    .expect("PackageInstaller BroadcastCookie belongs to its original RCL");
                if !(cookie.user_check)(event.user_id)? { continue; }
                if !self.authority.callback_visible(&*package_snapshot, event.session_id, cookie.calling_uid)? { continue; }
                let callback: Strong<dyn INativePackageInstallerCallback> =
                    binder::FromIBinder::try_from(binder.clone())
                        .map_err(|status| failures::status_to_callback_failure(status.into()))?;
                let result = match &event.kind {
                    SessionEventKind::Created => callback.r#onSessionCreated(event.session_id),
                    SessionEventKind::BadgingChanged => callback.r#onSessionBadgingChanged(event.session_id),
                    SessionEventKind::ActiveChanged(active) => callback.r#onSessionActiveChanged(event.session_id, *active),
                    SessionEventKind::ProgressChanged(progress) => callback.r#onSessionProgressChanged(event.session_id, *progress),
                    SessionEventKind::Finished(success) => callback.r#onSessionFinished(event.session_id, *success),
                    _ => unreachable!("original five session callback messages"),
                };
                if let Err(status) = result {
                    let original = failures::status_to_callback_failure(status);
                    if !failures::is_remote_callback_failure(&original) { return Err(original); }
                }
            }
            callbacks.finish_typed().map_err(broadcast_failure)?;
        }
        // The existing independent status-result path is not registered in the app-facing
        // RemoteCallbackList. Its payload and terminal removal remain unchanged.
        let _identity = BinderCallingIdentity::clear();
        let status = self
            .runtime()
            .status
            .get(&event.session_id)
            .map(|registration| registration.callback.clone());
        let Some(callback) = status else { return Ok(()); };
        let terminal = matches!(event.kind, SessionEventKind::Result(_));
        let result = match &event.kind {
            SessionEventKind::UserActionRequired { action, reason } => {
                callback.r#onUserActionRequired(event.session_id, action, *reason)
            }
            SessionEventKind::PendingStreaming(message) => {
                callback.r#onPendingStreaming(event.session_id, message)
            }
            SessionEventKind::Result(result) => callback.r#onResult(result),
            _ => Ok(()),
        };
        if terminal || result.is_err() {
            self.remove_status(event.session_id);
        }
        Ok(())
    }

    fn install_status(
        self: &Arc<Self>,
        session_id: i32,
        callback: &Strong<dyn INativePackageInstallerStatusCallback>,
    ) -> Result<(), String> {
        self.remove_status(session_id);
        let id = self.next_callback_id.fetch_add(1, Ordering::Relaxed);
        let mut binder = callback.as_binder();
        self.runtime().status.insert(
            session_id,
            StatusRegistration {
                id,
                callback: callback.clone(),
                binder: binder.clone(),
                death: None,
            },
        );
        if binder.is_remote() {
            let weak = Arc::downgrade(self);
            let mut recipient = DeathRecipient::new(move || {
                if let Some(inner) = weak.upgrade() {
                    inner.remove_status_if(session_id, id);
                }
            });
            if let Err(error) = binder.link_to_death(&mut recipient) {
                self.remove_status_if(session_id, id);
                return Err(format!("status callback linkToDeath: {error:?}"));
            }
            let mut recipient = Some(recipient);
            let attached = {
                let mut runtime = self.runtime();
                if let Some(registration) = runtime.status.get_mut(&session_id) {
                    if registration.id == id {
                        registration.death = recipient.take();
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            };
            if !attached {
                if let Some(mut recipient) = recipient {
                    let _ = binder.unlink_to_death(&mut recipient);
                }
            }
        }
        Ok(())
    }

    fn remove_status_if(&self, session_id: i32, id: u64) {
        let registration = {
            let mut runtime = self.runtime();
            if runtime.status.get(&session_id).map(|item| item.id) == Some(id) {
                runtime.status.remove(&session_id)
            } else {
                None
            }
        };
        if let Some(mut registration) = registration {
            if let Some(mut death) = registration.death.take() {
                let _ = registration.binder.unlink_to_death(&mut death);
            }
        }
    }

    fn remove_status(&self, session_id: i32) {
        let registration = { self.runtime().status.remove(&session_id) };
        if let Some(mut registration) = registration {
            if let Some(mut death) = registration.death.take() {
                let _ = registration.binder.unlink_to_death(&mut death);
            }
        }
    }

    fn register_callback(
        self: &Arc<Self>,
        callback: &Strong<dyn INativePackageInstallerCallback>,
        calling_uid: i32,
        user_check: PackageInstallerUserPredicate,
    ) -> binder::Result<()> {
        let cookie: Arc<dyn std::any::Any + Send + Sync> = Arc::new(CallbackCookie { calling_uid, user_check });
        // Both public registerCallback(userId) and the same-process predicate overload use
        // this ONE original RCL. API-34 ignores register's false on a dead remote callback.
        let _accepted = self.callbacks.register_with_cookie(callback.as_binder(), Some(cookie))?;
        Ok(())
    }

    fn unregister_callback(&self, callback: &Strong<dyn INativePackageInstallerCallback>) -> binder::Result<()> {
        self.callbacks.unregister(&callback.as_binder())?;
        Ok(())
    }

    fn dispatch_package_operation(
        self: &Arc<Self>,
        work: InstallerWork,
        callback: Strong<dyn INativePackageInstallerStatusCallback>,
    ) -> Result<(), String> {
        let scheduler = self.scheduler.clone();
        let _identity = BinderCallingIdentity::clear();
        let completion = Box::new(move |result: NativeInstallResult| {
            if let Err(error) = scheduler.post(Box::new(move || {
                let _identity = BinderCallingIdentity::clear();
                let _ = callback.r#onResult(&result);
            })) {
                log::error!(
                    "PackageInstaller: owner scheduler rejected package-operation result: {error}"
                );
            }
        });
        match work {
            InstallerWork::Uninstall {
                package_name,
                version_code,
                caller_package,
                flags,
                user_id,
                calling_uid,
                silent,
                existing_only,
            } => self.effects.uninstall(
                package_name,
                version_code,
                caller_package,
                flags,
                user_id,
                calling_uid,
                silent,
                existing_only,
                completion,
            ),
            InstallerWork::InstallExisting {
                package_name,
                install_flags,
                install_reason,
                user_id,
                calling_uid,
                install_restricted,
                allowlisted_permissions,
            } => self.effects.install_existing(
                package_name,
                install_flags,
                install_reason,
                user_id,
                calling_uid,
                install_restricted,
                allowlisted_permissions,
                completion,
            ),
            _ => Err("non-external work used with a status callback".to_owned()),
        }
    }

    fn dispatch_constraint_operation(
        self: &Arc<Self>,
        work: InstallerWork,
        callback: Strong<dyn INativeInstallConstraintsCallback>,
    ) -> Result<(), String> {
        let scheduler = self.scheduler.clone();
        let _identity = BinderCallingIdentity::clear();
        let completion = Box::new(move |satisfied: bool| {
            let response = NativePackageInstallerAuthority::constraint_result(satisfied);
            if let Err(error) = scheduler.post(Box::new(move || {
                let _identity = BinderCallingIdentity::clear();
                let _ = callback.r#onResult(&response);
            })) {
                log::error!(
                    "PackageInstaller: owner scheduler rejected constraint result: {error}"
                );
            }
        });
        match work {
            InstallerWork::CheckConstraints {
                request_id,
                package_names,
                constraints,
                timeout_millis,
            } => self.effects.check_install_constraints(
                request_id,
                package_names,
                constraints,
                timeout_millis,
                completion,
            ),
            _ => Err("non-constraint work used with a constraint callback".to_owned()),
        }
    }
}

#[derive(Clone)]
pub struct NativePackageInstallerService {
    inner: Arc<ServiceInner>,
}

/// Same-process concrete PackageInstallerService cast, paired with the ONE Binder originally
/// handed to PackageManager. This is not a lookup registry, a second Binder or a descriptor
/// cast. A consumer must first obtain that Binder through its original PackageManager call.
#[derive(Clone)]
pub struct PackageInstallerCallbackTarget {
    binder: SpIBinder,
    inner: Arc<ServiceInner>,
}
impl PackageInstallerCallbackTarget {
    pub(crate) fn new(service: &NativePackageInstallerService, binder: SpIBinder) -> Self {
        Self { binder, inner: service.inner.clone() }
    }

    pub fn cast_original(&self, binder: &SpIBinder)
        -> Result<Self, native_framework::native_handler_runtime::CallbackFailure> {
        if binder == &self.binder { return Ok(self.clone()); }
        // The original concrete Java cast cannot accept a proxy/another same-named service.
        // Exact foreign class-name error text is unpaired; do not dispatch to a different owner.
        Err(native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, "PackageInstaller concrete cast for a foreign Binder is not paired")))
    }

    /// Original registerCallback(IPackageInstallerCallback, IntPredicate) overload: no public
    /// cross-user check/identity clear is inserted after LauncherApps has verified its caller.
    pub fn register_callback(&self, callback: &Strong<dyn INativePackageInstallerCallback>,
        user_check: PackageInstallerUserPredicate)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let caller = BinderTransactionContext::capture();
        self.inner.register_callback(callback, caller.calling_uid() as i32, user_check)
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)
    }
}

impl NativePackageInstallerService {
    pub(crate) fn from_store(
        environment: Arc<dyn PackageInstallerEnvironment>,
        store: Arc<SessionStore>,
        scheduler: Arc<dyn PackageInstallerScheduler>,
        effects: Arc<dyn PackageInstallerEffects>,
        storage: Arc<LatePackageInstallerStorage>,
    ) -> Result<Self, String> {
        // PackageInstallerService is constructed with PackageManagerService, but API-34 does not
        // read install_sessions.xml until PackageManagerService.systemReady(). The nested Binder
        // can therefore exist while the in-memory session map is still empty.
        // API 34 constructs the nested PackageInstaller Binder with PackageManager before
        // SystemServer starts StorageManagerService.  Keep the D05 authority empty here and make
        // every actual Storage edge require the one later attachment.
        let authority = Arc::new(NativePackageInstallerAuthority::new(
            environment,
            storage.clone(),
        ));
        Ok(Self::new(authority, store, scheduler, effects, storage))
    }

    fn new(
        authority: Arc<NativePackageInstallerAuthority>,
        store: Arc<SessionStore>,
        scheduler: Arc<dyn PackageInstallerScheduler>,
        effects: Arc<dyn PackageInstallerEffects>,
        storage: Arc<LatePackageInstallerStorage>,
    ) -> Self {
        Self {
            inner: Arc::new(ServiceInner {
                authority,
                store,
                scheduler,
                effects,
                storage,
                callbacks: native_framework::native_remote_callback_list::RemoteCallbackList::new(),
                runtime: Mutex::new(RuntimeState::default()),
                next_callback_id: AtomicU64::new(1),
                next_transport_generation: AtomicU64::new(1),
                next_writer_generation: AtomicU64::new(1),
                next_staged_restore_generation: AtomicU64::new(1),
                recovery_dispatched: AtomicBool::new(false),
                system_ready_complete: AtomicBool::new(false),
                staged_restore_dispatched: AtomicBool::new(false),
                ready: AtomicBool::new(false),
                broadcasts_ready: AtomicBool::new(false),
                shutting_down: AtomicBool::new(false),
            }),
        }
    }

    /// Returns the Binder nested under PackageManager's `getPackageInstaller()` method.
    ///
    /// AOSP constructs this Binder with PackageManagerService, before `systemReady`; it is never
    /// registered under an independent ServiceManager name.
    pub(crate) fn into_binder(self) -> Strong<dyn INativePackageInstaller> {
        BnNativePackageInstaller::new_binder(self, BinderFeatures::default())
    }

    /// Attaches D05's sole PackageInstaller Storage authority exactly once.  The outer
    /// PackageManager lifecycle gate rejects attachment after `systemReady`; this inner guard
    /// also rejects a racing/direct attachment while recovery is in progress.
    pub(crate) fn attach_storage(
        &self,
        storage: Arc<dyn PackageInstallerStorage>,
    ) -> Result<(), String> {
        if self.inner.shutting_down.load(Ordering::Acquire) {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        if self.inner.ready.load(Ordering::Acquire)
            || self.inner.recovery_dispatched.load(Ordering::Acquire)
        {
            return Err(
                "PackageInstaller Storage must attach before systemReady reconciliation".to_owned(),
            );
        }
        self.inner.storage.attach(storage)
    }

    pub(crate) fn storage_attached(&self) -> bool {
        self.inner.storage.is_attached()
    }

    pub fn staged_session_source(&self) -> Arc<dyn PackageInstallerStagedSessionSource> {
        Arc::new(StagedSessionSource {
            inner: Arc::downgrade(&self.inner),
        })
    }

    pub(crate) fn streaming_executor(&self) -> Arc<dyn PackageInstallerStreamingExecutor> {
        Arc::new(OwnerStreamingExecutor {
            scheduler: self.inner.scheduler.clone(),
        })
    }

    pub(crate) fn register_staged_apex_transition_observer(
        &self,
        observer: &Arc<dyn PackageInstallerStagedApexTransitionObserver>,
    ) -> StagedApexTransitionRegistration {
        self.inner
            .register_staged_apex_transition_observer(observer)
    }

    pub(crate) fn begin_shutdown(&self) -> Result<(), String> {
        // Revoke every read-only publication before the owner queue is stopped. Existing nested
        // Binder references remain kernel objects owned by PackageManager, but no consumer may
        // observe the session graph as ready after teardown begins.
        self.inner.shutting_down.store(true, Ordering::Release);
        self.inner
            .system_ready_complete
            .store(false, Ordering::Release);
        self.inner
            .staged_restore_dispatched
            .store(false, Ordering::Release);
        self.inner.ready.store(false, Ordering::Release);
        self.inner.broadcasts_ready.store(false, Ordering::Release);
        let staged_restore_completion = {
            let mut runtime = self.inner.runtime();
            runtime.deferred_staged_verifications.clear();
            runtime
                .staged_restore
                .take()
                .and_then(|mut pending| pending.completion.take())
        };
        if let Some(completion) = staged_restore_completion {
            let _ = completion.send(Err(
                "PackageInstaller shut down during staged-session restore".to_owned(),
            ));
        }
        self.inner.teardown_staged_apex_transition_observers();
        self.inner.revoke_all_writers();
        self.inner.effects.shutdown()
    }

    /// Mirrors PackageInstallerService's private Lifecycle at
    /// `PHASE_ACTIVITY_MANAGER_READY`. No queued pre-ready launcher broadcast is replayed.
    pub(crate) fn on_activity_manager_ready(&self) {
        self.inner.broadcasts_ready.store(true, Ordering::Release);
    }

    pub(crate) fn on_installer_package_deleted(
        &self,
        app_id: i32,
        user_id: i32,
    ) -> Result<(), String> {
        let update = self
            .inner
            .authority
            .on_installer_package_deleted(app_id, user_id)?;
        self.inner.apply(update)
    }

    /// Mirrors `PackageInstallerService.systemReady()` after Storage has attached.
    ///
    /// This is only the first PMS lifecycle step: it restores the session graph and reconciles
    /// Storage, but deliberately leaves the staged-session projection fail-closed. The real
    /// `restoreAndApplyStagedSessionIfNeeded()` phase below performs the later StagingManager
    /// recovery and opens that projection.
    pub(crate) fn on_system_ready(&self) -> Result<(), String> {
        if self.inner.shutting_down.load(Ordering::Acquire) {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        if self
            .inner
            .recovery_dispatched
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return if self.inner.system_ready_complete.load(Ordering::Acquire) {
                Ok(())
            } else {
                Err("PackageInstaller boot reconciliation is already in progress".to_owned())
            };
        }
        let result = (|| {
            {
                let _identity = BinderCallingIdentity::clear();
                // StorageManager starts after PackageManager/PackageInstaller construction, but
                // PackageInstallerService.systemReady performs Storage reconciliation before it
                // advances PMS lifecycle state. Require both the exact-once attachment and D05
                // readiness before any restore, expiry, or persistence work.
                self.inner
                    .require_storage("systemReady reconciliation")?
                    .ensure_ready()?;
                self.inner.authority.environment().ensure_ready()?;
                self.inner.effects.ensure_system_ready()?;
            }
            let inner = Arc::clone(&self.inner);
            self.inner
                .scheduler
                .run_sync(Box::new(move || inner.restore_sessions_on_owner_handler()))?;
            if self.inner.shutting_down.load(Ordering::Acquire) {
                return Err("PackageInstaller shut down during boot reconciliation".to_owned());
            }
            self.inner
                .system_ready_complete
                .store(true, Ordering::Release);
            Ok(())
        })();
        if result.is_err() {
            self.inner
                .system_ready_complete
                .store(false, Ordering::Release);
            self.inner
                .recovery_dispatched
                .store(false, Ordering::Release);
        }
        result
    }

    /// Mirrors `PackageManagerService.systemReady()`'s final
    /// `restoreAndApplyStagedSessionIfNeeded()` invocation.
    ///
    /// This must follow [`Self::on_system_ready`] and all of the real Package install,
    /// StagingManager, verification, and D03 consumers. It fails closed if D05's late-attached
    /// Storage endpoint or any required effect is unavailable; it never substitutes an empty
    /// ready session source. Only after the synchronous lifecycle call accepts recovery does the
    /// live staged-session source become queryable by PackageManagerNative.
    pub(crate) fn restore_and_apply_staged_sessions(
        &self,
        boot: StagedRestoreBootFacts,
    ) -> Result<(), String> {
        if self.inner.shutting_down.load(Ordering::Acquire) {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        if !self.inner.system_ready_complete.load(Ordering::Acquire) {
            return Err(
                "PackageInstaller staged-session restore preceded systemReady reconciliation"
                    .to_owned(),
            );
        }
        if self
            .inner
            .staged_restore_dispatched
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return if self.inner.ready.load(Ordering::Acquire) {
                Ok(())
            } else {
                Err("PackageInstaller staged-session restore is already in progress".to_owned())
            };
        }
        let result = (|| {
            if self.inner.scheduler.is_owner_thread() {
                return Err(
                    "PackageInstaller staged restore lifecycle call cannot block its owner Handler"
                        .to_owned(),
                );
            }
            {
                self.inner
                    .require_storage("staged-session restore")?
                    .ensure_ready()?;
                self.inner.authority.environment().ensure_ready()?;
                self.inner.effects.ensure_staged_restore_ready(
                    self.inner.has_recoverable_staged_roots(),
                )?;
            }
            let (completion, receiver) = mpsc::sync_channel(1);
            self.inner.restore_and_apply_staged_sessions_on_lifecycle_thread(boot, completion)?;
            receiver.recv().map_err(|_| {
                "PackageInstaller staged restore authority ended before its batch completion fence"
                    .to_owned()
            })??;
            if self.inner.shutting_down.load(Ordering::Acquire) {
                return Err("PackageInstaller shut down during staged-session restore".to_owned());
            }
            self.inner.ready.store(true, Ordering::Release);
            // Merely completing restoreSessions is not onStagedSessionChanged. In particular,
            // an empty restored graph must not synthesize an APEX observer notification.
            Ok(())
        })();
        if result.is_err() {
            self.inner.ready.store(false, Ordering::Release);
            self.inner
                .staged_restore_dispatched
                .store(false, Ordering::Release);
        }
        result
    }

    /// API-34 StagingManager BOOT_COMPLETED continuation. StagingManager first marks successful
    /// checkpointed APEX sessions and releases its deferred-verification future; only the exact
    /// IDs it accepts are then queued on PackageInstaller's existing Handler.
    pub(crate) fn on_staged_boot_completed(&self) -> Result<(), String> {
        if self.inner.shutting_down.load(Ordering::Acquire)
            || !self.inner.ready.load(Ordering::Acquire)
        {
            return Err(
                "PackageInstaller staged BOOT_COMPLETED preceded restore readiness".to_owned(),
            );
        }
        let deferred = self
            .inner
            .runtime()
            .deferred_staged_verifications
            .keys()
            .copied()
            .collect::<Vec<_>>();
        let accepted = self.inner.effects.on_staged_boot_completed(deferred)?;
        let inner = Arc::clone(&self.inner);
        self.inner.scheduler.run_sync(Box::new(move || {
            inner.resume_deferred_staged_verifications_on_owner_handler(accepted)
        }))
    }

    /// PackageManager's private-volume mount callback. The same mandatory Storage owner performs
    /// discovery and cleanup; no PackageInstaller thread or path authority is introduced.
    pub(crate) fn on_private_volume_mounted(&self, volume_uuid: &str) -> Result<(), String> {
        if !self.inner.ready.load(Ordering::Acquire) {
            return Err("PackageInstaller is not system-ready".to_owned());
        }
        let _identity = BinderCallingIdentity::clear();
        let claimed = self
            .inner
            .authority
            .claimed_stage_requests(Some(volume_uuid))?;
        let storage = self
            .inner
            .require_storage("private-volume stage reconciliation")?;
        let receipts = storage.reconcile_stages(Some(volume_uuid), claimed.clone())?;
        if let Err(error) = self
            .inner
            .authority
            .install_reconciled_stage_leases(&claimed, receipts.clone())
        {
            for receipt in receipts {
                if let Err(discard) = storage.discard_stage_receipt(receipt) {
                    log::error!(
                        "PackageInstaller failed releasing rejected mount receipt: {discard}"
                    );
                }
            }
            return Err(error);
        }
        Ok(())
    }

    /// Runs API-34 PackageInstaller's low-storage stage reclamation for one private volume.
    ///
    /// PackageInstaller remains the session-age and abandon authority. Storage receives only the
    /// exact younger session capabilities to retain and performs all directory discovery and
    /// deletion. `RemoveStage` work produced by the normal abandon transition is coalesced into
    /// that synchronous Storage operation so the same stage capability is never retired twice.
    fn free_stage_dirs_for_low_storage(&self, volume_uuid: Option<&str>) -> Result<(), String> {
        if self.inner.shutting_down.load(Ordering::Acquire) {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        if !self.inner.ready.load(Ordering::Acquire) {
            return Err("PackageInstaller is not system-ready".to_owned());
        }
        let _identity = BinderCallingIdentity::clear();
        let (mut update, retained) = self.inner.authority.free_stage_dirs(volume_uuid)?;
        update
            .work
            .retain(|work| !matches!(work, InstallerWork::RemoveStage { .. }));
        self.inner.apply(update)?;
        self.inner
            .require_storage("low-storage stage reclamation")?
            .free_stage_dirs(volume_uuid, retained)
    }

    fn transaction(&self) -> BinderTransactionContext {
        BinderTransactionContext::capture()
    }
}

impl Interface for NativePackageInstallerService {}

impl PackageInstallerLowStorageSource for NativePackageInstallerService {
    fn free_stage_dirs(&self, volume_uuid: Option<&str>) -> Result<(), String> {
        self.free_stage_dirs_for_low_storage(volume_uuid)
    }
}

impl INativePackageInstaller for NativePackageInstallerService {
    fn r#createSession(
        &self,
        params: &NativeInstallSessionParams,
        installer_package_name: &str,
        installer_attribution_tag: Option<&str>,
        user_id: i32,
    ) -> binder::Result<i32> {
        let transaction = self.transaction();
        let mut params = params.clone();
        if let Some(icon) = params.appIconPng.as_deref() {
            params.appIconPng = Some(
                self.inner
                    .effects
                    .normalize_icon(icon)
                    .map_err(illegal_argument)?,
            );
        }
        let calling_uid = binder_uid(&transaction)?;
        let install_volume_caller = PackageInstallerInstallVolumeCallerContext::from_binder_call(
            calling_uid,
            transaction.calling_pid(),
            installer_package_name,
        );
        let (id, update) = self
            .inner
            .authority
            .create_session(
                params,
                installer_attribution_tag,
                user_id,
                &install_volume_caller,
                |environment, package_snapshot, caller, params| {
                    // API-34 clears identity only around automatic resolveInstallVolume. All
                    // caller/package, permission, AppsFilter and session-admission decisions ran
                    // above under the original transaction identity. RAII restores identity on
                    // success and every error/unwind path before createSession continues.
                    let _identity = BinderCallingIdentity::clear();
                    resolve_install_volume(environment, package_snapshot, caller, params)
                },
            )
            .map_err(authority_status)?;
        self.inner.apply(update).map_err(illegal_state)?;
        Ok(id)
    }

    fn r#updateSessionAppIcon(
        &self,
        session_id: i32,
        app_icon_png: Option<&[u8]>,
    ) -> binder::Result<()> {
        let transaction = self.transaction();
        let icon = if let Some(icon) = app_icon_png {
            let _identity = BinderCallingIdentity::clear();
            Some(
                self.inner
                    .effects
                    .normalize_icon(icon)
                    .map_err(illegal_argument)?,
            )
        } else {
            None
        };
        let update = self
            .inner
            .authority
            .update_icon(session_id, icon, binder_uid(&transaction)?)
            .map_err(authority_status)?;
        self.inner.apply(update).map_err(illegal_state)
    }

    fn r#updateSessionAppLabel(
        &self,
        session_id: i32,
        app_label: Option<&str>,
    ) -> binder::Result<()> {
        let transaction = self.transaction();
        let update = self
            .inner
            .authority
            .update_label(session_id, app_label, binder_uid(&transaction)?)
            .map_err(authority_status)?;
        self.inner.apply(update).map_err(illegal_state)
    }

    fn r#abandonSession(&self, session_id: i32) -> binder::Result<()> {
        let transaction = self.transaction();
        let update = self
            .inner
            .authority
            .abandon(session_id, binder_uid(&transaction)?)
            .map_err(authority_status)?;
        self.inner.apply(update).map_err(illegal_state)
    }

    fn r#openSession(
        &self,
        session_id: i32,
    ) -> binder::Result<Strong<dyn INativePackageInstallerSession>> {
        let transaction = self.transaction();
        let calling_uid = binder_uid(&transaction)?;
        // Storage preparation is intentionally before publishing `active=true`.  A failed
        // mkdir/restorecon must not leave an observable opened session behind.
        let stage_for_open = {
            let _identity = BinderCallingIdentity::clear();
            self.inner
                .authority
                .stage_for_open(session_id, calling_uid, transaction.calling_pid())
        }
        .map_err(authority_status)?;
        let lease = match stage_for_open {
            None => None,
            Some(StageLeaseAcquire::Existing(lease)) => Some(lease),
            Some(StageLeaseAcquire::Request(request)) => {
                let storage = self
                    .inner
                    .require_storage("openSession stage preparation")
                    .map_err(illegal_state)?;
                let receipt = {
                    let _identity = BinderCallingIdentity::clear();
                    storage.ensure_stage(&request)
                }
                .map_err(illegal_state)?;
                let lease = match self.inner.authority.accept_stage_lease(receipt.clone()) {
                    Ok(lease) => lease,
                    Err(error) => {
                        let rollback = {
                            let _identity = BinderCallingIdentity::clear();
                            storage.discard_stage_receipt(receipt)
                        };
                        return Err(authority_status(match rollback {
                            Ok(()) => error,
                            Err(rollback) => format!(
                                "{error}; Storage failed rolling back rejected stage receipt: {rollback}"
                            ),
                        }));
                    }
                };
                Some(lease)
            }
        };
        let transport_generation = self
            .inner
            .next_transport_generation()
            .map_err(illegal_state)?;
        let (update, session_generation) = {
            let _identity = BinderCallingIdentity::clear();
            self.inner.authority.open_session(
                session_id,
                calling_uid,
                transaction.calling_pid(),
                lease.as_ref(),
            )
        }
        .map_err(authority_status)?;
        self.inner.apply(update).map_err(illegal_state)?;
        Ok(BnNativePackageInstallerSession::new_binder(
            SessionTransport {
                inner: Arc::downgrade(&self.inner),
                session_id,
                session_generation,
                transport_generation,
                closed: AtomicBool::new(false),
            },
            BinderFeatures::default(),
        ))
    }

    fn r#getSessionInfo(
        &self,
        session_id: i32,
    ) -> binder::Result<Option<NativeInstallSessionInfo>> {
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let _identity = BinderCallingIdentity::clear();
        self.inner
            .authority
            .query_info(session_id, uid, transaction.calling_pid(), true)
            .map_err(authority_status)
    }

    fn r#getAllSessions(&self, user_id: i32) -> binder::Result<Vec<NativeInstallSessionInfo>> {
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let _identity = BinderCallingIdentity::clear();
        self.inner
            .authority
            .all_sessions(user_id, uid, transaction.calling_pid())
            .map_err(authority_status)
    }

    fn r#getMySessions(
        &self,
        installer_package_name: &str,
        user_id: i32,
    ) -> binder::Result<Vec<NativeInstallSessionInfo>> {
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let _identity = BinderCallingIdentity::clear();
        self.inner
            .authority
            .my_sessions(
                installer_package_name,
                user_id,
                uid,
                transaction.calling_pid(),
            )
            .map_err(authority_status)
    }

    fn r#getStagedSessions(&self) -> binder::Result<Vec<NativeInstallSessionInfo>> {
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let _identity = BinderCallingIdentity::clear();
        self.inner
            .authority
            .staged_sessions(uid, transaction.calling_pid())
            .map_err(authority_status)
    }

    fn r#registerCallback(
        &self,
        callback: &Strong<dyn INativePackageInstallerCallback>,
        user_id: i32,
    ) -> binder::Result<()> {
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        self.inner
            .authority
            .environment()
            .enforce_cross_user(
                uid,
                transaction.calling_pid(),
                user_id,
                true,
                false,
                "registerCallback",
            )
            .map_err(authority_status)?;
        self.inner
            .register_callback(callback, uid, Arc::new(move |event_user| Ok(user_id == event_user)))
    }

    fn r#unregisterCallback(
        &self,
        callback: &Strong<dyn INativePackageInstallerCallback>,
    ) -> binder::Result<()> {
        self.inner.unregister_callback(callback)
    }

    fn r#uninstall(
        &self,
        package_name: &str,
        version_code: i64,
        caller_package_name: &str,
        flags: i32,
        user_id: i32,
        callback: &Strong<dyn INativePackageInstallerStatusCallback>,
    ) -> binder::Result<()> {
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let update = {
            let _identity = BinderCallingIdentity::clear();
            self.inner.authority.uninstall(
                package_name,
                version_code,
                caller_package_name,
                flags,
                user_id,
                uid,
                transaction.calling_pid(),
                false,
            )
        }
        .map_err(authority_status)?;
        let work = update
            .work
            .into_iter()
            .next()
            .ok_or_else(|| illegal_state("missing uninstall work"))?;
        self.inner
            .dispatch_package_operation(work, callback.clone())
            .map_err(illegal_state)
    }

    fn r#uninstallExistingPackage(
        &self,
        package_name: &str,
        version_code: i64,
        caller_package_name: &str,
        user_id: i32,
        callback: &Strong<dyn INativePackageInstallerStatusCallback>,
    ) -> binder::Result<()> {
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let update = {
            let _identity = BinderCallingIdentity::clear();
            self.inner.authority.uninstall(
                package_name,
                version_code,
                caller_package_name,
                0,
                user_id,
                uid,
                transaction.calling_pid(),
                true,
            )
        }
        .map_err(authority_status)?;
        let work = update
            .work
            .into_iter()
            .next()
            .ok_or_else(|| illegal_state("missing uninstall work"))?;
        self.inner
            .dispatch_package_operation(work, callback.clone())
            .map_err(illegal_state)
    }

    fn r#installExistingPackage(
        &self,
        package_name: &str,
        install_flags: i32,
        install_reason: i32,
        user_id: i32,
        allowlisted_permissions: &[String],
        callback: &Strong<dyn INativePackageInstallerStatusCallback>,
    ) -> binder::Result<()> {
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let update = {
            let _identity = BinderCallingIdentity::clear();
            self.inner.authority.install_existing(
                package_name,
                install_flags,
                install_reason,
                user_id,
                allowlisted_permissions,
                uid,
                transaction.calling_pid(),
            )
        }
        .map_err(authority_status)?;
        let work = update
            .work
            .into_iter()
            .next()
            .ok_or_else(|| illegal_state("missing install-existing work"))?;
        self.inner
            .dispatch_package_operation(work, callback.clone())
            .map_err(illegal_state)
    }

    fn r#setPermissionsResult(&self, session_id: i32, accepted: bool) -> binder::Result<()> {
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let allowed = {
            let _identity = BinderCallingIdentity::clear();
            self.inner.authority.environment().has_permission(
                uid,
                transaction.calling_pid(),
                super::state::PERMISSION_INSTALL_PACKAGES,
            )
        }
        .map_err(authority_status)?;
        if !allowed {
            return Err(security("missing INSTALL_PACKAGES"));
        }
        let update = self
            .inner
            .authority
            .set_permissions_result(session_id, accepted)
            .map_err(authority_status)?;
        self.inner.apply(update).map_err(illegal_state)
    }

    fn r#bypassNextStagedInstallerCheck(&self, value: bool) -> binder::Result<()> {
        let transaction = self.transaction();
        self.inner
            .authority
            .set_bypass_staged(value, binder_uid(&transaction)?)
            .map_err(authority_status)
    }

    fn r#bypassNextAllowedApexUpdateCheck(&self, value: bool) -> binder::Result<()> {
        let transaction = self.transaction();
        self.inner
            .authority
            .set_bypass_apex(value, binder_uid(&transaction)?)
            .map_err(authority_status)
    }

    fn r#disableVerificationForUid(&self, uid: i32) -> binder::Result<()> {
        let transaction = self.transaction();
        self.inner
            .authority
            .disable_verification_for_uid(uid, binder_uid(&transaction)?)
            .map_err(authority_status)
    }

    fn r#setAllowUnlimitedSilentUpdates(
        &self,
        installer_package_name: Option<&str>,
    ) -> binder::Result<()> {
        let transaction = self.transaction();
        self.inner
            .authority
            .set_unlimited_silent_updates(installer_package_name, binder_uid(&transaction)?)
            .map_err(authority_status)
    }

    fn r#setSilentUpdatesThrottleTime(&self, seconds: i64) -> binder::Result<()> {
        let transaction = self.transaction();
        self.inner
            .authority
            .set_silent_throttle(seconds, binder_uid(&transaction)?)
            .map_err(authority_status)
    }

    fn r#checkInstallConstraints(
        &self,
        installer_package_name: &str,
        package_names: &[String],
        constraints: &NativeInstallConstraints,
        timeout_millis: i64,
        callback: &Strong<dyn INativeInstallConstraintsCallback>,
    ) -> binder::Result<()> {
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let (_, update) = {
            let _identity = BinderCallingIdentity::clear();
            self.inner.authority.check_constraints(
                installer_package_name,
                package_names,
                constraints,
                timeout_millis,
                uid,
            )
        }
        .map_err(authority_status)?;
        let work = update
            .work
            .into_iter()
            .next()
            .ok_or_else(|| illegal_state("missing constraints work"))?;
        self.inner
            .dispatch_constraint_operation(work, callback.clone())
            .map_err(illegal_state)
    }
}

struct SessionTransport {
    inner: Weak<ServiceInner>,
    session_id: i32,
    session_generation: u64,
    transport_generation: u64,
    closed: AtomicBool,
}

impl SessionTransport {
    fn inner(&self) -> binder::Result<Arc<ServiceInner>> {
        if self.closed.load(Ordering::Acquire) {
            return Err(StatusCode::DEAD_OBJECT.into());
        }
        let inner = self
            .inner
            .upgrade()
            .ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))?;
        inner
            .authority
            .validate_session_transport(self.session_id, self.session_generation)
            .map_err(authority_status)?;
        Ok(inner)
    }

    fn transaction(&self) -> BinderTransactionContext {
        BinderTransactionContext::capture()
    }

    fn close_once(&self, caller_uid: i32) -> binder::Result<()> {
        let Some(inner) = self.inner.upgrade() else { return Ok(()) };
        inner
            .authority
            .validate_session_close(self.session_id, self.session_generation, caller_uid)
            .map_err(authority_status)?;
        if self.closed.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let revoke = inner.revoke_transport_writers(self.transport_generation);
        let update = inner
            .authority
            .close_session_capability(self.session_id, self.session_generation);
        inner.apply(update).map_err(illegal_state)?;
        revoke.map_err(illegal_state)
    }
}

impl Drop for SessionTransport {
    fn drop(&mut self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        let Some(inner) = self.inner.upgrade() else { return };
        let weak = Arc::downgrade(&inner);
        let session_id = self.session_id;
        let session_generation = self.session_generation;
        let transport_generation = self.transport_generation;
        if let Err(error) = inner.scheduler.post(Box::new(move || {
            let Some(inner) = weak.upgrade() else { return };
            if let Err(error) = inner.revoke_transport_writers(transport_generation) {
                log::error!("PackageInstaller session Binder death revoke failed: {error}");
            }
            let update = inner
                .authority
                .close_session_capability(session_id, session_generation);
            if let Err(error) = inner.apply(update) {
                log::error!("PackageInstaller session Binder death close failed: {error}");
            }
        })) {
            log::error!("PackageInstaller Handler rejected session Binder death: {error}");
        }
    }
}

impl Interface for SessionTransport {}

impl INativePackageInstallerSession for SessionTransport {
    fn r#setClientProgress(&self, progress: f32) -> binder::Result<()> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let update = inner
            .authority
            .set_progress(self.session_id, progress, false, binder_uid(&transaction)?)
            .map_err(authority_status)?;
        inner.apply(update).map_err(illegal_state)
    }

    fn r#addClientProgress(&self, progress: f32) -> binder::Result<()> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let update = inner
            .authority
            .set_progress(self.session_id, progress, true, binder_uid(&transaction)?)
            .map_err(authority_status)?;
        inner.apply(update).map_err(illegal_state)
    }

    fn r#getNames(&self) -> binder::Result<Vec<String>> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let (stage, known) = {
            let _identity = BinderCallingIdentity::clear();
            inner
                .authority
                .names(self.session_id, uid, transaction.calling_pid())
        }
        .map_err(authority_status)?;
        if !known.is_empty() {
            return Ok(known);
        }
        let Some(stage) = stage else { return Ok(Vec::new()) };
        let _identity = BinderCallingIdentity::clear();
        inner
            .require_storage("getNames stage listing")
            .and_then(|storage| storage.list_stage(&stage))
            .map_err(illegal_state)
    }

    fn r#openWrite(
        &self,
        name: &str,
        offset_bytes: i64,
        length_bytes: i64,
    ) -> binder::Result<ParcelFileDescriptor> {
        if offset_bytes < 0 || length_bytes < -1 {
            return Err(illegal_argument("invalid offset or length"));
        }
        let transaction = self.transaction();
        let calling_uid = binder_uid(&transaction)?;
        let inner = self.inner()?;
        let writer_generation = inner.next_writer_generation().map_err(illegal_state)?;
        let permit = inner
            .authority
            .begin_stage_write(self.session_id, name, calling_uid)
            .map_err(authority_status)?;
        let lease = permit.lease.clone();
        let request = StageWriteRequest::from_stage_write_permit(
            permit,
            writer_generation,
            name.to_owned(),
            offset_bytes,
            length_bytes,
            0o644,
            calling_uid,
        );
        if let Err(error) = inner.begin_open_writer_registration(OpeningWriterRegistration {
            writer_generation,
            transport_generation: self.transport_generation,
            session_id: self.session_id,
            session_generation: self.session_generation,
            lease_generation: lease.lease_generation,
            early_completion: None,
        }) {
            let update = inner
                .authority
                .finish_stage_write(
                    self.session_id,
                    self.session_generation,
                    lease.lease_generation,
                    false,
                )
                .map_err(authority_status)?;
            inner.apply(update).map_err(illegal_state)?;
            return Err(illegal_state(error));
        }
        if self.closed.load(Ordering::Acquire)
            || inner
                .authority
                .validate_session_transport(self.session_id, self.session_generation)
                .is_err()
        {
            if let Some(writer) = inner.cancel_opening_writer(writer_generation) {
                let update = inner
                    .authority
                    .finish_stage_write(
                        writer.session_id,
                        writer.session_generation,
                        writer.lease_generation,
                        false,
                    )
                    .map_err(authority_status)?;
                inner.apply(update).map_err(illegal_state)?;
            }
            return Err(illegal_state(
                "PackageInstaller session closed while opening writer",
            ));
        }
        let weak = Arc::downgrade(&inner);
        // API 34 restores the narrow `new File(stageDir, name)` identity scope before opening the
        // target and calling StorageManager.allocateBytes. Path construction belongs to Storage
        // in this Native split, so do not clear the inbound identity across the Storage effect.
        // Storage instead consumes the explicit request facts and must not read ambient Binder.
        let opened = inner
            .require_storage("openWrite stage write")
            .map_err(StageWriteFailure::from)
            .and_then(|storage| {
                storage.open_write(
                    request,
                    Box::new(move |result| {
                        ServiceInner::post_open_writer_closed(weak, writer_generation, result)
                    }),
                )
            });
        let opened = match opened {
            Ok(opened) => opened,
            Err(error) => {
                if let Some(writer) = inner.cancel_opening_writer(writer_generation) {
                    let update = inner
                        .authority
                        .finish_stage_write(
                            writer.session_id,
                            writer.session_generation,
                            writer.lease_generation,
                            false,
                        )
                        .map_err(authority_status)?;
                    inner.apply(update).map_err(illegal_state)?;
                }
                return Err(stage_write_status(error));
            }
        };
        if let Err(error) = inner.register_open_writer(writer_generation, opened.control.clone()) {
            let _ = opened.control.revoke();
            return Err(illegal_state(error));
        }
        Ok(opened.client_fd)
    }

    fn r#stageFile(
        &self,
        name: &str,
        offset_bytes: i64,
        length_bytes: i64,
        source: &ParcelFileDescriptor,
    ) -> binder::Result<()> {
        if offset_bytes < 0 || length_bytes < -1 {
            return Err(illegal_argument("invalid offset or length"));
        }
        let transaction = self.transaction();
        let calling_uid = binder_uid(&transaction)?;
        let inner = self.inner()?;
        let writer_generation = inner.next_writer_generation().map_err(illegal_state)?;
        let permit = inner
            .authority
            .begin_stage_write(self.session_id, name, calling_uid)
            .map_err(authority_status)?;
        let lease = permit.lease.clone();
        let request = StageWriteRequest::from_stage_write_permit(
            permit,
            writer_generation,
            name.to_owned(),
            offset_bytes,
            length_bytes,
            0o644,
            calling_uid,
        );
        // As with openWrite, API 34 restores its local File-construction identity scope before
        // fstat/allocation/copy. Keep the incoming identity intact across this Storage effect;
        // Storage consumes the immutable request facts instead of ambient Binder identity.
        let result = inner
            .require_storage("stageFile stage write")
            .map_err(StageWriteFailure::from)
            .and_then(|storage| storage.stage_file(request, source, false));
        let update = inner
            .authority
            .finish_stage_write(
                self.session_id,
                self.session_generation,
                lease.lease_generation,
                result.is_ok(),
            )
            .map_err(authority_status)?;
        inner.apply(update).map_err(illegal_state)?;
        result.map_err(stage_write_status)
    }

    fn r#stageViaHardLink(&self, target: &str) -> binder::Result<()> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let stage = inner
            .authority
            .stage_via_hard_link(self.session_id, target, binder_uid(&transaction)?)
            .map_err(authority_status)?;
        inner
            .require_storage("stageViaHardLink stage mutation")
            .and_then(|storage| storage.stage_via_hard_link(&stage, target))
            .map_err(illegal_state)
    }

    fn r#openRead(&self, name: &str) -> binder::Result<Option<ParcelFileDescriptor>> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let stage = {
            let _identity = BinderCallingIdentity::clear();
            inner
                .authority
                .read_stage(self.session_id, name, uid, transaction.calling_pid())
        }
        .map_err(authority_status)?;
        let _identity = BinderCallingIdentity::clear();
        inner
            .require_storage("openRead stage access")
            .and_then(|storage| storage.open_read(&stage, name))
            .map(Some)
            .map_err(illegal_state)
    }

    fn r#removeSplit(&self, split_name: &str) -> binder::Result<()> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let calling_uid = binder_uid(&transaction)?;
        let (stage, marker) = inner
            .authority
            .prepare_remove_split(self.session_id, split_name, calling_uid)
            .map_err(authority_status)?;
        {
            let _identity = BinderCallingIdentity::clear();
            inner
                .require_storage("removeSplit stage mutation")
                .and_then(|storage| storage.create_remove_marker(&stage, &marker))
                .map_err(illegal_state)?;
        }
        let update = inner
            .authority
            .record_removed_split(self.session_id, split_name, calling_uid)
            .map_err(authority_status)?;
        inner.apply(update).map_err(illegal_state)
    }

    fn r#setChecksums(
        &self,
        name: &str,
        checksums: &[NativeChecksum],
        signature: &[u8],
    ) -> binder::Result<()> {
        if checksums.is_empty() {
            return Ok(());
        }
        let inner = self.inner()?;
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let installer_package = inner
            .authority
            .checksum_installer_package(self.session_id)
            .map_err(authority_status)?;
        {
            let _identity = BinderCallingIdentity::clear();
            inner
                .authority
                .environment()
                .check_package(uid, &installer_package)
                .map_err(authority_status)?;
        }
        if !signature.is_empty() {
            let _identity = BinderCallingIdentity::clear();
            inner
                .effects
                .verify_checksum_signature(checksums, signature)
                .map_err(illegal_argument)?;
        }
        let update = inner
            .authority
            .set_checksums(self.session_id, name, checksums, signature, uid)
            .map_err(authority_status)?;
        inner.apply(update).map_err(illegal_state)
    }

    fn r#requestChecksums(
        &self,
        name: &str,
        optional: i32,
        required: i32,
        trusted_installers: Option<&[Option<NativeTrustedInstaller>]>,
        callback: &Strong<dyn INativeChecksumsReadyCallback>,
    ) -> binder::Result<()> {
        if optional < 0 || required < 0 {
            return Err(illegal_argument("negative checksum type mask"));
        }
        let inner = self.inner()?;
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let (stage, installer_package) = {
            let _identity = BinderCallingIdentity::clear();
            inner
                .authority
                .checksum_request(self.session_id, name, uid, transaction.calling_pid())
        }
        .map_err(authority_status)?;
        let trusted_installer_policy = trusted_installer_policy(trusted_installers)?;
        let callback = callback.clone();
        let _identity = BinderCallingIdentity::clear();
        inner
            .effects
            .request_checksums(
                PackageChecksumRequest {
                    stage,
                    name: name.to_owned(),
                    installer_package,
                    optional,
                    required,
                    trusted_installer_policy,
                },
                Box::new(move |checksums| {
                    // Package invokes this once on PackageManagerBg. AOSP delivers from that
                    // completion directly to the original Binder callback; PI must not insert a
                    // second Handler hop because that changes ordering against both owner queues.
                    let _identity = BinderCallingIdentity::clear();
                    if let Err(error) = callback.r#onChecksumsReady(&checksums) {
                        log::warn!("PackageInstaller: checksum callback delivery failed: {error}");
                    }
                }),
            )
            .map_err(checksum_start_status)
    }

    fn r#close(&self) -> binder::Result<()> {
        let transaction = self.transaction();
        self.close_once(binder_uid(&transaction)?)
    }

    fn r#commit(
        &self,
        callback: &Strong<dyn INativePackageInstallerStatusCallback>,
        for_transferred: bool,
    ) -> binder::Result<()> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        inner
            .install_status(self.session_id, callback)
            .map_err(illegal_state)?;
        let uid = binder_uid(&transaction)?;
        let update = match {
            let _identity = BinderCallingIdentity::clear();
            inner.authority.commit(
                self.session_id,
                for_transferred,
                uid,
                transaction.calling_pid(),
            )
        } {
            Ok(update) => update,
            Err(error) => {
                inner.remove_status(self.session_id);
                return Err(authority_status(error));
            }
        };
        if let Err(error) = inner.apply(update) {
            inner.remove_status(self.session_id);
            return Err(illegal_state(error));
        }
        Ok(())
    }

    fn r#transfer(&self, package_name: &str) -> binder::Result<()> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let update = {
            let _identity = BinderCallingIdentity::clear();
            inner.authority.transfer(self.session_id, package_name, uid)
        }
        .map_err(authority_status)?;
        inner.apply(update).map_err(illegal_state)
    }

    fn r#abandon(&self) -> binder::Result<()> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let update = inner
            .authority
            .abandon(self.session_id, binder_uid(&transaction)?)
            .map_err(authority_status)?;
        inner.apply(update).map_err(illegal_state)
    }

    fn r#seal(&self) -> binder::Result<()> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let update = inner
            .authority
            .seal(self.session_id, binder_uid(&transaction)?)
            .map_err(authority_status)?;
        inner.apply(update).map_err(illegal_state)
    }

    fn r#fetchPackageNames(&self) -> binder::Result<Vec<String>> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let ids = inner
            .authority
            .fetch_session_ids(self.session_id, binder_uid(&transaction)?)
            .map_err(authority_status)?;
        let _identity = BinderCallingIdentity::clear();
        let stages = inner
            .authority
            .fetch_package_name_stages(&ids)
            .map_err(authority_status)?;
        let storage = inner
            .require_storage("fetchPackageNames APK-lite parsing")
            .map_err(illegal_state)?;
        let mut package_names = Vec::with_capacity(stages.len());
        for (session_id, stage) in stages {
            let names = storage.list_stage(&stage).map_err(illegal_state)?;
            let added_name = names
                .into_iter()
                .find(|name| super::apk_lite::is_added_apk_candidate(name))
                .ok_or_else(|| {
                    illegal_state(format!(
                        "Can't fetch package name for session={session_id}: no added APK"
                    ))
                })?;
            let apk = storage
                .open_read(&stage, &added_name)
                .map_err(illegal_state)?;
            package_names.push(super::apk_lite::package_name(&apk).map_err(|error| {
                illegal_state(format!(
                    "Can't parse package for session={session_id} file={added_name:?}: {error}"
                ))
            })?);
        }
        Ok(package_names)
    }

    fn r#getDataLoaderParams(&self) -> binder::Result<Option<NativeDataLoaderParams>> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let _identity = BinderCallingIdentity::clear();
        inner
            .authority
            .data_loader_params(self.session_id, uid, transaction.calling_pid())
            .map_err(authority_status)
    }

    fn r#addInstallationFile(&self, file: &NativeInstallationFile) -> binder::Result<()> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let update = inner
            .authority
            .add_installation_file(
                self.session_id,
                file,
                binder_uid(&transaction)?,
                transaction.calling_pid(),
            )
            .map_err(authority_status)?;
        inner.apply(update).map_err(illegal_state)
    }

    fn r#removeInstallationFile(&self, location: i32, name: &str) -> binder::Result<()> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let update = inner
            .authority
            .remove_installation_file(
                self.session_id,
                location,
                name,
                binder_uid(&transaction)?,
                transaction.calling_pid(),
            )
            .map_err(authority_status)?;
        inner.apply(update).map_err(illegal_state)
    }

    fn r#isMultiPackage(&self) -> binder::Result<bool> {
        Ok(self
            .inner()?
            .authority
            .session_properties(self.session_id)
            .map_err(authority_status)?
            .0)
    }

    fn r#getChildSessionIds(&self) -> binder::Result<Vec<i32>> {
        Ok(self
            .inner()?
            .authority
            .session_properties(self.session_id)
            .map_err(authority_status)?
            .1)
    }

    fn r#addChildSessionId(&self, child_session_id: i32) -> binder::Result<()> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let update = inner
            .authority
            .add_child(self.session_id, child_session_id, binder_uid(&transaction)?)
            .map_err(authority_status)?;
        inner.apply(update).map_err(illegal_state)
    }

    fn r#removeChildSessionId(&self, child_session_id: i32) -> binder::Result<()> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let update = inner
            .authority
            .remove_child(self.session_id, child_session_id, binder_uid(&transaction)?)
            .map_err(authority_status)?;
        inner.apply(update).map_err(illegal_state)
    }

    fn r#getParentSessionId(&self) -> binder::Result<i32> {
        Ok(self
            .inner()?
            .authority
            .session_properties(self.session_id)
            .map_err(authority_status)?
            .2)
    }

    fn r#isStaged(&self) -> binder::Result<bool> {
        Ok(self
            .inner()?
            .authority
            .session_properties(self.session_id)
            .map_err(authority_status)?
            .3)
    }

    fn r#getInstallFlags(&self) -> binder::Result<i32> {
        Ok(self
            .inner()?
            .authority
            .session_properties(self.session_id)
            .map_err(authority_status)?
            .4)
    }

    fn r#requestUserPreapproval(
        &self,
        details: &NativePreapprovalDetails,
        callback: &Strong<dyn INativePackageInstallerStatusCallback>,
    ) -> binder::Result<()> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let mut details = details.clone();
        if let Some(icon) = details.iconPng.as_deref() {
            let _identity = BinderCallingIdentity::clear();
            details.iconPng = Some(
                inner
                    .effects
                    .normalize_icon(icon)
                    .map_err(illegal_argument)?,
            );
        }
        inner
            .install_status(self.session_id, callback)
            .map_err(illegal_state)?;
        let update = match {
            let _identity = BinderCallingIdentity::clear();
            inner
                .authority
                .request_preapproval(self.session_id, &details, uid)
        } {
            Ok(update) => update,
            Err(error) => {
                inner.remove_status(self.session_id);
                return Err(authority_status(error));
            }
        };
        if let Err(error) = inner.apply(update) {
            inner.remove_status(self.session_id);
            return Err(illegal_state(error));
        }
        Ok(())
    }

    fn r#isApplicationEnabledSettingPersistent(&self) -> binder::Result<bool> {
        Ok(self
            .inner()?
            .authority
            .session_properties(self.session_id)
            .map_err(authority_status)?
            .5)
    }

    fn r#isRequestUpdateOwnership(&self) -> binder::Result<bool> {
        Ok(self
            .inner()?
            .authority
            .session_properties(self.session_id)
            .map_err(authority_status)?
            .6)
    }

    fn r#getAppMetadata(&self) -> binder::Result<Option<ParcelFileDescriptor>> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let stage = inner
            .authority
            .app_metadata_stage(self.session_id, binder_uid(&transaction)?, true)
            .map_err(authority_status)?;
        let _identity = BinderCallingIdentity::clear();
        if !inner
            .require_storage("getAppMetadata stage listing")
            .and_then(|storage| storage.list_stage(&stage))
            .map_err(illegal_state)?
            .iter()
            .any(|name| name == APP_METADATA_FILE_NAME)
        {
            return Ok(None);
        }
        inner
            .require_storage("getAppMetadata stage access")
            .and_then(|storage| storage.open_read(&stage, APP_METADATA_FILE_NAME))
            .map(Some)
            .map_err(illegal_state)
    }

    fn r#setAppMetadata(
        &self,
        source: &ParcelFileDescriptor,
        length_bytes: i64,
    ) -> binder::Result<()> {
        if !(0..=MAX_APP_METADATA_BYTES).contains(&length_bytes) {
            return Err(illegal_argument(format!(
                "App metadata exceeds {MAX_APP_METADATA_BYTES} bytes"
            )));
        }
        let transaction = self.transaction();
        let calling_uid = binder_uid(&transaction)?;
        let inner = self.inner()?;
        let writer_generation = inner.next_writer_generation().map_err(illegal_state)?;
        let permit = inner
            .authority
            .begin_stage_write(self.session_id, APP_METADATA_FILE_NAME, calling_uid)
            .map_err(authority_status)?;
        let lease = permit.lease.clone();
        let request = StageWriteRequest::from_stage_write_permit(
            permit,
            writer_generation,
            APP_METADATA_FILE_NAME.to_owned(),
            0,
            length_bytes,
            0o640,
            calling_uid,
        );
        // API 34 restores identity before its target open/allocation path. The metadata copy is
        // still a real stage write, so it carries the same explicit allocation capability rather
        // than executing Storage under a cleared ambient caller identity.
        let result = inner
            .require_storage("setAppMetadata stage write")
            .map_err(StageWriteFailure::from)
            .and_then(|storage| storage.stage_file(request, source, true));
        let finish = inner
            .authority
            .finish_stage_write(
                self.session_id,
                self.session_generation,
                lease.lease_generation,
                result.is_ok(),
            )
            .map_err(authority_status)?;
        inner.apply(finish).map_err(illegal_state)?;
        result.map_err(stage_write_status)?;
        let update = inner
            .authority
            .set_app_metadata(self.session_id, length_bytes, true, calling_uid)
            .map_err(authority_status)?;
        inner.apply(update).map_err(illegal_state)
    }

    fn r#removeAppMetadata(&self) -> binder::Result<()> {
        let inner = self.inner()?;
        let transaction = self.transaction();
        let uid = binder_uid(&transaction)?;
        let stage = inner
            .authority
            .app_metadata_stage(self.session_id, uid, false)
            .map_err(authority_status)?;
        let exists = {
            let _identity = BinderCallingIdentity::clear();
            inner
                .require_storage("removeAppMetadata stage listing")
                .and_then(|storage| storage.list_stage(&stage))
                .map_err(illegal_state)?
                .iter()
                .any(|name| name == APP_METADATA_FILE_NAME)
        };
        if exists {
            let _identity = BinderCallingIdentity::clear();
            inner
                .require_storage("removeAppMetadata stage mutation")
                .and_then(|storage| storage.remove_path(&stage, APP_METADATA_FILE_NAME))
                .map_err(illegal_state)?;
        }
        let update = inner
            .authority
            .set_app_metadata(self.session_id, 0, false, uid)
            .map_err(authority_status)?;
        inner.apply(update).map_err(illegal_state)
    }
}

fn binder_uid(transaction: &BinderTransactionContext) -> binder::Result<i32> {
    i32::try_from(transaction.calling_uid())
        .map_err(|_| illegal_state("Binder UID outside Android signed range"))
}

fn stage_write_status(error: StageWriteFailure) -> Status {
    match error {
        StageWriteFailure::Diagnostic(error) => illegal_state(error),
        StageWriteFailure::Original(error) => native_framework::native_binder_failure_sdk::callback_failure_with_status(
            error, Status::from(binder::StatusCode::UNKNOWN_ERROR)),
    }
}

fn authority_status(message: String) -> Status {
    if message.contains("permission")
        || message.contains("does not belong")
        || message.contains("no access")
        || message.contains("not allowed")
    {
        security(message)
    } else if message.starts_with("Invalid")
        || message.starts_with("invalid")
        || message.contains("must not")
    {
        illegal_argument(message)
    } else {
        illegal_state(message)
    }
}

fn reject_legacy_external_stage(
    session_id: i32,
    stage: Option<&StageLocation>,
    operation: &str,
) -> Result<(), String> {
    if matches!(stage, Some(StageLocation::ExternalContainer(_))) {
        return Err(format!(
            "PackageInstaller {operation} rejected session {session_id}: legacy external-container stages are not executable on API 34"
        ));
    }
    Ok(())
}

fn security(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::SECURITY, Some(message.into()))
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn checksum_start_status(error: PackageChecksumStartError) -> Status {
    match error {
        PackageChecksumStartError::FileNotFound(message) => Status::new_service_specific_error_str(
            CHECKSUM_START_ERROR_FILE_NOT_FOUND,
            Some(message),
        ),
        PackageChecksumStartError::OwnerUnavailable(message) => {
            Status::new_service_specific_error_str(
                CHECKSUM_START_ERROR_OWNER_UNAVAILABLE,
                Some(message),
            )
        }
    }
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed_completion(pending: Vec<i32>) -> InstallCompletion {
        InstallCompletion {
            sessions: vec![super::state::InstalledSession {
                session_id: 41,
                package_name: Some("com.example.update".to_owned()),
                package_uid: 10_041,
                replacing: true,
            }],
            pending_no_kill_observer_session_ids: pending,
        }
    }

    fn coordinator(
        deliveries: Arc<Mutex<Vec<Result<InstallCompletion, (i32, String)>>>>,
    ) -> Arc<NoKillInstallCompletionCoordinator> {
        Arc::new(NoKillInstallCompletionCoordinator::new(
            7,
            BTreeMap::from([(41, "com.example.update".to_owned())]),
            Box::new(move |result| {
                deliveries.lock().unwrap().push(result);
            }),
        ))
    }

    #[test]
    fn no_kill_success_waits_for_matching_take_once_acknowledgement() {
        let deliveries = Arc::new(Mutex::new(Vec::new()));
        let coordinator = coordinator(deliveries.clone());
        coordinator
            .record_result(Ok(installed_completion(vec![41])))
            .unwrap();
        assert!(deliveries.lock().unwrap().is_empty());

        let observer = NoKillInstallObserver {
            generation: 7,
            session_id: 41,
            package_name: "com.example.update".to_owned(),
            coordinator,
        };
        assert!(observer
            .on_package_replaced_received("com.example.other")
            .is_err());
        assert!(deliveries.lock().unwrap().is_empty());
        observer
            .on_package_replaced_received("com.example.update")
            .unwrap();
        observer
            .on_package_replaced_received("com.example.update")
            .unwrap();
        assert_eq!(deliveries.lock().unwrap().len(), 1);
    }

    #[test]
    fn no_kill_acknowledgement_before_install_completion_is_not_lost() {
        let deliveries = Arc::new(Mutex::new(Vec::new()));
        let coordinator = coordinator(deliveries.clone());
        coordinator.acknowledge(7, 41).unwrap();
        coordinator
            .record_result(Ok(installed_completion(vec![41])))
            .unwrap();
        assert_eq!(deliveries.lock().unwrap().len(), 1);
    }

    #[test]
    fn failure_and_non_deferred_success_release_without_acknowledgement() {
        let failed = Arc::new(Mutex::new(Vec::new()));
        coordinator(failed.clone())
            .record_result(Err((-110, "install failed".to_owned())))
            .unwrap();
        assert_eq!(failed.lock().unwrap().len(), 1);

        let completed = Arc::new(Mutex::new(Vec::new()));
        coordinator(completed.clone())
            .record_result(Ok(installed_completion(Vec::new())))
            .unwrap();
        assert_eq!(completed.lock().unwrap().len(), 1);
    }

    #[test]
    fn unissued_pending_observer_fails_closed_instead_of_leaking_session() {
        let deliveries = Arc::new(Mutex::new(Vec::new()));
        coordinator(deliveries.clone())
            .record_result(Ok(installed_completion(vec![99])))
            .unwrap();
        let deliveries = deliveries.lock().unwrap();
        assert_eq!(deliveries.len(), 1);
        assert!(matches!(
            &deliveries[0],
            Err((INSTALL_FAILED_INTERNAL_ERROR, message))
                if message.contains("unissued no-kill observer")
        ));
    }
}
