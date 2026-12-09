// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageInstaller session authority and Android 14 state transitions.

use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeChecksum::NativeChecksum;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeDataLoaderParams::NativeDataLoaderParams;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallConstraints::NativeInstallConstraints;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallConstraintsResult::NativeInstallConstraintsResult;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallResult::NativeInstallResult;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallSessionInfo::NativeInstallSessionInfo;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallSessionParams::NativeInstallSessionParams;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallationFile::NativeInstallationFile;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativePreapprovalDetails::NativePreapprovalDetails;
use super::streaming::IncrementalInstallFinalizationCapability;
use super::storage::LatePackageInstallerStorage;
use native_framework::native_intent::ComponentName;
use native_framework::native_package_parsing::{PackageLite, SigningDetails};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

pub const INVALID_SESSION_ID: i32 = -1;
pub const INVALID_UID: i32 = -1;
pub const ROOT_UID: i32 = 0;
pub const SYSTEM_UID: i32 = 1000;

pub const MODE_FULL_INSTALL: i32 = 1;
pub const MODE_INHERIT_EXISTING: i32 = 2;

pub const INSTALL_REPLACE_EXISTING: i32 = 0x0000_0002;
pub const INSTALL_ALLOW_TEST: i32 = 0x0000_0004;
pub const INSTALL_INTERNAL: i32 = 0x0000_0010;
pub const INSTALL_FROM_ADB: i32 = 0x0000_0020;
pub const INSTALL_ALL_USERS: i32 = 0x0000_0040;
pub const INSTALL_GRANT_ALL_REQUESTED_PERMISSIONS: i32 = 0x0000_0100;
pub const INSTALL_FORCE_VOLUME_UUID: i32 = 0x0000_0200;
pub const INSTALL_INSTANT_APP: i32 = 0x0000_0800;
pub const INSTALL_VIRTUAL_PRELOAD: i32 = 0x0001_0000;
pub const INSTALL_APEX: i32 = 0x0002_0000;
pub const INSTALL_DISABLE_VERIFICATION: i32 = 0x0008_0000;
pub const INSTALL_ALLOW_DOWNGRADE: i32 = 0x0010_0000;
pub const INSTALL_DISABLE_ALLOWED_APEX_UPDATE_CHECK: i32 = 0x0080_0000;
pub const INSTALL_BYPASS_LOW_TARGET_SDK_BLOCK: i32 = 0x0100_0000;
pub const INSTALL_REQUEST_UPDATE_OWNERSHIP: i32 = 1 << 25;
pub const INSTALL_FROM_MANAGED_USER_OR_PROFILE: i32 = 1 << 26;
pub const INSTALL_ENABLE_ROLLBACK: i32 = 0x0004_0000;
pub const INSTALL_REQUEST_DOWNGRADE: i32 = 0x0000_0080;
pub const INSTALL_DONT_KILL_APP: i32 = 0x0000_1000;
pub const INSTALL_FULL_APP: i32 = 0x0000_4000;
pub const INSTALL_ALLOCATE_AGGRESSIVE: i32 = 0x0000_8000;

// StorageManager.FLAG_ALLOCATE_AGGRESSIVE. PackageInstaller only translates its own install
// flag into this foreign flag domain; Storage remains the policy authority for its use.
const STORAGE_MANAGER_FLAG_ALLOCATE_AGGRESSIVE: i32 = 1;
const STORAGE_MANAGER_FLAG_ALLOCATE_NON_CACHE_ONLY: i32 = 1 << 3;
const STORAGE_MANAGER_FLAG_ALLOCATE_CACHE_ONLY: i32 = 1 << 4;
const INSTALL_LOCATION_INTERNAL_ONLY: i32 = 1;
const JAVA_INTEGER_MAX_VALUE: i64 = i32::MAX as i64;

pub const INSTALL_SUCCEEDED: i32 = 1;
pub const INSTALL_FAILED_ABORTED: i32 = -115;
pub const INSTALL_FAILED_PACKAGE_CHANGED: i32 = -23;
pub const INSTALL_FAILED_MEDIA_UNAVAILABLE: i32 = -20;
pub const INSTALL_FAILED_INTERNAL_ERROR: i32 = -110;
pub const INSTALL_ACTIVATION_FAILED: i32 = -128;
pub const INSTALL_UNKNOWN: i32 = 0;

pub const STATUS_SUCCESS: i32 = 0;
pub const STATUS_FAILURE: i32 = 1;
pub const STATUS_FAILURE_BLOCKED: i32 = 2;
pub const STATUS_FAILURE_ABORTED: i32 = 3;
pub const STATUS_FAILURE_INVALID: i32 = 4;
pub const STATUS_FAILURE_CONFLICT: i32 = 5;
pub const STATUS_FAILURE_STORAGE: i32 = 6;
pub const STATUS_FAILURE_INCOMPATIBLE: i32 = 7;

const MAX_ACTIVE_WITH_PERMISSION: usize = 1024;
const MAX_ACTIVE_WITHOUT_PERMISSION: usize = 50;
const MAX_HISTORICAL_PER_UID: u32 = 1_048_576;
const MAX_PACKAGE_NAME_LENGTH: usize = 255;
const MAX_SAFE_LABEL_LENGTH: usize = 1000;
pub const MAX_APP_METADATA_BYTES: i64 = 32_000;
const MAX_CONSTRAINT_TIMEOUT_MILLIS: i64 = 7 * 24 * 60 * 60 * 1000;
const MAX_SESSION_AGE_MILLIS: i64 = 3 * 24 * 60 * 60 * 1000;
const MAX_STAGED_TERMINAL_AGE_MILLIS: i64 = 21 * 24 * 60 * 60 * 1000;
const DATA_LOADER_STREAMING: i32 = 1;
const DATA_LOADER_INCREMENTAL: i32 = 2;
const INSTALLATION_LOCATION_DATA_APP: i32 = 0;
const INSTALLATION_LOCATION_MEDIA_OBB: i32 = 1;
const INSTALLATION_LOCATION_MEDIA_DATA: i32 = 2;

pub const PERMISSION_INSTALL_PACKAGES: &str = "android.permission.INSTALL_PACKAGES";
pub const PERMISSION_INSTALL_EXISTING_PACKAGES: &str =
    "android.permission.INSTALL_EXISTING_PACKAGES";
pub const PERMISSION_INSTALL_PACKAGE_UPDATES: &str = "android.permission.INSTALL_PACKAGE_UPDATES";
pub const PERMISSION_INSTALL_TEST_ONLY: &str = "android.permission.INSTALL_TEST_ONLY_PACKAGE";
pub const PERMISSION_INSTALL_GRANT_RUNTIME: &str =
    "android.permission.INSTALL_GRANT_RUNTIME_PERMISSIONS";
pub const PERMISSION_USE_INSTALLER_V2: &str = "com.android.permission.USE_INSTALLER_V2";
pub const PERMISSION_USE_SYSTEM_DATA_LOADERS: &str =
    "com.android.permission.USE_SYSTEM_DATA_LOADERS";
pub const PERMISSION_MANAGE_ROLLBACKS: &str = "android.permission.MANAGE_ROLLBACKS";
pub const PERMISSION_TEST_MANAGE_ROLLBACKS: &str = "android.permission.TEST_MANAGE_ROLLBACKS";
pub const PERMISSION_ENFORCE_UPDATE_OWNERSHIP: &str = "android.permission.ENFORCE_UPDATE_OWNERSHIP";
pub const PERMISSION_PACKAGE_VERIFICATION_AGENT: &str =
    "android.permission.PACKAGE_VERIFICATION_AGENT";
pub const PERMISSION_DELETE_PACKAGES: &str = "android.permission.DELETE_PACKAGES";
pub const PERMISSION_REQUEST_DELETE_PACKAGES: &str = "android.permission.REQUEST_DELETE_PACKAGES";
pub const PERMISSION_READ_INSTALLED_SESSION_PATHS: &str =
    "android.permission.READ_INSTALLED_SESSION_PATHS";

/// API-34 `MAX_SESSION_AGE_ON_LOW_STORAGE_MILLIS` (eight hours).
const MAX_SESSION_AGE_ON_LOW_STORAGE_MILLIS: i64 = 8 * 60 * 60 * 1_000;

/// The storage owner decides the backing location. PackageInstaller keeps the AOSP persistence
/// distinction between executable directory-backed sessions and legacy external-container
/// records without manufacturing a path from an install flag or CID.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StageLocation {
    Directory(String),
    /// Read-only compatibility shape for an API-34 `stageCid` recovered from XML.
    ///
    /// Android 14 no longer has a per-CID ASEC mount authority. This variant may be parsed so a
    /// legacy record can be diagnosed and retired, but it is never a usable session stage.
    ExternalContainer(String),
}

impl StageLocation {
    pub fn is_directory(&self) -> bool {
        matches!(self, Self::Directory(_))
    }
}

/// Immutable PackageInstaller identity presented to Storage when a directory stage is created or
/// recovered. Storage must echo every field in its filesystem receipt; a path alone is never a
/// capability and must not be cached by another owner.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StageLeaseRequest {
    pub session_id: i32,
    pub user_id: i32,
    pub installer_uid: i32,
    pub session_generation: u64,
    pub volume_uuid: Option<String>,
    pub stage: StageLocation,
}

/// Storage's verified identity for the exact directory opened without following symlinks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StageDirectoryIdentity {
    pub canonical_path: String,
    pub device: u64,
    pub inode: u64,
}

/// Mandatory result of Storage create/recovery. PackageInstaller validates the echoed request
/// before minting a lease; Storage generations and filesystem identities must be non-zero.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StageLeaseReceipt {
    pub request: StageLeaseRequest,
    pub storage_generation: u64,
    pub directory_identity: StageDirectoryIdentity,
    /// True only when this operation created the directory and therefore owns rollback deletion
    /// if PackageInstaller rejects the receipt before publishing a lease.
    pub created: bool,
}

/// Capability passed to every later Storage operation. It is runtime-only and is never serialized
/// into install_sessions.xml. `lease_generation` changes whenever Storage re-registers a stage,
/// preventing a late close/effect from acting on a replacement directory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StageLease {
    pub request: StageLeaseRequest,
    pub lease_generation: u64,
    pub storage_generation: u64,
    pub directory_identity: StageDirectoryIdentity,
}

/// One PackageInstaller-authorized write against an exact Storage lease.
///
/// This is intentionally crate-private: only Binder transport may combine the lock-snapshotted
/// Storage allocation flags with its transaction-entry caller identity into a
/// `StageWriteRequest`.  Storage receives that final immutable request, never a live session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct StageWritePermit {
    pub(crate) lease: StageLease,
    pub(crate) storage_allocate_flags: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StageLeaseAcquire {
    Existing(StageLease),
    Request(StageLeaseRequest),
}

/// Opaque receipt for one Package-owned immutable snapshot generation.
/// PackageInstaller retains neither registry state nor a second generation counter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageInstallerPackageSnapshotReceipt {
    generation: u64,
}

impl PackageInstallerPackageSnapshotReceipt {
    pub fn new(generation: u64) -> Result<Self, String> {
        if generation == 0 {
            return Err("Package snapshot generation must be nonzero".to_owned());
        }
        Ok(Self { generation })
    }

    pub fn generation(self) -> u64 {
        self.generation
    }
}

/// One immutable API-34 `Computer`-equivalent view acquired for a complete PI operation.
/// Implementations retain the Package owner's snapshot guard, not a copied registry.
pub trait PackageInstallerPackageSnapshot: Send + Sync {
    fn receipt(&self) -> PackageInstallerPackageSnapshotReceipt;
    fn is_caller_verifier(&self, uid: i32) -> Result<bool, String>;
    fn is_system_app_uid(&self, uid: i32) -> Result<bool, String>;
    fn packages_for_uid(&self, uid: i32) -> Result<Vec<String>, String>;
    fn package_uid(&self, package_name: &str, user_id: i32) -> Result<i32, String>;
    fn package_name_for_uid(&self, uid: i32) -> Result<Option<String>, String>;
    fn can_query_package(&self, uid: i32, package_name: &str) -> Result<bool, String>;
    fn package_target_sdk(&self, package_name: &str, user_id: i32) -> Result<i32, String>;
    fn is_valid_constraint_package(
        &self,
        installer_package: &str,
        package_name: &str,
    ) -> Result<bool, String>;

    /// Package's exact current placement facts for `InstallLocationUtils.resolveInstallVolume`.
    ///
    /// `None` means the package is absent. Implementations must bind the result to
    /// [`Self::receipt`] and distinguish an internal-volume `None` UUID from package absence.
    /// The fail-closed body is a migration point for existing Package adapters; it is not a fact
    /// default and must be replaced by the Package owner before volume selection can succeed.
    fn installed_package_placement(
        &self,
        _package_name: &str,
    ) -> Result<Option<PackageInstallerInstalledPackagePlacement>, String> {
        Err("Package does not expose installed-package placement facts".to_owned())
    }

    /// Package's exact installed package facts needed by API-34 inherit validation.
    ///
    /// `None` means the requested package is absent for `user_id`. The returned facts must be
    /// derived from this exact snapshot and carry the same [`Self::receipt`]. This fail-closed
    /// default is only a migration point for Package's production adapter.
    fn installed_package_validation(
        &self,
        _package_name: &str,
        _user_id: i32,
    ) -> Result<Option<PackageInstallerInstalledValidationFacts>, String> {
        Err("Package does not expose installed-package validation facts".to_owned())
    }
}

/// Original callback-only Computer view. Unlike mutation receipts, it remains an immutable
/// read across the whole RCL batch even when a listener reenters PMS and publishes new state.
pub trait PackageInstallerCallbackComputer: Send + Sync {
    fn can_query_package(&self, uid: i32, package: Option<&str>)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure>;
}

/// Generation-bound Package facts consumed only by PI's install-volume policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallerInstalledPackagePlacement {
    pub system_app: bool,
    /// `None` is StorageManager's private internal volume UUID.
    pub volume_uuid: Option<String>,
}

/// Generation-bound Package facts used only by API-34 `MODE_INHERIT_EXISTING` validation.
///
/// `PackageLite` is the shared framework parser representation: it carries the exact package and
/// version, canonical base/split source names, split names/types/required types/revisions,
/// target SDK, and PackageLite flags. `SigningDetails` carries the exact current signer set,
/// signature scheme, certificate chains, public keys, and proof-of-rotation lineage. PI retains
/// no Package registry state and D05 remains responsible for opening every supplied source path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallerInstalledValidationFacts {
    snapshot: PackageInstallerPackageSnapshotReceipt,
    package_lite: PackageLite,
    signing_details: SigningDetails,
}

impl PackageInstallerInstalledValidationFacts {
    /// Constructs facts from one Package snapshot without touching any installed path.
    pub fn new(
        snapshot: PackageInstallerPackageSnapshotReceipt,
        package_lite: PackageLite,
        signing_details: SigningDetails,
    ) -> Result<Self, String> {
        if package_lite.package_name.is_empty() {
            return Err("installed validation package name is empty".to_owned());
        }
        if package_lite.target_sdk_version < 0 {
            return Err("installed validation target SDK is negative".to_owned());
        }
        validate_installed_source_path(&package_lite.base_source_name, "base APK")?;
        let mut source_paths = BTreeSet::new();
        if !source_paths.insert(package_lite.base_source_name.as_str()) {
            return Err("installed validation base APK path is duplicated".to_owned());
        }
        let mut split_names = BTreeSet::new();
        for split in &package_lite.splits {
            if split.split_name.is_empty() || !split_names.insert(split.split_name.as_str()) {
                return Err("installed validation split name is empty or duplicated".to_owned());
            }
            validate_installed_source_path(&split.source_name, "split APK")?;
            if !source_paths.insert(split.source_name.as_str()) {
                return Err("installed validation APK source path is duplicated".to_owned());
            }
        }
        if signing_details.current_signers.is_empty()
            || signing_details.current_signers.iter().any(|signer| {
                signer.certificate_chain_der.is_empty()
                    || signer
                        .certificate_chain_der
                        .iter()
                        .any(|certificate| certificate.is_empty())
                    || signer.public_key_der.is_empty()
            })
            || signing_details
                .past_signing_certificates
                .iter()
                .any(|certificate| certificate.certificate_der.is_empty())
        {
            return Err("installed validation signing details are incomplete".to_owned());
        }
        Ok(Self {
            snapshot,
            package_lite,
            signing_details,
        })
    }

    pub fn snapshot(&self) -> PackageInstallerPackageSnapshotReceipt {
        self.snapshot
    }

    /// Shared parser shape consumed by PI's staged/inherited APK validation.
    pub fn package_lite(&self) -> &PackageLite {
        &self.package_lite
    }

    pub fn signing_details(&self) -> &SigningDetails {
        &self.signing_details
    }
}

fn validate_installed_source_path(path: &str, kind: &str) -> Result<(), String> {
    if !path.starts_with('/')
        || path == "/"
        || path.ends_with('/')
        || path.contains("//")
        || path.as_bytes().contains(&0)
        || path
            .split('/')
            .skip(1)
            .any(|component| component.is_empty() || component == "." || component == "..")
    {
        return Err(format!(
            "installed validation {kind} source path is not canonical"
        ));
    }
    Ok(())
}

/// One live mounted-writable private-volume candidate in StorageManager order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallerPrivateVolume {
    pub internal: bool,
    /// `None` is valid only for the internal private volume.
    pub volume_uuid: Option<String>,
    pub canonical_path: String,
}

/// Immutable caller facts captured at the inbound `createSession` Binder boundary.
///
/// This value exists only for the synchronous create-session operation.  Its constructor is
/// crate-private so a Storage consumer cannot manufacture, alter, retain, or substitute a
/// caller.  `calling_package_name` is the exact Binder argument; PackageInstaller's existing
/// caller/package authorization path remains before any install-volume capacity query.
pub struct PackageInstallerInstallVolumeCallerContext {
    calling_uid: i32,
    calling_pid: i32,
    calling_package_name: String,
}

impl PackageInstallerInstallVolumeCallerContext {
    /// Captures the already-range-checked Binder UID/PID and unmodified request package.
    ///
    /// Only PackageInstaller's Binder transport may create this stack-scoped value.
    pub(crate) fn from_binder_call(
        calling_uid: i32,
        calling_pid: i32,
        calling_package_name: &str,
    ) -> Self {
        Self {
            calling_uid,
            calling_pid,
            calling_package_name: calling_package_name.to_owned(),
        }
    }

    /// UID captured before PackageInstaller clears the ambient Binder identity.
    pub fn calling_uid(&self) -> i32 {
        self.calling_uid
    }

    /// PID captured before PackageInstaller clears the ambient Binder identity.
    pub fn calling_pid(&self) -> i32 {
        self.calling_pid
    }

    /// Exact `createSession` installer package supplied with the captured Binder call.
    pub fn calling_package_name(&self) -> &str {
        &self.calling_package_name
    }
}

pub trait PackageInstallerEnvironment: Send + Sync {
    /// Mandatory recovery barrier for the real Package, User, Permission, AppOps, and platform
    /// authorities used while restoring PackageInstaller's session graph. Later-started DPM/FRP
    /// and Settings/DeviceConfig endpoints fail closed at their individual operation boundaries;
    /// an empty/default fact set is never readiness.
    fn ensure_ready(&self) -> Result<(), String>;
    fn now_millis(&self) -> i64;
    fn random_session_id(&self) -> Result<i32, String>;
    fn enforce_cross_user(
        &self,
        calling_uid: i32,
        calling_pid: i32,
        user_id: i32,
        require_full: bool,
        check_shell: bool,
        operation: &str,
    ) -> Result<(), String>;
    fn is_install_restricted(&self, user_id: i32) -> Result<bool, String>;
    fn has_permission(&self, uid: i32, pid: i32, permission: &str) -> Result<bool, String>;
    fn has_uid_permission(&self, uid: i32, permission: &str) -> Result<bool, String>;
    fn check_package(&self, uid: i32, package_name: &str) -> Result<(), String>;
    fn is_root_or_shell(&self, uid: i32) -> bool;
    fn is_system_or_root(&self, uid: i32) -> bool;
    fn is_system_root_or_shell(&self, uid: i32) -> bool;
    fn is_debuggable(&self) -> Result<bool, String>;
    fn is_adopted_shell(&self, uid: i32) -> Result<bool, String>;
    fn fresh_package_snapshot(
        &self,
        calling_uid: i32,
    ) -> Result<Arc<dyn PackageInstallerPackageSnapshot>, String>;
    fn callback_computer(&self) -> Result<Arc<dyn PackageInstallerCallbackComputer>,
        native_framework::native_handler_runtime::CallbackFailure> {
        Err(native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, "PackageInstaller callback Computer is not paired")))
    }
    fn ensure_package_snapshot_current(
        &self,
        receipt: PackageInstallerPackageSnapshotReceipt,
    ) -> Result<(), String>;
    fn is_staged_installer_allowed(&self, package_name: &str) -> Result<bool, String>;
    fn apex_supported(&self) -> Result<bool, String>;
    fn is_user_organization_managed(&self, user_id: i32) -> Result<bool, String>;
    fn can_silently_install(&self, package_name: &str, uid: i32) -> Result<bool, String>;
    fn secure_frp_enabled(&self) -> Result<bool, String>;
    fn secure_frp_install_allowed(&self, calling_uid: i32) -> Result<bool, String>;
    fn preapproval_available(&self) -> Result<bool, String>;

    /// Fail-closed migration points for the four live inputs to PI's API-34 install-volume
    /// decision. Production overrides every method; no absent source is interpreted as a value.
    fn ensure_install_volume_storage_ready(&self) -> Result<(), String> {
        Err("PackageInstaller install-volume Storage source is not attached".to_owned())
    }
    fn mounted_writable_private_volumes(
        &self,
    ) -> Result<Vec<PackageInstallerPrivateVolume>, String> {
        Err("PackageInstaller install-volume Storage source is not attached".to_owned())
    }
    fn install_volume_uuid_for_path(
        &self,
        _canonical_path: &str,
    ) -> Result<Option<String>, String> {
        Err("PackageInstaller install-volume Storage source is not attached".to_owned())
    }
    fn install_volume_allocatable_bytes(
        &self,
        _caller: &PackageInstallerInstallVolumeCallerContext,
        _volume_uuid: Option<&str>,
        _flags: i32,
    ) -> Result<i64, String> {
        Err("PackageInstaller install-volume Storage source is not attached".to_owned())
    }
    fn force_allow_on_external(&self) -> Result<bool, String> {
        Err("PackageInstaller install-volume Settings source is not attached".to_owned())
    }
    fn allow_3rd_party_on_internal(&self) -> Result<bool, String> {
        Err("PackageInstaller install-volume Resources source is not attached".to_owned())
    }
    fn install_skip_size_check_for_max_int(&self) -> Result<bool, String> {
        Err("PackageInstaller install-volume SystemProperties source is not attached".to_owned())
    }
}

#[derive(Clone, Debug)]
pub struct ValidatedSession {
    pub session_id: i32,
    /// Absent for the synthetic root of a multi-package atomic session.
    pub package_name: Option<String>,
    pub version_code: i64,
    pub requires_user_action: bool,
    pub pending_user_action_reason: i32,
}

/// The validation owner returns one result per root/child session.  PackageInstaller verifies
/// that this is exactly the submitted atomic set before it changes any committed state.
#[derive(Clone, Debug)]
pub struct CommitValidation {
    pub sessions: Vec<ValidatedSession>,
}

/// Package owner completion for every member of an installed atomic set.  Each leaf's resolved
/// app UID is required for the D02 -> D03 payload and must come from Package; a synthetic
/// multi-package root uses no package and `INVALID_UID`.
#[derive(Clone, Debug)]
pub struct InstalledSession {
    pub session_id: i32,
    /// Absent for the synthetic root of a multi-package atomic session.
    pub package_name: Option<String>,
    pub package_uid: i32,
    pub replacing: bool,
}

#[derive(Clone, Debug)]
pub struct InstallCompletion {
    pub sessions: Vec<InstalledSession>,
    /// Leaf sessions whose API-34 Package install request registered the supplied no-kill
    /// observer before replacement dispatch. PackageInstaller does not complete the atomic set
    /// until every listed observer is acknowledged by Package's one-shot endpoint.
    pub pending_no_kill_observer_session_ids: Vec<i32>,
}

/// Immutable PackageInstaller-owned input handed to the Package, verifier, installer, and
/// StagingManager owners.  It is a snapshot, not a live session handle: external owners must
/// report through their completion effect and may not mutate session authority directly.
#[derive(Clone, Debug)]
pub struct SessionInstallWork {
    pub session_id: i32,
    pub session_generation: u64,
    pub user_id: i32,
    pub original_installer_uid: i32,
    pub original_installer_package: String,
    pub installer_uid: i32,
    pub installer_package: Option<String>,
    pub installer_package_uid: i32,
    pub installer_attribution_tag: Option<String>,
    pub initiating_package: Option<String>,
    pub originating_package: Option<String>,
    pub update_owner_package: Option<String>,
    pub params: NativeInstallSessionParams,
    pub stage: Option<StageLocation>,
    /// Sealed Storage capability for leaf work. Multi-package parents have no stage and no lease.
    pub stage_lease: Option<StageLease>,
    pub parent_session_id: i32,
    pub child_session_ids: Vec<i32>,
    pub created_millis: i64,
    pub committed_millis: i64,
    pub committed: bool,
    pub sealed: bool,
    pub session_ready: bool,
    pub session_applied: bool,
    pub session_failed: bool,
    pub session_error_code: i32,
    pub session_error_message: String,
    pub permissions_accepted: bool,
    /// Whether this exact session displayed install confirmation before verification. The
    /// synthetic multi-package root owns the aggregate value; its verifying children remain
    /// false, matching their untouched `PackageInstallerSession.mUserActionRequired` fields.
    pub user_action_required: bool,
    pub package_name: Option<String>,
    pub version_code: i64,
    pub files: Vec<NativeInstallationFile>,
    pub checksums: BTreeMap<String, FileChecksums>,
    pub has_app_metadata: bool,
    /// Runtime-only API-34 stream preparation state. It is deliberately never persisted.
    pub data_loader_finished: bool,
    /// Runtime-only generation accepted by DataLoader/IncrementalService.
    pub data_loader_generation: u64,
    /// Retained capability for the exact Incremental session generation. It is attached only
    /// after IMAGE_READY and is always `None` for regular DataLoader and non-streaming sessions.
    pub incremental_finalization: Option<IncrementalInstallFinalizationCapability>,
}

/// Root plus its children, in PackageInstaller's deterministic child-ID order.  Atomic install,
/// verification, and install owners consume the set as one operation rather than issuing
/// per-method callbacks into PackageInstaller.
#[derive(Clone, Debug)]
pub struct SessionSetWork {
    pub root_session_id: i32,
    pub sessions: Vec<SessionInstallWork>,
}

/// PackageInstaller-owned projection used by PackageManagerNative/StagingManager for its apexd
/// query. Consumers must query this live snapshot instead of parsing `install_sessions.xml` or
/// retaining a replaceable copy of the session graph.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyStagedApexSession {
    pub session_id: i32,
    /// Immediate APEX children of a multi-package root, in PackageInstaller's stable ID order.
    pub child_session_ids: Vec<i32>,
}

/// One explicitly selected recipient kind for a committed-session broadcast.
///
/// The two variants intentionally remain distinct even when their package names happen to be
/// equal: API 34 calls `BroadcastHelper.sendSessionCommitBroadcast()` twice and does not
/// deduplicate the launcher and app-prediction sends.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageSessionCommitBroadcastTargetKind {
    /// The Role HOME holder's exact Package-resolved home activity package.
    DefaultHome,
    /// The RRO-configured, factory-system app-prediction service package.
    AppPredictionService,
}

/// One immutable explicit recipient selected by D02 before D03 owns delivery.
#[derive(Clone, Debug)]
pub struct PackageSessionCommitBroadcastTarget {
    kind: PackageSessionCommitBroadcastTargetKind,
    package_name: String,
    delivery_user_id: i32,
    /// Present only for the Role HOME recipient.  D03 sends to `package_name`, exactly as
    /// `BroadcastHelper` does, but retaining the selected component prevents a later consumer
    /// from resolving or substituting a launcher from mutable topology.
    default_home_component: Option<ComponentName>,
}

impl PackageSessionCommitBroadcastTarget {
    fn default_home(component: ComponentName, delivery_user_id: i32) -> Result<Self, String> {
        let package_name = component.package_name().to_owned();
        if delivery_user_id < 0 || package_name.is_empty() || component.class_name().is_empty() {
            return Err("PackageInstaller default-HOME broadcast target is invalid".to_owned());
        }
        Ok(Self {
            kind: PackageSessionCommitBroadcastTargetKind::DefaultHome,
            package_name,
            delivery_user_id,
            default_home_component: Some(component),
        })
    }

    fn app_prediction(package_name: String, delivery_user_id: i32) -> Result<Self, String> {
        if delivery_user_id < 0 || package_name.is_empty() {
            return Err("PackageInstaller app-prediction broadcast target is invalid".to_owned());
        }
        Ok(Self {
            kind: PackageSessionCommitBroadcastTargetKind::AppPredictionService,
            package_name,
            delivery_user_id,
            default_home_component: None,
        })
    }

    /// The API-34 send site represented by this target.
    pub fn kind(&self) -> PackageSessionCommitBroadcastTargetKind {
        self.kind
    }

    /// Exact package passed to `Intent.setPackage` by `BroadcastHelper`.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Exact user passed to `Context.sendBroadcastAsUser`.
    pub fn delivery_user_id(&self) -> i32 {
        self.delivery_user_id
    }

    /// Exact Package snapshot component selected for the HOME target, if this is that target.
    pub fn default_home_component(&self) -> Option<&ComponentName> {
        self.default_home_component.as_ref()
    }
}

/// D02's complete immutable `ACTION_SESSION_COMMITTED` projection for D03.
///
/// D03 receives only this frozen payload and its zero-to-two explicit targets.  It must not
/// recreate User profile topology, query Role, resolve HOME, reload Resources, or derive an
/// implicit/legacy recipient while dispatching the broadcasts.
#[derive(Clone, Debug)]
pub struct PackageSessionCommitBroadcastProjection {
    session_info: NativeInstallSessionInfo,
    original_session_user_id: i32,
    delivery_user_id: i32,
    targets: Vec<PackageSessionCommitBroadcastTarget>,
}

impl PackageSessionCommitBroadcastProjection {
    /// Builds the only D02 payload shape accepted by the later D03 delivery owner.
    ///
    /// `session_info` must be PI's real `generateInfoScrubbed(true)` equivalent.  A missing
    /// HOME component or app-prediction package remains a valid zero/one-target projection;
    /// neither is replaced with a resolver, Role, or package-name fallback here.
    fn new(
        session_info: NativeInstallSessionInfo,
        original_session_user_id: i32,
        delivery_user_id: i32,
        default_home_component: Option<ComponentName>,
        app_prediction_service_package: Option<String>,
    ) -> Result<Self, String> {
        validate_scrubbed_session_commit_info(&session_info, original_session_user_id)?;
        if session_info.staged {
            return Err(
                "staged PackageInstaller sessions have no committed-session broadcast".to_owned(),
            );
        }
        if delivery_user_id < 0 {
            return Err("PackageInstaller committed-session delivery user is invalid".to_owned());
        }

        let mut targets = Vec::with_capacity(2);
        if let Some(component) = default_home_component {
            targets.push(PackageSessionCommitBroadcastTarget::default_home(
                component,
                delivery_user_id,
            )?);
        }
        if let Some(package_name) = app_prediction_service_package {
            targets.push(PackageSessionCommitBroadcastTarget::app_prediction(
                package_name,
                delivery_user_id,
            )?);
        }
        debug_assert!(targets.len() <= 2);

        Ok(Self {
            session_info,
            original_session_user_id,
            delivery_user_id,
            targets,
        })
    }

    /// PI's real scrubbed `SessionInfo`, including its icon when the owner had one.
    pub fn session_info(&self) -> &NativeInstallSessionInfo {
        &self.session_info
    }

    /// Original concrete session user stored in `Intent.EXTRA_USER`.
    pub fn original_session_user_id(&self) -> i32 {
        self.original_session_user_id
    }

    /// User selected by `UserManagerService.getProfileParent`, or the original user on `null`.
    pub fn delivery_user_id(&self) -> i32 {
        self.delivery_user_id
    }

    /// Ordered explicit recipients. The list is always length zero, one, or two.
    pub fn targets(&self) -> &[PackageSessionCommitBroadcastTarget] {
        &self.targets
    }
}

/// PI's private success event that must be projected by Package before D03 sees it.
///
/// It is intentionally narrower than the old synthetic field bag: the payload is the actual
/// scrubbed owner `SessionInfo`, while Package obtains the delivery user and recipient topology
/// from the live User/Role/Package owners at the API-34 handoff point.
#[derive(Clone, Debug)]
pub struct PackageSessionCommitEvent {
    session_info: Box<NativeInstallSessionInfo>,
    success: bool,
    staged: bool,
    replacing: bool,
}

impl PackageSessionCommitEvent {
    /// Creates the event only from PackageInstaller's successful terminal transition.
    pub(crate) fn successful(
        session_info: NativeInstallSessionInfo,
        replacing: bool,
    ) -> Result<Self, String> {
        validate_scrubbed_session_commit_info(&session_info, session_info.userId)?;
        Ok(Self {
            staged: session_info.staged,
            session_info: Box::new(session_info),
            success: true,
            replacing,
        })
    }

    /// PI's exact success/new-install/staged predicate, excluding the live broadcast-ready bit.
    pub fn is_successful_new_install(&self) -> bool {
        self.success
            && !self.staged
            && !self.replacing
            && self.session_info.sessionApplied
            && !self.session_info.sessionFailed
    }

    /// Original concrete session user, before the User-owned profile-parent lookup.
    pub fn original_session_user_id(&self) -> i32 {
        self.session_info.userId
    }

    /// Consumes PI's unforgeable successful event into D03's immutable payload.
    ///
    /// Package supplies only the live recipient facts selected after PI cleared identity. The
    /// scrubbed `SessionInfo` itself remains PI-owned and cannot be reconstructed by Package or
    /// D03 from a simplified field bag.
    pub fn into_broadcast_projection(
        self,
        delivery_user_id: i32,
        default_home_component: Option<ComponentName>,
        app_prediction_service_package: Option<String>,
    ) -> Result<PackageSessionCommitBroadcastProjection, String> {
        if !self.is_successful_new_install() {
            return Err(
                "PackageInstaller committed-session event is not broadcast-eligible".to_owned(),
            );
        }
        let original_session_user_id = self.original_session_user_id();
        PackageSessionCommitBroadcastProjection::new(
            *self.session_info,
            original_session_user_id,
            delivery_user_id,
            default_home_component,
            app_prediction_service_package,
        )
    }
}

fn validate_scrubbed_session_commit_info(
    session_info: &NativeInstallSessionInfo,
    original_session_user_id: i32,
) -> Result<(), String> {
    if session_info.sessionId <= 0
        || original_session_user_id < 0
        || session_info.userId != original_session_user_id
    {
        return Err("PackageInstaller committed-session payload has invalid identity".to_owned());
    }
    if !session_info.sessionApplied || session_info.sessionFailed {
        return Err(
            "PackageInstaller committed-session payload is not a successful terminal session"
                .to_owned(),
        );
    }
    if session_info.originatingUri.is_some() || session_info.referrerUri.is_some() {
        return Err("PackageInstaller committed-session SessionInfo was not scrubbed".to_owned());
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub enum InstallerWork {
    /// Runs the canonical DataLoader/Incremental preparation protocol before APK/APEX validation.
    PrepareDataLoader {
        session_id: i32,
        generation: u64,
        continuation: DataLoaderContinuation,
    },
    Validate {
        session_id: i32,
    },
    Verify {
        session_id: i32,
    },
    Install {
        session_id: i32,
    },
    RestoreStaged {
        session_id: i32,
    },
    Preapprove {
        session_id: i32,
        details: NativePreapprovalDetails,
    },
    Uninstall {
        package_name: String,
        version_code: i64,
        caller_package: String,
        flags: i32,
        user_id: i32,
        calling_uid: i32,
        silent: bool,
        existing_only: bool,
    },
    InstallExisting {
        package_name: String,
        install_flags: i32,
        install_reason: i32,
        user_id: i32,
        calling_uid: i32,
        install_restricted: bool,
        allowlisted_permissions: Vec<String>,
    },
    CheckConstraints {
        request_id: u64,
        package_names: Vec<String>,
        constraints: NativeInstallConstraints,
        timeout_millis: i64,
    },
    RemoveStage {
        session_id: i32,
        lease: Option<StageLease>,
    },
    /// Retires a capability while preserving the directory, used when transfer changes installer
    /// identity and the destination must obtain a fresh Storage receipt before any stage access.
    ReleaseStageLease {
        lease: StageLease,
    },
    /// Releases a regular DataLoader or IncrementalFileStorages generation exactly once.
    ReleaseDataLoader {
        session: SessionInstallWork,
        reason: DataLoaderReleaseReason,
    },
    /// StagingManager must durably abort a committed staged session before its stage is removed.
    AbortStaged {
        session_id: i32,
        leases: Vec<StageLease>,
    },
    PackageSessionCommitted {
        event: PackageSessionCommitEvent,
    },
    /// Removes a terminal active-session record only after the already-posted result and
    /// `onSessionFinished` callbacks have run on PackageInstaller's owner queue.  Stage cleanup
    /// is a separate Storage-owned work item and must not be repeated here.
    RetireSessionSet {
        root_session_id: i32,
    },
}

#[derive(Clone, Debug)]
pub enum InstallerWorkResult {
    DataLoader(DataLoaderPreparationResult),
    Validation(Result<CommitValidation, (i32, String)>),
    Verification(Result<(), (i32, String)>),
    Installation(Result<InstallCompletion, (i32, String)>),
    RestoredStaged(Result<InstallCompletion, (i32, String)>),
    Preapproval { requires_user_action: bool },
}

#[derive(Clone, Debug)]
pub enum DataLoaderPreparationResult {
    Ready,
    /// Retryable transport/service loss. The session stays sealed but uncommitted.
    Unavailable(String),
    /// Terminal image, health, or Incremental storage failure.
    Failed(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataLoaderContinuation {
    Validate,
    RestoreStaged,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataLoaderReleaseReason {
    Complete,
    Cancel,
}

#[derive(Clone, Debug)]
pub enum SessionEventKind {
    Created,
    BadgingChanged,
    ActiveChanged(bool),
    ProgressChanged(f32),
    Finished(bool),
    UserActionRequired { action: String, reason: i32 },
    PendingStreaming(String),
    Result(NativeInstallResult),
}

#[derive(Clone, Debug)]
pub struct SessionEvent {
    pub session_id: i32,
    pub user_id: i32,
    pub kind: SessionEventKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PersistMode {
    None,
    Scheduled,
    Blocking,
}

#[derive(Clone, Debug)]
pub struct AuthorityUpdate {
    pub persist: PersistMode,
    pub events: Vec<SessionEvent>,
    pub work: Vec<InstallerWork>,
    /// The authoritative ready staged-APEX set changed. This is deliberately a payload-free
    /// transition marker: PackageManagerNative queries PackageInstaller's live Weak-backed source
    /// only after the owner publishes this update.
    pub staged_apex_transition: bool,
    /// Session incarnations whose client write handles must be revoked before terminal effects.
    pub revoke_session_generations: Vec<(i32, u64)>,
}

impl AuthorityUpdate {
    fn none() -> Self {
        Self {
            persist: PersistMode::None,
            events: Vec::new(),
            work: Vec::new(),
            staged_apex_transition: false,
            revoke_session_generations: Vec::new(),
        }
    }

    fn scheduled() -> Self {
        Self {
            persist: PersistMode::Scheduled,
            events: Vec::new(),
            work: Vec::new(),
            staged_apex_transition: false,
            revoke_session_generations: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FileChecksums {
    pub checksums: Vec<NativeChecksum>,
    pub signature: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SessionRecord {
    pub session_id: i32,
    /// Non-zero runtime incarnation. It is assigned on create/restore and never persisted.
    pub session_generation: u64,
    pub user_id: i32,
    pub original_installer_uid: i32,
    pub original_installer_package: String,
    pub installer_uid: i32,
    pub installer_package: Option<String>,
    /// InstallSource's installer-package UID, distinct from the session owner UID.
    pub installer_package_uid: i32,
    pub installer_attribution_tag: Option<String>,
    pub initiating_package: Option<String>,
    pub originating_package: Option<String>,
    pub update_owner_package: Option<String>,
    pub params: NativeInstallSessionParams,
    pub created_millis: i64,
    pub updated_millis: i64,
    pub committed_millis: i64,
    pub stage: Option<StageLocation>,
    /// Runtime-only Storage receipt for the current directory incarnation.
    pub stage_lease: Option<StageLease>,
    pub prepared: bool,
    pub sealed: bool,
    pub committed: bool,
    pub destroyed: bool,
    pub active_count: u32,
    pub client_progress: f32,
    pub internal_progress: f32,
    pub progress: f32,
    pub reported_progress: f32,
    pub open_writers: u32,
    /// Runtime-only barrier protecting Storage-owned stage contents while validation,
    /// verification, installation, or staged restoration is outstanding.
    pub work_in_flight: bool,
    pub pending_abandon: bool,
    pub child_session_ids: Vec<i32>,
    pub parent_session_id: i32,
    pub session_ready: bool,
    pub session_applied: bool,
    pub session_failed: bool,
    pub session_error_code: i32,
    pub session_error_message: String,
    pub permissions_accepted: bool,
    /// Runtime-only `PackageInstallerSession.mUserActionRequired` after commit validation.
    pub user_action_required: bool,
    pub preapproval_requested: bool,
    pub preapproval_details: Option<NativePreapprovalDetails>,
    pub package_name: Option<String>,
    pub version_code: i64,
    pub pending_user_action_reason: i32,
    pub files: Vec<NativeInstallationFile>,
    pub checksums: BTreeMap<String, FileChecksums>,
    pub has_app_metadata: bool,
    pub data_loader_finished: bool,
    pub data_loader_in_flight: bool,
    pub data_loader_generation: u64,
    pub data_loader_cleanup_requested: bool,
    pub final_status: i32,
    pub final_message: String,
}

impl SessionRecord {
    fn info(&self, include_icon: bool, calling_uid: i32) -> NativeInstallSessionInfo {
        let scrub_data = calling_uid >= 10_000 && calling_uid != self.installer_uid;
        self.info_with_scrub(include_icon, scrub_data)
    }

    /// Mirrors `PackageInstallerSession.generateInfoScrubbed(includeIcon)` for the one
    /// system-server-owned committed-session broadcast payload.  This is deliberately not
    /// modeled as a synthetic caller UID: Java requests explicit scrubbing even when the
    /// session installer is privileged.
    fn info_scrubbed(&self, include_icon: bool) -> NativeInstallSessionInfo {
        self.info_with_scrub(include_icon, true)
    }

    fn info_with_scrub(&self, include_icon: bool, scrub_data: bool) -> NativeInstallSessionInfo {
        NativeInstallSessionInfo {
            sessionId: self.session_id,
            userId: self.user_id,
            installerPackageName: self.installer_package.clone(),
            installerAttributionTag: self.installer_attribution_tag.clone(),
            installerUid: self.installer_uid,
            appPackageName: self
                .preapproval_details
                .as_ref()
                .map(|details| details.packageName.clone())
                .or_else(|| self.package_name.clone())
                .or_else(|| self.params.appPackageName.clone()),
            resolvedBaseCodePath: None,
            appIconPng: if include_icon {
                self.preapproval_details
                    .as_ref()
                    .and_then(|details| details.iconPng.clone())
                    .or_else(|| self.params.appIconPng.clone())
            } else {
                None
            },
            appLabel: self
                .preapproval_details
                .as_ref()
                .map(|details| details.label.clone())
                .or_else(|| self.params.appLabel.clone()),
            progress: self.progress,
            sealed: self.sealed,
            active: self.active_count > 0,
            committed: self.committed,
            destroyed: self.destroyed,
            mode: self.params.mode,
            installReason: self.params.installReason,
            installScenario: self.params.installScenario,
            multiPackage: self.params.multiPackage,
            staged: self.params.staged,
            // API-34 SessionInfo generation leaves this field at its default even when the
            // hidden SessionParams override is set.
            forceQueryable: false,
            parentSessionId: self.parent_session_id,
            childSessionIds: self.child_session_ids.clone(),
            sessionReady: self.session_ready,
            sessionApplied: self.session_applied,
            sessionFailed: self.session_failed,
            sessionErrorCode: self.session_error_code,
            sessionErrorMessage: Some(self.session_error_message.clone()),
            createdMillis: self.created_millis,
            updatedMillis: self.updated_millis,
            installFlags: self.params.installFlags,
            installLocation: self.params.installLocation,
            sizeBytes: self.params.sizeBytes,
            originatingUri: (!scrub_data)
                .then(|| self.params.originatingUri.clone())
                .flatten(),
            originatingUid: self.params.originatingUid,
            referrerUri: (!scrub_data)
                .then(|| self.params.referrerUri.clone())
                .flatten(),
            grantedRuntimePermissions: self.params.grantedPermissions.clone(),
            whitelistedRestrictedPermissions: self.params.whitelistedRestrictedPermissions.clone(),
            autoRevokePermissionsMode: self.params.autoRevokePermissionsMode,
            rollbackDataPolicy: self.params.rollbackDataPolicy,
            packageSource: self.params.packageSource,
            requireUserAction: self.params.requireUserAction,
            preapprovalRequested: self.preapproval_requested,
            applicationEnabledSettingPersistent: self.params.applicationEnabledSettingPersistent,
            pendingUserActionReason: self.pending_user_action_reason,
        }
    }

    fn is_terminal(&self) -> bool {
        self.session_applied || self.session_failed
    }
}

#[derive(Default)]
struct InstallerState {
    sessions: BTreeMap<i32, SessionRecord>,
    allocated: BTreeSet<i32>,
    historical_by_installer: BTreeMap<i32, u32>,
    bypass_next_staged_installer_check: bool,
    bypass_next_allowed_apex_update_check: bool,
    disable_verification_for_uid: i32,
    unlimited_silent_updates: Option<String>,
    silent_update_throttle_seconds: i64,
    next_constraint_request_id: u64,
    next_session_generation: u64,
    next_stage_lease_generation: u64,
}

pub struct NativePackageInstallerAuthority {
    environment: Arc<dyn PackageInstallerEnvironment>,
    storage: Arc<LatePackageInstallerStorage>,
    state: Mutex<InstallerState>,
}

impl NativePackageInstallerAuthority {
    pub(crate) fn new(
        environment: Arc<dyn PackageInstallerEnvironment>,
        storage: Arc<LatePackageInstallerStorage>,
    ) -> Self {
        Self {
            environment,
            storage,
            state: Mutex::new(Self::empty_state()),
        }
    }

    fn empty_state() -> InstallerState {
        InstallerState {
            disable_verification_for_uid: INVALID_UID,
            next_constraint_request_id: 1,
            next_session_generation: 1,
            next_stage_lease_generation: 1,
            ..InstallerState::default()
        }
    }

    /// Mirrors `readSessionsLocked()`: systemReady clears any pre-ready in-memory session state,
    /// restores the AtomicFile records, and rebuilds transient graph fields.
    pub(crate) fn restore_recovered(&self, recovered: Vec<SessionRecord>) -> Result<(), String> {
        let mut state = Self::empty_state();
        for mut session in recovered {
            // AOSP only permits a missing stage for a multi-package parent.  Ignore an
            // individually corrupt recovered record rather than publishing an authority whose
            // later open/commit path would act on an invented stage.
            let session_id = session.session_id;
            let invalid = validate_params_shape(&mut session.params)
                .err()
                .or_else(|| (session_id <= 0).then(|| "invalid session ID".to_owned()))
                .or_else(|| {
                    (!session.params.multiPackage && session.stage.is_none())
                        .then(|| "leaf session has no stage".to_owned())
                });
            if let Some(error) = invalid {
                log::error!(
                    "PackageInstaller: skipping corrupt recovered session {session_id}: {error}"
                );
                continue;
            }
            if !state.allocated.insert(session_id) {
                log::error!(
                    "PackageInstaller: skipping duplicate recovered session ID {session_id}"
                );
                continue;
            }
            session.session_generation = allocate_session_generation(&mut state)?;
            session.stage_lease = None;
            state.sessions.insert(session_id, session);
        }
        reconcile_recovered(&mut state)?;
        retire_legacy_external_session_sets(&mut state);
        *self.state() = state;
        Ok(())
    }

    fn state(&self) -> MutexGuard<'_, InstallerState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Rejects the persisted-only `stageCid` shape before a read/open path consults Permission or
    /// another external authority. Normal directory and unknown-session paths retain their
    /// existing permission/error ordering and are validated again under the mutation/read lock.
    fn reject_legacy_external_before_effect(
        &self,
        session_id: i32,
        operation: &str,
    ) -> Result<(), String> {
        let state = self.state();
        if state.sessions.get(&session_id).map_or(false, |session| {
            matches!(
                session.stage.as_ref(),
                Some(StageLocation::ExternalContainer(_))
            )
        }) {
            return Err(legacy_external_stage_error(session_id, operation));
        }
        Ok(())
    }

    pub fn environment(&self) -> &Arc<dyn PackageInstallerEnvironment> {
        &self.environment
    }

    pub fn validate_session_transport(
        &self,
        session_id: i32,
        session_generation: u64,
    ) -> Result<(), String> {
        if session_generation == 0 {
            return Err("PackageInstaller session Binder generation is invalid".to_owned());
        }
        let state = self.state();
        let session = state
            .sessions
            .get(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        if session.session_generation != session_generation || session.destroyed {
            return Err(format!(
                "PackageInstaller session Binder for {session_id} is stale"
            ));
        }
        Ok(())
    }

    pub(crate) fn snapshot(&self) -> Vec<SessionRecord> {
        self.state().sessions.values().cloned().collect()
    }

    /// Captures a root session set for a boundary operation.  The caller receives no mutable
    /// authority; a completion must come back through this owner.  Work that was superseded by
    /// abandon/expiry is deliberately dropped instead of being run against a removed stage.
    pub fn session_set_work(&self, root_session_id: i32) -> Result<Option<SessionSetWork>, String> {
        let state = self.state();
        let Some(root) = state.sessions.get(&root_session_id) else {
            return Ok(None);
        };
        if root.destroyed || root.parent_session_id != INVALID_SESSION_ID {
            return Ok(None);
        }
        validate_session_set_stages(&state, root_session_id, "session handoff")?;
        validate_session_set_leases(&state, root_session_id, "session handoff")?;
        let mut ids = Vec::with_capacity(root.child_session_ids.len() + 1);
        ids.push(root_session_id);
        ids.extend(root.child_session_ids.iter().copied());
        let mut sessions = Vec::with_capacity(ids.len());
        for id in ids {
            let Some(session) = state.sessions.get(&id) else {
                return Ok(None);
            };
            if session.destroyed {
                return Ok(None);
            }
            sessions.push(session_work(session));
        }
        Ok(Some(SessionSetWork {
            root_session_id,
            sessions,
        }))
    }

    /// Captures a single-session operation such as preapproval.  See `session_set_work` for
    /// the ownership and stale-work rules.
    pub fn session_work(&self, session_id: i32) -> Result<Option<SessionInstallWork>, String> {
        let state = self.state();
        let Some(session) = state.sessions.get(&session_id) else {
            return Ok(None);
        };
        validate_session_stage(session, "session handoff")?;
        validate_supplied_stage_lease(session, session.stage_lease.as_ref(), "session handoff")?;
        Ok((!session.destroyed).then(|| session_work(session)))
    }

    pub fn resume_recovered(
        &self,
        boot_completed: bool,
        is_device_upgrading: bool,
    ) -> Result<AuthorityUpdate, String> {
        let now = self.environment.now_millis();
        let mut state = self.state();
        let mut update = AuthorityUpdate::none();

        // PackageInstallerService retains an orphan child's recorded parent identity and marks an
        // orphan staged child failed.  Reparenting it as a root would grant it a new lifecycle and
        // could submit an atomic child as an independent install after reboot.
        let orphan_staged_children: Vec<_> = state
            .sessions
            .values()
            .filter(|session| {
                session.params.staged
                    && session.parent_session_id != INVALID_SESSION_ID
                    && !state.sessions.contains_key(&session.parent_session_id)
                    && !session.is_terminal()
            })
            .map(|session| session.session_id)
            .collect();
        for session_id in orphan_staged_children {
            if let Some(session) = state.sessions.get_mut(&session_id) {
                session.session_ready = false;
                session.session_applied = false;
                session.session_failed = true;
                session.session_error_code = INSTALL_ACTIVATION_FAILED;
                session.session_error_message = format!(
                    "Orphan staged session {session_id}; parent {} is missing",
                    session.parent_session_id
                );
                session.updated_millis = now;
                update.persist = PersistMode::Scheduled;
                update.work.push(InstallerWork::RemoveStage {
                    session_id,
                    lease: session.stage_lease.take(),
                });
            }
        }

        // StagingManager.restoreSessions returns immediately when sys.boot_completed is already
        // true. PackageInstaller's orphan check above precedes that call in API 34, but destroyed
        // handling, DataLoader recreation, verification and install must not start afterwards.
        if boot_completed {
            return Ok(update);
        }

        let recovered_roots: Vec<_> = state
            .sessions
            .values()
            .filter(|session| {
                session.parent_session_id == INVALID_SESSION_ID
                    && session.params.staged
                    && session.committed
                    && !session.is_terminal()
            })
            .map(|session| {
                (
                    session.session_id,
                    session.destroyed,
                    session.session_ready,
                    session.child_session_ids.clone(),
                )
            })
            .collect();
        for (session_id, destroyed, session_ready, children) in recovered_roots {
            if is_device_upgrading && destroyed {
                // API 34's build-fingerprint branch precedes destroyed-session handling, so a
                // destroyed committed root is failed without an apexd abort attempt.
                let failed = fail_root(
                    &mut state,
                    session_id,
                    INSTALL_ACTIVATION_FAILED,
                    "Build fingerprint has changed",
                    now,
                )?;
                update.persist = PersistMode::Scheduled;
                update.events.extend(failed.events);
                update.work.extend(failed.work);
                update.staged_apex_transition |= failed.staged_apex_transition;
                update
                    .revoke_session_generations
                    .extend(failed.revoke_session_generations);
            } else if destroyed {
                let leases = session_set_stage_leases(&state, session_id)?;
                update
                    .work
                    .push(InstallerWork::AbortStaged { session_id, leases });
                for id in std::iter::once(session_id).chain(children.into_iter()) {
                    let lease = state
                        .sessions
                        .get_mut(&id)
                        .and_then(|session| session.stage_lease.take());
                    update.work.push(InstallerWork::RemoveStage {
                        session_id: id,
                        lease,
                    });
                }
                update.work.push(InstallerWork::RetireSessionSet {
                    root_session_id: session_id,
                });
            } else {
                // Recreate the runtime-only DataLoader/IncrementalFileStorages generation before
                // StagingManager resumes this committed staged session after system_server death.
                set_root_work_in_flight(&mut state, session_id, true)?;
                if session_ready
                    && !is_device_upgrading
                    && root_needs_data_loader(&state, session_id)?
                {
                    let generation = begin_root_data_loader(&mut state, session_id)?;
                    update.work.push(InstallerWork::PrepareDataLoader {
                        session_id,
                        generation,
                        continuation: DataLoaderContinuation::RestoreStaged,
                    });
                } else {
                    update
                        .work
                        .push(InstallerWork::RestoreStaged { session_id });
                }
            }
        }
        Ok(update)
    }

    /// Storage boot/mount reconciliation consumes generation-bound identities. Discovery and
    /// deletion of unclaimed stages remain entirely with Storage/installd.
    pub fn claimed_stage_requests(
        &self,
        volume_uuid: Option<&str>,
    ) -> Result<Vec<StageLeaseRequest>, String> {
        self.state()
            .sessions
            .values()
            .filter(|session| session.params.volumeUuid.as_deref() == volume_uuid)
            .filter_map(|session| match session.stage.as_ref() {
                Some(StageLocation::Directory(_)) => Some(stage_lease_request(session)),
                // A recovered CID is not a mounted stage and must never protect a guessed path
                // from Storage's orphan reconciliation.
                Some(StageLocation::ExternalContainer(_)) | None => None,
            })
            .collect()
    }

    /// Installs one complete Storage reconciliation batch atomically. Every directory session in
    /// the selected volume must have exactly one matching receipt; no partial lease set is
    /// published when Storage omits, duplicates, or changes an identity.
    pub fn install_reconciled_stage_leases(
        &self,
        requests: &[StageLeaseRequest],
        receipts: Vec<StageLeaseReceipt>,
    ) -> Result<(), String> {
        if receipts.len() != requests.len() {
            return Err("Storage returned an incomplete stage reconciliation batch".to_owned());
        }
        let mut by_session = BTreeMap::new();
        for receipt in receipts {
            validate_stage_lease_receipt(&receipt)?;
            if by_session
                .insert(receipt.request.session_id, receipt)
                .is_some()
            {
                return Err("Storage repeated a stage reconciliation receipt".to_owned());
            }
        }
        let mut state = self.state();
        let mut pending = Vec::with_capacity(requests.len());
        for request in requests {
            let receipt = by_session
                .remove(&request.session_id)
                .ok_or_else(|| format!("Storage omitted session {}", request.session_id))?;
            if &receipt.request != request {
                return Err(format!(
                    "Storage changed stage identity for session {}",
                    request.session_id
                ));
            }
            let session = state
                .sessions
                .get(&request.session_id)
                .ok_or_else(|| unknown(request.session_id))?;
            if stage_lease_request(session)? != *request {
                return Err(format!(
                    "session {} changed during stage reconciliation",
                    request.session_id
                ));
            }
            pending.push(receipt);
        }
        if !by_session.is_empty() {
            return Err("Storage returned a receipt for an unclaimed stage".to_owned());
        }
        for receipt in pending {
            let lease_generation = allocate_stage_lease_generation(&mut state)?;
            let session = state
                .sessions
                .get_mut(&receipt.request.session_id)
                .ok_or_else(|| unknown(receipt.request.session_id))?;
            session.stage_lease = Some(stage_lease_from_receipt(receipt, lease_generation));
        }
        Ok(())
    }

    /// Mirrors StagingManager's ready staged-APEX selection over the authoritative in-memory
    /// PackageInstaller graph. No path, parser, cache, or mutation capability crosses this edge.
    pub fn ready_staged_apex_sessions(&self) -> Vec<ReadyStagedApexSession> {
        let state = self.state();
        state
            .sessions
            .values()
            .filter(|session| {
                session.parent_session_id == INVALID_SESSION_ID
                    && session.params.staged
                    && session.committed
                    && session.session_ready
                    && !session.destroyed
                    && !session.session_failed
                    && !session.session_applied
                    && session_set_contains_apex(&state.sessions, session.session_id)
            })
            .map(|session| ReadyStagedApexSession {
                session_id: session.session_id,
                child_session_ids: if session.params.multiPackage {
                    session
                        .child_session_ids
                        .iter()
                        .filter_map(|id| state.sessions.get(id))
                        .filter(|child| child.params.installFlags & INSTALL_APEX != 0)
                        .map(|child| child.session_id)
                        .collect()
                } else {
                    Vec::new()
                },
            })
            .collect()
    }

    pub fn callback_visible(&self, package_snapshot: &dyn PackageInstallerCallbackComputer,
        session_id: i32, calling_uid: i32)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        let package = {
            let state = self.state();
            let Some(session) = state.sessions.get(&session_id) else { return Ok(true); };
            // Original getInstallerUid short-circuits BEFORE getPackageName. That getter is
            // ONLY mPackageName: preapproval/params fallback belongs to generateInfo, not here.
            if calling_uid == session.installer_uid { return Ok(true); }
            session.package_name.clone()
        };
        // ComputerEngine.canQueryPackage(uid, null) legitimately returns true. Preserve that
        // nullable value instead of manufacturing a package from SessionInfo's other fields.
        package_snapshot.can_query_package(calling_uid, package.as_deref())
    }

    pub fn retire_session_set(&self, root_session_id: i32) -> AuthorityUpdate {
        let mut state = self.state();
        let children = state
            .sessions
            .get(&root_session_id)
            .map(|session| session.child_session_ids.clone())
            .unwrap_or_default();
        for id in std::iter::once(root_session_id).chain(children.into_iter()) {
            if let Some(session) = state.sessions.remove(&id) {
                let count = state
                    .historical_by_installer
                    .entry(session.installer_uid)
                    .or_default();
                *count = count.saturating_add(1);
            }
        }
        AuthorityUpdate::scheduled()
    }

    /// Resolves the API-34 legacy missing-installerUid fallback only after Package authority has
    /// attached. An uninstalled legacy installer remains INVALID_UID exactly as PackageManager's
    /// lookup does; it is not replaced with a synthetic system identity.
    pub fn resolve_recovered_installer_uids(&self) -> Result<AuthorityUpdate, String> {
        let package_snapshot = self.environment.fresh_package_snapshot(SYSTEM_UID)?;
        let unresolved: Vec<_> = self
            .state()
            .sessions
            .values()
            .filter(|session| session.installer_uid == INVALID_UID)
            .filter_map(|session| {
                session
                    .installer_package
                    .clone()
                    .map(|package| (session.session_id, session.user_id, package))
            })
            .collect();
        let mut resolved = Vec::with_capacity(unresolved.len());
        for (session_id, user_id, package) in unresolved {
            resolved.push((session_id, package_snapshot.package_uid(&package, user_id)?));
        }
        self.environment
            .ensure_package_snapshot_current(package_snapshot.receipt())?;
        let mut changed = false;
        let mut state = self.state();
        for (session_id, installer_uid) in resolved {
            if installer_uid == INVALID_UID {
                continue;
            }
            if let Some(session) = state.sessions.get_mut(&session_id) {
                if session.installer_uid == INVALID_UID {
                    session.installer_uid = installer_uid;
                    session.original_installer_uid = installer_uid;
                    changed = true;
                }
            }
        }
        Ok(if changed {
            AuthorityUpdate::scheduled()
        } else {
            AuthorityUpdate::none()
        })
    }

    pub fn create_session<F>(
        &self,
        mut params: NativeInstallSessionParams,
        installer_attribution_tag: Option<&str>,
        requested_user_id: i32,
        caller: &PackageInstallerInstallVolumeCallerContext,
        resolve_automatic_install_volume: F,
    ) -> Result<(i32, AuthorityUpdate), String>
    where
        F: FnOnce(
            &dyn PackageInstallerEnvironment,
            &dyn PackageInstallerPackageSnapshot,
            &PackageInstallerInstallVolumeCallerContext,
            &NativeInstallSessionParams,
        ) -> Result<Option<String>, String>,
    {
        let calling_uid = caller.calling_uid();
        let calling_pid = caller.calling_pid();
        let installer_package_name = caller.calling_package_name();
        let package_snapshot = self.environment.fresh_package_snapshot(calling_uid)?;
        self.environment.enforce_cross_user(
            calling_uid,
            calling_pid,
            requested_user_id,
            true,
            true,
            "createSession",
        )?;
        if self.environment.is_install_restricted(requested_user_id)? {
            return Err("User restriction prevents installing".to_owned());
        }
        validate_params_shape(&mut params)?;
        if params.dataLoaderType != 0
            && !self.has_permission(calling_uid, calling_pid, PERMISSION_USE_INSTALLER_V2)?
        {
            return Err(format!("missing permission {PERMISSION_USE_INSTALLER_V2}"));
        }
        if params.installReason == 5
            && !self.has_permission(calling_uid, calling_pid, PERMISSION_MANAGE_ROLLBACKS)?
            && !self.has_permission(calling_uid, calling_pid, PERMISSION_TEST_MANAGE_ROLLBACKS)?
        {
            return Err("INSTALL_REASON_ROLLBACK requires rollback permission".to_owned());
        }

        // API 34 treats the framework system DataLoader as adb provenance.  It is still guarded
        // below by USE_SYSTEM_DATA_LOADERS; do not confuse that privileged source contract with
        // an arbitrary third-party DataLoader.
        let privileged_shell = self.environment.is_root_or_shell(calling_uid)
            || params.dataLoaderPackageName.as_deref() == Some("android")
            || self.environment.is_adopted_shell(calling_uid)?;
        let mut initiating_package = installer_package_name.to_owned();
        if privileged_shell {
            params.installFlags |= INSTALL_FROM_ADB;
            initiating_package = "com.android.shell".to_owned();
        } else {
            if calling_uid != SYSTEM_UID {
                self.environment
                    .check_package(calling_uid, installer_package_name)?;
            }
            let requested = params
                .requestedInstallerPackageName
                .as_deref()
                .unwrap_or(installer_package_name);
            if requested != installer_package_name
                && !self.has_permission(calling_uid, calling_pid, PERMISSION_INSTALL_PACKAGES)?
            {
                // This is the AppOps ownership check from createSessionInternal.  Without it an
                // unprivileged caller could record another package as installer of record.
                self.environment.check_package(calling_uid, requested)?;
            }
            params.installFlags &= !(INSTALL_FROM_ADB | INSTALL_ALL_USERS);
            params.installFlags |= INSTALL_REPLACE_EXISTING;
            if params.installFlags & INSTALL_VIRTUAL_PRELOAD != 0
                && !package_snapshot.is_caller_verifier(calling_uid)?
            {
                params.installFlags &= !INSTALL_VIRTUAL_PRELOAD;
            }
            if !self.has_permission(calling_uid, calling_pid, PERMISSION_INSTALL_TEST_ONLY)? {
                params.installFlags &= !INSTALL_ALLOW_TEST;
            }
        }

        let is_debuggable = self.environment.is_debuggable()?;
        if is_debuggable || self.environment.is_system_or_root(calling_uid) {
            params.installFlags |= INSTALL_ALLOW_DOWNGRADE;
        } else {
            params.installFlags &= !INSTALL_ALLOW_DOWNGRADE;
        }

        let is_apex = params.installFlags & INSTALL_APEX != 0;
        if is_apex {
            let allowed =
                self.has_permission(calling_uid, calling_pid, PERMISSION_INSTALL_PACKAGE_UPDATES)?
                    || self.has_permission(
                        calling_uid,
                        calling_pid,
                        PERMISSION_INSTALL_PACKAGES,
                    )?;
            if !allowed {
                return Err("Not allowed to perform APEX updates".to_owned());
            }
            if !self.environment.apex_supported()? {
                return Err("This device doesn't support APEX installation".to_owned());
            }
            if params.multiPackage {
                return Err("A multi-session can't be set as APEX".to_owned());
            }
        } else if params.staged
            && !self.has_permission(calling_uid, calling_pid, PERMISSION_INSTALL_PACKAGES)?
        {
            return Err(format!("missing permission {PERMISSION_INSTALL_PACKAGES}"));
        }

        if params.installFlags & INSTALL_BYPASS_LOW_TARGET_SDK_BLOCK != 0
            && !self.environment.is_system_root_or_shell(calling_uid)
            && !is_debuggable
        {
            params.installFlags &= !INSTALL_BYPASS_LOW_TARGET_SDK_BLOCK;
        }
        if params.forceQueryableOverride && !self.environment.is_root_or_shell(calling_uid) {
            params.forceQueryableOverride = false;
        }
        if params.installFlags & INSTALL_INSTANT_APP != 0
            && !self.environment.is_system_root_or_shell(calling_uid)
            && !package_snapshot.is_system_app_uid(calling_uid)?
        {
            return Err("Only system apps may request instant-app install".to_owned());
        }

        let requested_installer = params
            .requestedInstallerPackageName
            .clone()
            .unwrap_or_else(|| installer_package_name.to_owned());
        let system_root_shell = self.environment.is_system_root_or_shell(calling_uid);
        let staged_installer_allowed = if (params.staged || is_apex) && !system_root_shell {
            self.environment
                .is_staged_installer_allowed(&requested_installer)?
        } else {
            true
        };
        let has_install_permission =
            self.has_permission(calling_uid, calling_pid, PERMISSION_INSTALL_PACKAGES)?;
        if params.dataLoaderType != 0 {
            if is_apex {
                return Err("DataLoader installation of APEX modules is not allowed".to_owned());
            }
            if params.dataLoaderPackageName.as_deref() == Some("android")
                && !self.has_permission(
                    calling_uid,
                    calling_pid,
                    PERMISSION_USE_SYSTEM_DATA_LOADERS,
                )?
            {
                return Err(format!(
                    "missing permission {PERMISSION_USE_SYSTEM_DATA_LOADERS}"
                ));
            }
        }
        if !params.multiPackage {
            let has_grant =
                self.has_permission(calling_uid, calling_pid, PERMISSION_INSTALL_GRANT_RUNTIME)?;
            if params.installFlags & INSTALL_GRANT_ALL_REQUESTED_PERMISSIONS != 0 && !has_grant {
                return Err(format!(
                    "missing permission {PERMISSION_INSTALL_GRANT_RUNTIME}"
                ));
            }
            if (!params.grantedPermissions.is_empty() || !params.deniedPermissions.is_empty())
                && !has_grant
            {
                let all_changeable = params
                    .grantedPermissions
                    .iter()
                    .chain(params.deniedPermissions.iter())
                    .all(|permission| permission == "android.permission.USE_FULL_SCREEN_INTENT");
                if !all_changeable {
                    return Err(format!(
                        "missing permission {PERMISSION_INSTALL_GRANT_RUNTIME}"
                    ));
                }
            }
            if params.installFlags & INSTALL_INTERNAL != 0 {
                if !fits_on_internal(self.environment.as_ref(), caller, &params)? {
                    return Err("No suitable internal storage available".to_owned());
                }
            } else if params.installFlags & INSTALL_FORCE_VOLUME_UUID != 0 {
                // API 34 treats a caller-forced adopted volume as internal from the install-flag
                // point of view and does not run automatic placement policy.
                params.installFlags |= INSTALL_INTERNAL;
            } else {
                params.installFlags |= INSTALL_INTERNAL;
                // PackageInstaller owns the final policy decision. Every live Package, Storage,
                // Settings, Resources, and SystemProperties read happens before a session ID is
                // reserved or PI state is mutated, under the Binder identity-cleared scope in
                // `NativePackageInstallerService::createSession`.
                params.volumeUuid = resolve_automatic_install_volume(
                    self.environment.as_ref(),
                    package_snapshot.as_ref(),
                    caller,
                    &params,
                )?;
            }
        }

        let requested_uid =
            package_snapshot.package_uid(&requested_installer, requested_user_id)?;
        let installer_package = (requested_uid != INVALID_UID).then_some(requested_installer);
        let original_installer_package = installer_package.clone().unwrap_or_default();
        let managed_user = self
            .environment
            .is_user_organization_managed(requested_user_id)?;
        let can_enforce_update_ownership = self.has_permission(
            calling_uid,
            calling_pid,
            PERMISSION_ENFORCE_UPDATE_OWNERSHIP,
        )?;
        let originating_package =
            if params.originatingUid >= 0 && params.originatingUid != calling_uid {
                package_snapshot
                    .packages_for_uid(params.originatingUid)?
                    .into_iter()
                    .next()
            } else {
                None
            };
        let now = self.environment.now_millis();

        self.environment
            .ensure_package_snapshot_current(package_snapshot.receipt())?;

        let mut state = self.state();
        if state.disable_verification_for_uid != INVALID_UID {
            if state.disable_verification_for_uid == calling_uid {
                params.installFlags |= INSTALL_DISABLE_VERIFICATION;
            } else {
                params.installFlags &= !INSTALL_DISABLE_VERIFICATION;
            }
            state.disable_verification_for_uid = INVALID_UID;
        } else if params.installFlags & (INSTALL_FROM_ADB | INSTALL_ALLOW_TEST)
            != (INSTALL_FROM_ADB | INSTALL_ALLOW_TEST)
        {
            params.installFlags &= !INSTALL_DISABLE_VERIFICATION;
        }
        if (params.staged || is_apex)
            && !system_root_shell
            && !state.bypass_next_staged_installer_check
            && !staged_installer_allowed
        {
            return Err("Installer not allowed to commit staged/APEX install".to_owned());
        }
        if is_apex && (system_root_shell || state.bypass_next_allowed_apex_update_check) {
            params.installFlags |= INSTALL_DISABLE_ALLOWED_APEX_UPDATE_CHECK;
        } else {
            params.installFlags &= !INSTALL_DISABLE_ALLOWED_APEX_UPDATE_CHECK;
        }
        state.bypass_next_staged_installer_check = false;
        state.bypass_next_allowed_apex_update_check = false;

        let active = state
            .sessions
            .values()
            .filter(|session| session.installer_uid == calling_uid)
            .count();
        let limit = if has_install_permission {
            MAX_ACTIVE_WITH_PERMISSION
        } else {
            MAX_ACTIVE_WITHOUT_PERMISSION
        };
        if active >= limit {
            return Err(format!("Too many active sessions for UID {calling_uid}"));
        }
        if state
            .historical_by_installer
            .get(&calling_uid)
            .copied()
            .unwrap_or(0)
            >= MAX_HISTORICAL_PER_UID
        {
            return Err(format!(
                "Too many historical sessions for UID {calling_uid}"
            ));
        }

        let session_id = allocate_session_id(self.environment.as_ref(), &mut state)?;
        if managed_user {
            params.installFlags |= INSTALL_FROM_MANAGED_USER_OR_PROFILE;
        }
        if is_apex || !can_enforce_update_ownership {
            params.installFlags &= !INSTALL_REQUEST_UPDATE_OWNERSHIP;
        }
        params.requestUpdateOwnership = params.installFlags & INSTALL_REQUEST_UPDATE_OWNERSHIP != 0;
        // The ID is deliberately retained if Storage cannot resolve a location.  AOSP allocates
        // before all later failure points and never reuses an allocated ID in the same boot.
        // Do not call Storage while holding PackageInstaller's session lock.
        drop(state);
        let stage = if params.multiPackage {
            None
        } else {
            self.storage
                .require("createSession stage-location resolution")?
                .resolve_stage_location(session_id, &params)?
        };
        if !params.multiPackage && stage.is_none() {
            return Err("Storage returned no staging location for a leaf session".to_owned());
        }
        if matches!(stage.as_ref(), Some(StageLocation::ExternalContainer(_))) {
            return Err(legacy_external_stage_error(session_id, "createSession"));
        }
        let mut state = self.state();
        let session_generation = allocate_session_generation(&mut state)?;
        state.sessions.insert(
            session_id,
            SessionRecord {
                session_id,
                session_generation,
                user_id: requested_user_id,
                original_installer_uid: calling_uid,
                original_installer_package,
                installer_uid: calling_uid,
                installer_package,
                installer_package_uid: requested_uid,
                installer_attribution_tag: installer_attribution_tag.map(str::to_owned),
                initiating_package: Some(initiating_package),
                originating_package,
                update_owner_package: None,
                params,
                created_millis: now,
                updated_millis: now,
                committed_millis: 0,
                stage,
                stage_lease: None,
                prepared: false,
                sealed: false,
                committed: false,
                destroyed: false,
                active_count: 0,
                client_progress: 0.0,
                internal_progress: 0.0,
                progress: 0.0,
                reported_progress: -1.0,
                open_writers: 0,
                work_in_flight: false,
                pending_abandon: false,
                child_session_ids: Vec::new(),
                parent_session_id: INVALID_SESSION_ID,
                session_ready: false,
                session_applied: false,
                session_failed: false,
                session_error_code: INSTALL_UNKNOWN,
                session_error_message: String::new(),
                permissions_accepted: false,
                user_action_required: false,
                preapproval_requested: false,
                preapproval_details: None,
                package_name: None,
                version_code: -1,
                pending_user_action_reason: 0,
                files: Vec::new(),
                checksums: BTreeMap::new(),
                has_app_metadata: false,
                data_loader_finished: false,
                data_loader_in_flight: false,
                data_loader_generation: 0,
                data_loader_cleanup_requested: false,
                final_status: INSTALL_UNKNOWN,
                final_message: String::new(),
            },
        );
        let mut update = AuthorityUpdate::scheduled();
        update.events.push(event(
            session_id,
            requested_user_id,
            SessionEventKind::Created,
        ));
        Ok((session_id, update))
    }

    pub fn mark_prepared(&self, session_id: i32) -> Result<AuthorityUpdate, String> {
        let now = self.environment.now_millis();
        let mut state = self.state();
        let session = state
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        if session.destroyed {
            return Err("session destroyed".to_owned());
        }
        session.prepared = true;
        session.updated_millis = now;
        Ok(AuthorityUpdate::scheduled())
    }

    pub fn update_label(
        &self,
        session_id: i32,
        label: Option<&str>,
        calling_uid: i32,
    ) -> Result<AuthorityUpdate, String> {
        let mut state = self.state();
        let session = owner_session_mut(&mut state, session_id, calling_uid)?;
        let label = label.map(|value| trim_chars(value, MAX_SAFE_LABEL_LENGTH));
        if session.params.appLabel == label {
            return Ok(AuthorityUpdate::none());
        }
        session.params.appLabel = label;
        let mut update = AuthorityUpdate::scheduled();
        update.events.push(event(
            session_id,
            session.user_id,
            SessionEventKind::BadgingChanged,
        ));
        Ok(update)
    }

    pub fn update_icon(
        &self,
        session_id: i32,
        icon_png: Option<Vec<u8>>,
        calling_uid: i32,
    ) -> Result<AuthorityUpdate, String> {
        let mut state = self.state();
        let session = owner_session_mut(&mut state, session_id, calling_uid)?;
        session.params.appIconPng = icon_png;
        let mut update = AuthorityUpdate::scheduled();
        update.events.push(event(
            session_id,
            session.user_id,
            SessionEventKind::BadgingChanged,
        ));
        Ok(update)
    }

    pub fn open_session(
        &self,
        session_id: i32,
        calling_uid: i32,
        calling_pid: i32,
        supplied_lease: Option<&StageLease>,
    ) -> Result<(AuthorityUpdate, u64), String> {
        self.reject_legacy_external_before_effect(session_id, "openSession")?;
        let verifier = self.has_permission(
            calling_uid,
            calling_pid,
            PERMISSION_PACKAGE_VERIFICATION_AGENT,
        )?;
        let mut state = self.state();
        let session = state
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        if calling_uid != ROOT_UID
            && calling_uid != session.installer_uid
            && !(session.sealed && verifier)
        {
            return Err(format!("Caller has no access to session {session_id}"));
        }
        if session.destroyed {
            return Err("openSession not allowed after destruction".to_owned());
        }
        validate_session_stage(session, "openSession")?;
        validate_supplied_stage_lease(session, supplied_lease, "openSession")?;
        if !session.prepared {
            session.prepared = true;
        }
        session.active_count = session.active_count.saturating_add(1);
        let mut update = AuthorityUpdate::scheduled();
        if session.active_count == 1 {
            update.events.push(event(
                session_id,
                session.user_id,
                SessionEventKind::ActiveChanged(true),
            ));
        }
        Ok((update, session.session_generation))
    }

    /// Performs only the access/state half of `openSession`, so the storage owner can prepare a
    /// stage outside the session mutex before `open_session` publishes activity.  This prevents a
    /// failed `mkdir`/restorecon from leaving a session spuriously active.
    pub fn stage_for_open(
        &self,
        session_id: i32,
        calling_uid: i32,
        calling_pid: i32,
    ) -> Result<Option<StageLeaseAcquire>, String> {
        self.reject_legacy_external_before_effect(session_id, "openSession")?;
        let verifier = self.has_permission(
            calling_uid,
            calling_pid,
            PERMISSION_PACKAGE_VERIFICATION_AGENT,
        )?;
        let state = self.state();
        let session = state
            .sessions
            .get(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        if calling_uid != ROOT_UID
            && calling_uid != session.installer_uid
            && !(session.sealed && verifier)
        {
            return Err(format!("Caller has no access to session {session_id}"));
        }
        if session.destroyed {
            return Err("openSession not allowed after destruction".to_owned());
        }
        validate_session_stage(session, "openSession")?;
        Ok(match session.stage.as_ref() {
            None => None,
            Some(StageLocation::Directory(_)) => Some(match &session.stage_lease {
                Some(lease) => StageLeaseAcquire::Existing(lease.clone()),
                None => StageLeaseAcquire::Request(stage_lease_request(session)?),
            }),
            Some(StageLocation::ExternalContainer(_)) => {
                return Err(legacy_external_stage_error(session_id, "openSession"))
            }
        })
    }

    /// Accepts the Storage receipt from `stage_for_open` after all filesystem work completed.
    /// A concurrent restore/replacement or a changed directory identity rejects the late result.
    pub fn accept_stage_lease(&self, receipt: StageLeaseReceipt) -> Result<StageLease, String> {
        validate_stage_lease_receipt(&receipt)?;
        let mut state = self.state();
        let session = state
            .sessions
            .get(&receipt.request.session_id)
            .ok_or_else(|| unknown(receipt.request.session_id))?;
        if stage_lease_request(session)? != receipt.request {
            return Err(format!(
                "session {} changed while Storage prepared its stage",
                session.session_id
            ));
        }
        if let Some(existing) = &session.stage_lease {
            if existing.storage_generation == receipt.storage_generation
                && existing.directory_identity == receipt.directory_identity
            {
                return Ok(existing.clone());
            }
            return Err(format!(
                "session {} already owns a different stage lease",
                session.session_id
            ));
        }
        let lease_generation = allocate_stage_lease_generation(&mut state)?;
        let lease = stage_lease_from_receipt(receipt, lease_generation);
        state
            .sessions
            .get_mut(&lease.request.session_id)
            .ok_or_else(|| unknown(lease.request.session_id))?
            .stage_lease = Some(lease.clone());
        Ok(lease)
    }

    pub(crate) fn validate_session_close(
        &self,
        session_id: i32,
        session_generation: u64,
        calling_uid: i32,
    ) -> Result<(), String> {
        let state = self.state();
        let session = state
            .sessions
            .get(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        if session.session_generation != session_generation {
            return Err(format!(
                "PackageInstaller session Binder for {session_id} is stale"
            ));
        }
        assert_owner(session, calling_uid)
    }

    /// Releases the active reference minted for a generation-bound session Binder. Explicit
    /// close validates the transaction UID first; remote death consumes the already-authorized
    /// Binder capability. This mutation therefore must not consult ambient Binder identity.
    pub(crate) fn close_session_capability(
        &self,
        session_id: i32,
        session_generation: u64,
    ) -> AuthorityUpdate {
        let mut state = self.state();
        let Some(session) = state.sessions.get_mut(&session_id) else {
            return AuthorityUpdate::none();
        };
        if session.session_generation != session_generation {
            return AuthorityUpdate::none();
        }
        let was_active = session.active_count > 0;
        if was_active {
            session.active_count -= 1;
        }
        let mut update = AuthorityUpdate::none();
        if was_active && session.active_count == 0 {
            update.events.push(event(
                session_id,
                session.user_id,
                SessionEventKind::ActiveChanged(false),
            ));
        }
        update
    }

    pub fn set_progress(
        &self,
        session_id: i32,
        delta: f32,
        additive: bool,
        calling_uid: i32,
    ) -> Result<AuthorityUpdate, String> {
        if !delta.is_finite() {
            return Err("invalid progress".to_owned());
        }
        let mut state = self.state();
        let session = owner_session_mut(&mut state, session_id, calling_uid)?;
        session.client_progress = if additive {
            session.client_progress + delta
        } else {
            delta
        };
        session.progress = (session.client_progress * 0.8).clamp(0.0, 0.8)
            + (session.internal_progress * 0.2).clamp(0.0, 0.2);
        let first = session.reported_progress < 0.0;
        let publish = first || session.progress - session.reported_progress >= 0.01;
        let mut update = AuthorityUpdate::none();
        if publish {
            session.reported_progress = session.progress;
            update.events.push(event(
                session_id,
                session.user_id,
                SessionEventKind::ProgressChanged(session.progress),
            ));
        }
        Ok(update)
    }

    pub(crate) fn begin_stage_write(
        &self,
        session_id: i32,
        name: &str,
        calling_uid: i32,
    ) -> Result<StageWritePermit, String> {
        validate_ext_filename(name)?;
        let mut state = self.state();
        let session = owner_session_mut(&mut state, session_id, calling_uid)?;
        assert_prepared_not_sealed(session, "stageFile")?;
        validate_session_stage(session, "stageFile")?;
        if session.params.dataLoaderType != 0 {
            return Err("Cannot write regular files in a data loader session".to_owned());
        }
        let lease = session
            .stage_lease
            .clone()
            .ok_or_else(|| format!("session {session_id} has no current Storage stage lease"))?;
        // API 34's InstallLocationUtils.translateAllocateFlags maps only this Package install
        // flag into StorageManager's allocation-flag domain.  Freeze the translated fact while
        // the session and its lease are still the same mutex-protected incarnation; Storage must
        // never inspect mutable SessionParams itself.
        let storage_allocate_flags =
            if session.params.installFlags & INSTALL_ALLOCATE_AGGRESSIVE != 0 {
                STORAGE_MANAGER_FLAG_ALLOCATE_AGGRESSIVE
            } else {
                0
            };
        session.open_writers = session.open_writers.saturating_add(1);
        Ok(StageWritePermit {
            lease,
            storage_allocate_flags,
        })
    }

    /// RollbackManager's system-only whole-file link operation.  The Storage effect owns the
    /// link/chmod/restorecon/unlink sequence; keeping only the opaque stage here prevents a
    /// PackageInstaller path synthesis or a second SELinux authority.
    pub fn stage_via_hard_link(
        &self,
        session_id: i32,
        target: &str,
        calling_uid: i32,
    ) -> Result<StageLease, String> {
        if calling_uid != SYSTEM_UID {
            return Err("hard-link staging not allowed for caller".to_owned());
        }
        let Some(name) = target.rsplit('/').next().filter(|name| !name.is_empty()) else {
            return Err("hard-link target must name a file".to_owned());
        };
        validate_ext_filename(name)?;
        let mut state = self.state();
        let session = state
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        assert_prepared_not_sealed(session, "stageViaHardLink")?;
        validate_session_stage(session, "stageViaHardLink")?;
        session
            .stage_lease
            .clone()
            .ok_or_else(|| format!("session {session_id} has no current Storage stage lease"))
    }

    pub fn finish_stage_write(
        &self,
        session_id: i32,
        session_generation: u64,
        lease_generation: u64,
        success: bool,
    ) -> Result<AuthorityUpdate, String> {
        let now = self.environment.now_millis();
        let mut state = self.state();
        let Some(session) = state.sessions.get_mut(&session_id) else {
            return Ok(AuthorityUpdate::none());
        };
        if session.session_generation != session_generation
            || session
                .stage_lease
                .as_ref()
                .map(|lease| lease.lease_generation)
                != Some(lease_generation)
        {
            return Ok(AuthorityUpdate::none());
        }
        session.open_writers = session.open_writers.saturating_sub(1);
        if success {
            session.updated_millis = now;
            Ok(AuthorityUpdate::scheduled())
        } else {
            Ok(AuthorityUpdate::none())
        }
    }

    pub fn read_stage(
        &self,
        session_id: i32,
        name: &str,
        calling_uid: i32,
        calling_pid: i32,
    ) -> Result<StageLease, String> {
        validate_ext_filename(name)?;
        self.reject_legacy_external_before_effect(session_id, "openRead")?;
        let verifier = self.has_permission(
            calling_uid,
            calling_pid,
            PERMISSION_PACKAGE_VERIFICATION_AGENT,
        )?;
        let state = self.state();
        let session = state
            .sessions
            .get(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        assert_read_access(session, calling_uid, verifier)?;
        validate_session_stage(session, "openRead")?;
        if session.committed {
            return Err("openRead not allowed after commit".to_owned());
        }
        session
            .stage_lease
            .clone()
            .ok_or_else(|| format!("session {session_id} has no current Storage stage lease"))
    }

    pub fn names(
        &self,
        session_id: i32,
        calling_uid: i32,
        calling_pid: i32,
    ) -> Result<(Option<StageLease>, Vec<String>), String> {
        self.reject_legacy_external_before_effect(session_id, "getNames")?;
        let verifier = self.has_permission(
            calling_uid,
            calling_pid,
            PERMISSION_PACKAGE_VERIFICATION_AGENT,
        )?;
        let state = self.state();
        let session = state
            .sessions
            .get(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        assert_read_access(session, calling_uid, verifier)?;
        validate_session_stage(session, "getNames")?;
        if session.params.dataLoaderType != 0 && !session.committed {
            return Ok((
                None,
                session.files.iter().map(|file| file.name.clone()).collect(),
            ));
        }
        if session.params.multiPackage {
            return Ok((None, Vec::new()));
        }
        Ok((
            Some(session.stage_lease.clone().ok_or_else(|| {
                format!("session {session_id} has no current Storage stage lease")
            })?),
            Vec::new(),
        ))
    }

    pub fn app_metadata_stage(
        &self,
        session_id: i32,
        calling_uid: i32,
        require_uncommitted: bool,
    ) -> Result<StageLease, String> {
        let state = self.state();
        let session = state
            .sessions
            .get(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        assert_owner(session, calling_uid)?;
        assert_prepared_not_destroyed(session, "app metadata access")?;
        validate_session_stage(session, "app metadata access")?;
        if require_uncommitted && session.committed {
            return Err("app metadata access not allowed after commit".to_owned());
        }
        session
            .stage_lease
            .clone()
            .ok_or_else(|| format!("session {session_id} has no current Storage stage lease"))
    }

    pub fn fetch_session_ids(&self, session_id: i32, calling_uid: i32) -> Result<Vec<i32>, String> {
        let state = self.state();
        let session = state
            .sessions
            .get(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        assert_owner(session, calling_uid)?;
        if session.parent_session_id != INVALID_SESSION_ID {
            return Err("fetchPackageNames not allowed on child session".to_owned());
        }
        if !session.sealed {
            return Err("fetchPackageNames before sealing".to_owned());
        }
        if session.params.multiPackage {
            Ok(session.child_session_ids.clone())
        } else {
            Ok(vec![session_id])
        }
    }

    /// Returns the sealed leaf stage capabilities used by PI's own ApkLite package-name parser.
    /// D05 retains path/I/O authority; no Package snapshot or parsing callback crosses owners.
    pub fn fetch_package_name_stages(
        &self,
        session_ids: &[i32],
    ) -> Result<Vec<(i32, StageLease)>, String> {
        let state = self.state();
        let mut stages = Vec::with_capacity(session_ids.len());
        for session_id in session_ids {
            let session = state
                .sessions
                .get(session_id)
                .ok_or_else(|| unknown(*session_id))?;
            if !session.sealed || session.destroyed || session.params.multiPackage {
                return Err(format!(
                    "session {session_id} is not a sealed live leaf for fetchPackageNames"
                ));
            }
            validate_session_stage(session, "fetchPackageNames")?;
            stages.push((
                *session_id,
                session.stage_lease.clone().ok_or_else(|| {
                    format!("session {session_id} has no current Storage stage lease")
                })?,
            ));
        }
        Ok(stages)
    }

    /// Validates the marker operation without changing session state.  Storage creates the
    /// marker first; `record_removed_split` is called only after that succeeds, avoiding an
    /// in-memory removal which has no durable stage counterpart on I/O failure.
    pub fn prepare_remove_split(
        &self,
        session_id: i32,
        split_name: &str,
        calling_uid: i32,
    ) -> Result<(StageLease, String), String> {
        if split_name.is_empty() {
            return Err("split name must not be empty".to_owned());
        }
        let marker = format!("{split_name}.removed");
        validate_ext_filename(&marker)?;
        let mut state = self.state();
        let session = owner_session_mut(&mut state, session_id, calling_uid)?;
        if session.params.dataLoaderType != 0 {
            return Err("Cannot remove splits in a data loader session".to_owned());
        }
        if session.params.appPackageName.is_none() {
            return Err("Must specify package name to remove a split".to_owned());
        }
        assert_prepared_not_committed_destroyed(session, "removeSplit")?;
        let lease = session
            .stage_lease
            .clone()
            .ok_or_else(|| format!("session {session_id} has no current Storage stage lease"))?;
        Ok((lease, marker))
    }

    pub fn record_removed_split(
        &self,
        session_id: i32,
        split_name: &str,
        calling_uid: i32,
    ) -> Result<AuthorityUpdate, String> {
        if split_name.is_empty() {
            return Err("split name must not be empty".to_owned());
        }
        let mut state = self.state();
        let session = owner_session_mut(&mut state, session_id, calling_uid)?;
        if session.params.dataLoaderType != 0 {
            return Err("Cannot remove splits in a data loader session".to_owned());
        }
        if session.params.appPackageName.is_none() {
            return Err("Must specify package name to remove a split".to_owned());
        }
        assert_prepared_not_committed_destroyed(session, "removeSplit")?;
        // `createNewFile()` marker semantics are idempotent in AOSP.  The durable fact is the
        // Storage-owned marker itself, not a second PackageInstaller copy of that state.
        Ok(AuthorityUpdate::none())
    }

    pub fn set_checksums(
        &self,
        session_id: i32,
        name: &str,
        checksums: &[NativeChecksum],
        signature: &[u8],
        calling_uid: i32,
    ) -> Result<AuthorityUpdate, String> {
        if checksums.is_empty() {
            return Ok(AuthorityUpdate::none());
        }
        let mut state = self.state();
        let session = owner_session_mut(&mut state, session_id, calling_uid)?;
        assert_prepared_not_committed_destroyed(session, "setChecksums")?;
        if session.checksums.contains_key(name) {
            return Err("Duplicate checksums".to_owned());
        }
        session.checksums.insert(
            name.to_owned(),
            FileChecksums {
                checksums: checksums.to_vec(),
                signature: signature.to_vec(),
            },
        );
        Ok(AuthorityUpdate::scheduled())
    }

    /// `setChecksums` obtains and AppOps-validates the initiating installer before checking the
    /// session caller and state. This deliberately preserves API-34's observable exception order.
    pub fn checksum_installer_package(&self, session_id: i32) -> Result<String, String> {
        let state = self.state();
        let session = state
            .sessions
            .get(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        let installer_package =
            if session.initiating_package.as_deref() == Some("com.android.shell") {
                session.installer_package.as_deref()
            } else {
                session.initiating_package.as_deref()
            };
        installer_package
            .filter(|package| !package.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| "Installer package is empty".to_owned())
    }

    pub fn checksum_request(
        &self,
        session_id: i32,
        name: &str,
        calling_uid: i32,
        calling_pid: i32,
    ) -> Result<(StageLease, Option<String>), String> {
        validate_ext_filename(name)?;
        let verifier = self.has_permission(
            calling_uid,
            calling_pid,
            PERMISSION_PACKAGE_VERIFICATION_AGENT,
        )?;
        let state = self.state();
        let session = state
            .sessions
            .get(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        assert_read_access(session, calling_uid, verifier)?;
        let installer_package =
            if session.initiating_package.as_deref() == Some("com.android.shell") {
                session.installer_package.clone()
            } else {
                session.initiating_package.clone()
            };
        let lease = session
            .stage_lease
            .clone()
            .ok_or_else(|| format!("session {session_id} has no current Storage stage lease"))?;
        Ok((lease, installer_package))
    }

    pub fn data_loader_params(
        &self,
        session_id: i32,
        calling_uid: i32,
        calling_pid: i32,
    ) -> Result<Option<NativeDataLoaderParams>, String> {
        if !self.has_permission(calling_uid, calling_pid, PERMISSION_USE_INSTALLER_V2)? {
            return Err(format!("missing permission {PERMISSION_USE_INSTALLER_V2}"));
        }
        let state = self.state();
        let session = state
            .sessions
            .get(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        if session.params.dataLoaderType == 0 {
            return Ok(None);
        }
        Ok(Some(NativeDataLoaderParams {
            r#type: session.params.dataLoaderType,
            packageName: session
                .params
                .dataLoaderPackageName
                .clone()
                .ok_or_else(|| "data loader session is missing its package component".to_owned())?,
            className: session
                .params
                .dataLoaderClassName
                .clone()
                .ok_or_else(|| "data loader session is missing its class component".to_owned())?,
            arguments: session.params.dataLoaderArguments.clone(),
        }))
    }

    pub fn add_installation_file(
        &self,
        session_id: i32,
        file: &NativeInstallationFile,
        calling_uid: i32,
        calling_pid: i32,
    ) -> Result<AuthorityUpdate, String> {
        validate_ext_filename(&file.name)?;
        if file.lengthBytes < 0 {
            return Err("invalid installation file length".to_owned());
        }
        if !self.has_permission(calling_uid, calling_pid, PERMISSION_USE_INSTALLER_V2)? {
            return Err(format!("missing permission {PERMISSION_USE_INSTALLER_V2}"));
        }
        let mut state = self.state();
        let session = owner_session_mut(&mut state, session_id, calling_uid)?;
        assert_prepared_not_sealed(session, "addInstallationFile")?;
        if session.params.dataLoaderType == 0 {
            return Err("addInstallationFile requires a data loader session".to_owned());
        }
        if session.params.dataLoaderType == DATA_LOADER_STREAMING
            && file.location != INSTALLATION_LOCATION_DATA_APP
        {
            return Err(format!(
                "Non-incremental installation only supports /data/app placement: {}",
                file.name
            ));
        }
        if !matches!(
            file.location,
            INSTALLATION_LOCATION_DATA_APP
                | INSTALLATION_LOCATION_MEDIA_OBB
                | INSTALLATION_LOCATION_MEDIA_DATA
        ) {
            return Err(format!(
                "Invalid installation file location: {}",
                file.location
            ));
        }
        if session
            .files
            .iter()
            .any(|existing| existing.location == file.location && existing.name == file.name)
        {
            return Err("duplicate installation file".to_owned());
        }
        session.files.push(file.clone());
        Ok(AuthorityUpdate::scheduled())
    }

    pub fn remove_installation_file(
        &self,
        session_id: i32,
        location: i32,
        name: &str,
        calling_uid: i32,
        calling_pid: i32,
    ) -> Result<AuthorityUpdate, String> {
        validate_ext_filename(name)?;
        if !self.has_permission(calling_uid, calling_pid, PERMISSION_USE_INSTALLER_V2)? {
            return Err(format!("missing permission {PERMISSION_USE_INSTALLER_V2}"));
        }
        let mut state = self.state();
        let session = owner_session_mut(&mut state, session_id, calling_uid)?;
        assert_prepared_not_sealed(session, "removeInstallationFile")?;
        if session.params.dataLoaderType == 0 {
            return Err("removeInstallationFile requires a data loader session".to_owned());
        }
        if session.params.appPackageName.is_none() {
            return Err("Must specify package name to remove a split".to_owned());
        }
        if !matches!(
            location,
            INSTALLATION_LOCATION_DATA_APP
                | INSTALLATION_LOCATION_MEDIA_OBB
                | INSTALLATION_LOCATION_MEDIA_DATA
        ) {
            return Err(format!("Invalid installation file location: {location}"));
        }
        if session.params.dataLoaderType == DATA_LOADER_STREAMING
            && location != INSTALLATION_LOCATION_DATA_APP
        {
            return Err(
                "Non-incremental installation only supports /data/app placement".to_owned(),
            );
        }
        let marker = format!("{name}.removed");
        validate_ext_filename(&marker)?;
        if session
            .files
            .iter()
            .any(|file| file.location == location && file.name == marker)
        {
            return Err(format!("File already removed: {name}"));
        }
        session.files.push(NativeInstallationFile {
            location,
            name: marker,
            lengthBytes: -1,
            metadata: Vec::new(),
            signature: Vec::new(),
        });
        Ok(AuthorityUpdate::scheduled())
    }

    pub fn add_child(
        &self,
        parent_id: i32,
        child_id: i32,
        calling_uid: i32,
    ) -> Result<AuthorityUpdate, String> {
        let mut state = self.state();
        let mut parent = state
            .sessions
            .remove(&parent_id)
            .ok_or_else(|| unknown(parent_id))?;
        let existing_child_flags: Vec<i32> = parent
            .child_session_ids
            .iter()
            .filter_map(|id| state.sessions.get(id))
            .map(|session| session.params.installFlags)
            .collect();
        let result = (|| {
            let child = state
                .sessions
                .get_mut(&child_id)
                .ok_or_else(|| unknown(child_id))?;
            assert_owner(&parent, calling_uid)?;
            assert_prepared_not_sealed(&parent, "addChildSessionId")?;
            if !parent.params.multiPackage || child.params.multiPackage {
                return Err("invalid multi-package parent/child".to_owned());
            }
            if parent.params.staged != child.params.staged {
                return Err("inconsistent staged settings".to_owned());
            }
            if (parent.params.installFlags & INSTALL_ENABLE_ROLLBACK)
                != (child.params.installFlags & INSTALL_ENABLE_ROLLBACK)
            {
                return Err("inconsistent rollback settings".to_owned());
            }
            let child_is_apex = child.params.installFlags & INSTALL_APEX != 0;
            let has_apk = existing_child_flags
                .iter()
                .any(|flags| flags & INSTALL_APEX == 0)
                || !child_is_apex;
            let has_apex = existing_child_flags
                .iter()
                .any(|flags| flags & INSTALL_APEX != 0)
                || child_is_apex;
            if !parent.params.staged && has_apk && has_apex {
                return Err(
                    "Mix of APK and APEX is not supported for non-staged multi-package session"
                        .to_owned(),
                );
            }
            if child.parent_session_id != INVALID_SESSION_ID && child.parent_session_id != parent_id
            {
                return Err("child already has a parent".to_owned());
            }
            if child.committed || child.destroyed {
                return Err("child is in an invalid state".to_owned());
            }
            if !parent.child_session_ids.contains(&child_id) {
                child.parent_session_id = parent_id;
                parent.child_session_ids.push(child_id);
                parent.child_session_ids.sort_unstable();
            }
            Ok(AuthorityUpdate::scheduled())
        })();
        state.sessions.insert(parent_id, parent);
        result
    }

    pub fn remove_child(
        &self,
        parent_id: i32,
        child_id: i32,
        calling_uid: i32,
    ) -> Result<AuthorityUpdate, String> {
        let mut state = self.state();
        let mut parent = state
            .sessions
            .remove(&parent_id)
            .ok_or_else(|| unknown(parent_id))?;
        let result = (|| {
            assert_owner(&parent, calling_uid)?;
            assert_prepared_not_sealed(&parent, "removeChildSessionId")?;
            if !parent.child_session_ids.contains(&child_id) {
                return Ok(AuthorityUpdate::none());
            }
            if let Some(child) = state.sessions.get_mut(&child_id) {
                child.parent_session_id = INVALID_SESSION_ID;
            }
            parent.child_session_ids.retain(|id| *id != child_id);
            Ok(AuthorityUpdate::scheduled())
        })();
        state.sessions.insert(parent_id, parent);
        result
    }

    pub fn seal(&self, session_id: i32, calling_uid: i32) -> Result<AuthorityUpdate, String> {
        let mut state = self.state();
        seal_root(&mut state, session_id, calling_uid)?;
        Ok(AuthorityUpdate {
            persist: PersistMode::Blocking,
            events: Vec::new(),
            work: Vec::new(),
            staged_apex_transition: false,
            revoke_session_generations: Vec::new(),
        })
    }

    pub fn commit(
        &self,
        session_id: i32,
        for_transferred: bool,
        calling_uid: i32,
        calling_pid: i32,
    ) -> Result<AuthorityUpdate, String> {
        // Reject a recovered legacy CID before consulting external policy or mutating the
        // session. API-34 has no per-CID mount authority which could make this stage executable.
        {
            let state = self.state();
            let session = state
                .sessions
                .get(&session_id)
                .ok_or_else(|| unknown(session_id))?;
            if session.parent_session_id != INVALID_SESSION_ID {
                return Err("commit not allowed on child session".to_owned());
            }
            assert_owner(session, calling_uid)?;
            validate_session_set_stages(&state, session_id, "commit")?;
            validate_session_set_leases(&state, session_id, "commit")?;
        }
        if self.environment.secure_frp_enabled()?
            && !self.environment.secure_frp_install_allowed(calling_uid)?
        {
            return Err("Can't install packages while in secure FRP".to_owned());
        }
        if for_transferred
            && !self.has_permission(calling_uid, calling_pid, PERMISSION_INSTALL_PACKAGES)?
        {
            return Err(format!("missing permission {PERMISSION_INSTALL_PACKAGES}"));
        }
        let mut state = self.state();
        {
            let session = state
                .sessions
                .get(&session_id)
                .ok_or_else(|| unknown(session_id))?;
            if session.parent_session_id != INVALID_SESSION_ID {
                return Err("commit not allowed on child session".to_owned());
            }
            assert_owner(session, calling_uid)?;
            if for_transferred == (session.installer_uid == session.original_installer_uid) {
                return Err(if for_transferred {
                    "Session has not been transferred".to_owned()
                } else {
                    "Session has been transferred".to_owned()
                });
            }
            // markAsSealed() updates the remote receiver on every commit. A repeated call while
            // the owner work is outstanding must not enqueue a second verification/install.
            if session.work_in_flight || session.committed || session.is_terminal() {
                let mut update = AuthorityUpdate::none();
                if session.committed
                    && !session.permissions_accepted
                    && !session.work_in_flight
                    && !session.session_ready
                    && !session.is_terminal()
                {
                    update.events.push(event(
                        session_id,
                        session.user_id,
                        SessionEventKind::UserActionRequired {
                            action: "android.content.pm.action.CONFIRM_INSTALL".to_owned(),
                            reason: session.pending_user_action_reason,
                        },
                    ));
                }
                return Ok(update);
            }
        }
        seal_root(&mut state, session_id, calling_uid)?;
        set_root_work_in_flight(&mut state, session_id, true)?;
        let prepare_data_loader = root_needs_data_loader(&state, session_id)?;
        let data_loader_generation = if prepare_data_loader {
            Some(begin_root_data_loader(&mut state, session_id)?)
        } else {
            None
        };
        let mut update = AuthorityUpdate {
            persist: PersistMode::Blocking,
            events: Vec::new(),
            work: vec![if let Some(generation) = data_loader_generation {
                InstallerWork::PrepareDataLoader {
                    session_id,
                    generation,
                    continuation: DataLoaderContinuation::Validate,
                }
            } else {
                InstallerWork::Validate { session_id }
            }],
            staged_apex_transition: false,
            revoke_session_generations: Vec::new(),
        };
        activate_root(&mut state, session_id, &mut update.events)?;
        Ok(update)
    }

    /// Completes the asynchronous DataLoader/Incremental preparation barrier. A retryable
    /// service loss returns the sealed session to the caller without committing it; a terminal
    /// image/health failure uses PackageManager's API-34 media-unavailable legacy status.
    pub fn complete_data_loader(
        &self,
        session_id: i32,
        generation: u64,
        continuation: DataLoaderContinuation,
        result: DataLoaderPreparationResult,
    ) -> Result<AuthorityUpdate, String> {
        let now = self.environment.now_millis();
        let mut state = self.state();
        let Some(root) = state.sessions.get(&session_id) else {
            return Ok(AuthorityUpdate::none());
        };
        if !root.data_loader_in_flight
            || root.data_loader_generation != generation
            || !root.work_in_flight
            || root.is_terminal()
        {
            // DataLoader status callbacks are not trusted to be exact-once. Only the generation
            // that owns this explicit in-flight edge may advance the session.
            return Ok(AuthorityUpdate::none());
        }
        end_root_data_loader(&mut state, session_id)?;
        if state
            .sessions
            .get(&session_id)
            .map_or(false, |session| session.pending_abandon)
        {
            return finish_pending_abandon(&mut state, session_id, now);
        }
        match result {
            DataLoaderPreparationResult::Ready => {
                set_root_data_loader_finished(&mut state, session_id)?;
                Ok(AuthorityUpdate {
                    persist: PersistMode::None,
                    events: Vec::new(),
                    work: vec![match continuation {
                        DataLoaderContinuation::Validate => InstallerWork::Validate { session_id },
                        DataLoaderContinuation::RestoreStaged => {
                            InstallerWork::RestoreStaged { session_id }
                        }
                    }],
                    staged_apex_transition: false,
                    revoke_session_generations: Vec::new(),
                })
            }
            DataLoaderPreparationResult::Unavailable(message) => {
                if continuation == DataLoaderContinuation::RestoreStaged {
                    return fail_root(
                        &mut state,
                        session_id,
                        INSTALL_FAILED_MEDIA_UNAVAILABLE,
                        &format!("DataLoader unavailable during staged restore: {message}"),
                        now,
                    );
                }
                set_root_work_in_flight(&mut state, session_id, false)?;
                let root = state
                    .sessions
                    .get_mut(&session_id)
                    .ok_or_else(|| unknown(session_id))?;
                let mut update = AuthorityUpdate::none();
                deactivate_session(root, &mut update.events);
                update.events.push(event(
                    session_id,
                    root.user_id,
                    SessionEventKind::PendingStreaming(message),
                ));
                Ok(update)
            }
            DataLoaderPreparationResult::Failed(message) => fail_root(
                &mut state,
                session_id,
                INSTALL_FAILED_MEDIA_UNAVAILABLE,
                &message,
                now,
            ),
        }
    }

    pub fn update_data_loader_progress(
        &self,
        session_id: i32,
        generation: u64,
        progress: f32,
    ) -> Result<AuthorityUpdate, String> {
        if !progress.is_finite() {
            return Err("invalid Incremental loading progress".to_owned());
        }
        let mut state = self.state();
        let Some(session) = state.sessions.get_mut(&session_id) else {
            return Ok(AuthorityUpdate::none());
        };
        if session.params.dataLoaderType != DATA_LOADER_INCREMENTAL
            || session.data_loader_generation != generation
            || session.data_loader_cleanup_requested
            || session.is_terminal()
        {
            return Ok(AuthorityUpdate::none());
        }
        session.internal_progress = progress.clamp(0.0, 1.0);
        session.progress = (session.client_progress * 0.8).clamp(0.0, 0.8)
            + (session.internal_progress * 0.2).clamp(0.0, 0.2);
        let first = session.reported_progress < 0.0;
        if !first && session.progress - session.reported_progress < 0.01 {
            return Ok(AuthorityUpdate::none());
        }
        session.reported_progress = session.progress;
        let mut update = AuthorityUpdate::none();
        update.events.push(event(
            session_id,
            session.user_id,
            SessionEventKind::ProgressChanged(session.progress),
        ));
        Ok(update)
    }

    /// A health/unrecoverable callback may arrive after an earlier retryable Unavailable result
    /// consumed that generation's one-shot commit callback. Preserve API-34's terminal failure
    /// edge without allowing an old generation to fail a newer retry.
    pub fn fail_data_loader_generation(
        &self,
        session_id: i32,
        generation: u64,
        message: &str,
    ) -> Result<AuthorityUpdate, String> {
        let now = self.environment.now_millis();
        let mut state = self.state();
        let Some(session) = state.sessions.get(&session_id) else {
            return Ok(AuthorityUpdate::none());
        };
        let root_id = if session.parent_session_id == INVALID_SESSION_ID {
            session_id
        } else {
            session.parent_session_id
        };
        let Some(root) = state.sessions.get(&root_id) else {
            return Ok(AuthorityUpdate::none());
        };
        if root.data_loader_generation != generation || root.is_terminal() {
            return Ok(AuthorityUpdate::none());
        }
        fail_root(
            &mut state,
            root_id,
            INSTALL_FAILED_MEDIA_UNAVAILABLE,
            message,
            now,
        )
    }

    pub fn complete_validation(
        &self,
        session_id: i32,
        result: Result<CommitValidation, (i32, String)>,
    ) -> Result<AuthorityUpdate, String> {
        let now = self.environment.now_millis();
        let mut state = self.state();
        if state
            .sessions
            .get(&session_id)
            .map_or(false, |session| session.pending_abandon)
        {
            return finish_pending_abandon(&mut state, session_id, now);
        }
        let validation = match result {
            Ok(validation) => validation,
            Err((code, message)) => {
                return fail_root(&mut state, session_id, code, &message, now);
            }
        };
        let expected_ids = {
            let session = state
                .sessions
                .get(&session_id)
                .ok_or_else(|| unknown(session_id))?;
            if session.destroyed || !session.sealed || session.is_terminal() {
                return Ok(AuthorityUpdate::none());
            }
            let mut ids = Vec::with_capacity(session.child_session_ids.len() + 1);
            ids.push(session_id);
            ids.extend(session.child_session_ids.iter().copied());
            ids
        };
        let mut validations = BTreeMap::new();
        for item in validation.sessions {
            if item.package_name.as_ref().map_or(false, String::is_empty)
                || validations.insert(item.session_id, item).is_some()
            {
                return fail_root(
                    &mut state,
                    session_id,
                    INSTALL_FAILED_INTERNAL_ERROR,
                    "Package validation returned an invalid session set",
                    now,
                );
            }
        }
        if validations.len() != expected_ids.len()
            || expected_ids.iter().any(|id| !validations.contains_key(id))
        {
            return fail_root(
                &mut state,
                session_id,
                INSTALL_FAILED_INTERNAL_ERROR,
                "Package validation did not cover the committed session set",
                now,
            );
        }
        let transferred_to_wrong_package = {
            let session = state
                .sessions
                .get(&session_id)
                .ok_or_else(|| unknown(session_id))?;
            if session.destroyed || !session.sealed || session.is_terminal() {
                return Ok(AuthorityUpdate::none());
            }
            let root_validation = validations
                .get(&session_id)
                .ok_or_else(|| "missing root validation".to_owned())?;
            !session.params.multiPackage
                && session.installer_uid != session.original_installer_uid
                && root_validation.package_name.as_deref()
                    != Some(session.original_installer_package.as_str())
        };
        if transferred_to_wrong_package {
            return fail_root(
                &mut state,
                session_id,
                INSTALL_FAILED_PACKAGE_CHANGED,
                "Can only transfer sessions that update the original installer",
                now,
            );
        }
        for id in &expected_ids {
            let session = state.sessions.get(id).ok_or_else(|| unknown(*id))?;
            if session.destroyed || !session.sealed || session.is_terminal() {
                return Ok(AuthorityUpdate::none());
            }
        }
        let mut requires_user_action = false;
        let mut pending_user_action_reason = 0;
        for id in &expected_ids {
            let validation = validations
                .remove(id)
                .ok_or_else(|| "missing validated session".to_owned())?;
            let session = state.sessions.get_mut(id).ok_or_else(|| unknown(*id))?;
            if session.params.multiPackage != validation.package_name.is_none() {
                return fail_root(
                    &mut state,
                    session_id,
                    INSTALL_FAILED_INTERNAL_ERROR,
                    "Package validation returned an invalid multi-package root",
                    now,
                );
            }
            session.package_name = validation.package_name;
            session.version_code = validation.version_code;
            session.committed = true;
            session.committed_millis = now;
            session.updated_millis = now;
            session.pending_user_action_reason = validation.pending_user_action_reason;
            if validation.requires_user_action {
                requires_user_action = true;
                pending_user_action_reason = validation.pending_user_action_reason;
            }
        }
        let session = state
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        // `handleInstall()` freezes this once before verification. Only the root executes that
        // method; child VerifyingSessions therefore retain the false value initialized above.
        session.user_action_required = requires_user_action;
        let mut update = AuthorityUpdate::scheduled();
        if requires_user_action && !session.permissions_accepted {
            if session.active_count > 0 {
                session.active_count -= 1;
                if session.active_count == 0 {
                    update.events.push(event(
                        session_id,
                        session.user_id,
                        SessionEventKind::ActiveChanged(false),
                    ));
                }
            }
            update.events.push(event(
                session_id,
                session.user_id,
                SessionEventKind::UserActionRequired {
                    action: "android.content.pm.action.CONFIRM_INSTALL".to_owned(),
                    reason: pending_user_action_reason,
                },
            ));
            set_root_work_in_flight(&mut state, session_id, false)?;
        } else {
            update.work.push(InstallerWork::Verify { session_id });
        }
        Ok(update)
    }

    pub fn complete_verification(
        &self,
        session_id: i32,
        result: Result<(), (i32, String)>,
    ) -> Result<AuthorityUpdate, String> {
        let now = self.environment.now_millis();
        let mut state = self.state();
        if state
            .sessions
            .get(&session_id)
            .map_or(false, |session| session.pending_abandon)
        {
            return finish_pending_abandon(&mut state, session_id, now);
        }
        if let Err((code, message)) = result {
            return fail_root(&mut state, session_id, code, &message, now);
        }
        let contains_apex = session_set_contains_apex(&state.sessions, session_id);
        let session = state
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        if session.destroyed || !session.committed || session.is_terminal() || session.session_ready
        {
            return Ok(AuthorityUpdate::none());
        }
        if session.params.staged {
            session.session_ready = true;
            session.updated_millis = now;
            let mut update = AuthorityUpdate::scheduled();
            update.staged_apex_transition = contains_apex;
            update.events.push(event(
                session_id,
                session.user_id,
                SessionEventKind::Result(install_result(
                    session,
                    STATUS_SUCCESS,
                    INSTALL_SUCCEEDED,
                    "Session staged",
                )),
            ));
            set_root_work_in_flight(&mut state, session_id, false)?;
            Ok(update)
        } else {
            Ok(AuthorityUpdate {
                persist: PersistMode::None,
                events: Vec::new(),
                work: vec![InstallerWork::Install { session_id }],
                staged_apex_transition: false,
                revoke_session_generations: Vec::new(),
            })
        }
    }

    pub fn complete_install(
        &self,
        session_id: i32,
        result: Result<InstallCompletion, (i32, String)>,
    ) -> Result<AuthorityUpdate, String> {
        self.complete_install_generation(session_id, None, result)
    }

    /// Applies one root outcome from the single boot staged-restore batch only while the exact
    /// immutable PackageInstaller generation handed to StagingManager is still current.
    pub fn complete_recovered_staged_install(
        &self,
        session_id: i32,
        session_generation: u64,
        result: Result<InstallCompletion, (i32, String)>,
    ) -> Result<AuthorityUpdate, String> {
        self.complete_install_generation(session_id, Some(session_generation), result)
    }

    fn complete_install_generation(
        &self,
        session_id: i32,
        expected_session_generation: Option<u64>,
        result: Result<InstallCompletion, (i32, String)>,
    ) -> Result<AuthorityUpdate, String> {
        let now = self.environment.now_millis();
        let mut state = self.state();
        if let Some(expected) = expected_session_generation {
            let current = state
                .sessions
                .get(&session_id)
                .ok_or_else(|| unknown(session_id))?;
            if current.session_generation != expected {
                return Err(format!(
                    "stale staged restore for session {session_id} generation {expected}; current generation is {}",
                    current.session_generation
                ));
            }
        }
        let pending_abandon = state
            .sessions
            .get(&session_id)
            .map_or(false, |session| session.pending_abandon);
        if pending_abandon && result.is_err() {
            return finish_pending_abandon(&mut state, session_id, now);
        }
        if pending_abandon {
            let child_ids = state
                .sessions
                .get(&session_id)
                .ok_or_else(|| unknown(session_id))?
                .child_session_ids
                .clone();
            for id in std::iter::once(session_id).chain(child_ids.into_iter()) {
                if let Some(session) = state.sessions.get_mut(&id) {
                    session.pending_abandon = false;
                    session.destroyed = false;
                }
            }
        }
        match result {
            Err((code, message)) => fail_root(&mut state, session_id, code, &message, now),
            Ok(completion) => {
                let expected_ids = {
                    let root = state
                        .sessions
                        .get(&session_id)
                        .ok_or_else(|| unknown(session_id))?;
                    if root.destroyed || !root.committed || root.is_terminal() {
                        return Ok(AuthorityUpdate::none());
                    }
                    let mut ids = Vec::with_capacity(root.child_session_ids.len() + 1);
                    ids.push(session_id);
                    ids.extend(root.child_session_ids.iter().copied());
                    ids
                };
                let mut installed = BTreeMap::new();
                for item in completion.sessions {
                    if item.package_name.as_ref().map_or(false, String::is_empty)
                        || installed.insert(item.session_id, item).is_some()
                    {
                        return fail_root(
                            &mut state,
                            session_id,
                            INSTALL_FAILED_INTERNAL_ERROR,
                            "Package installer returned an invalid installed session set",
                            now,
                        );
                    }
                }
                if installed.len() != expected_ids.len()
                    || expected_ids.iter().any(|id| !installed.contains_key(id))
                {
                    return fail_root(
                        &mut state,
                        session_id,
                        INSTALL_FAILED_INTERNAL_ERROR,
                        "Package installer did not complete the committed session set",
                        now,
                    );
                }
                for id in &expected_ids {
                    let session = state.sessions.get(id).ok_or_else(|| unknown(*id))?;
                    let item = installed
                        .get(id)
                        .ok_or_else(|| "missing installed session".to_owned())?;
                    if session.destroyed || session.session_failed {
                        return Ok(AuthorityUpdate::none());
                    }
                    let valid_root = session.params.multiPackage
                        && item.package_name.is_none()
                        && item.package_uid == INVALID_UID;
                    let valid_leaf = !session.params.multiPackage
                        && item.package_uid >= 0
                        && item.package_name.is_some()
                        && item.package_name.as_deref() == session.package_name.as_deref();
                    if !valid_root && !valid_leaf {
                        return fail_root(
                            &mut state,
                            session_id,
                            INSTALL_FAILED_INTERNAL_ERROR,
                            "Package installer changed a validated package name",
                            now,
                        );
                    }
                }
                let mut update = AuthorityUpdate::scheduled();
                for id in expected_ids {
                    let installed_session = installed
                        .remove(&id)
                        .ok_or_else(|| "missing installed session".to_owned())?;
                    let session = state.sessions.get_mut(&id).ok_or_else(|| unknown(id))?;
                    // A multi-package root owns the commit transition.  Children may not carry
                    // their own `committed` bit, but a destroyed/failed child always makes this
                    // completion stale and must never receive a success callback.
                    if session.destroyed || session.session_failed {
                        return Ok(AuthorityUpdate::none());
                    }
                    session.session_applied = true;
                    session.session_ready = false;
                    session.work_in_flight = false;
                    session.pending_abandon = false;
                    session.destroyed = !session.params.staged;
                    session.final_status = INSTALL_SUCCEEDED;
                    session.final_message = "Session installed".to_owned();
                    session.updated_millis = now;
                    update
                        .revoke_session_generations
                        .push((id, session.session_generation));
                    update.events.push(event(
                        id,
                        session.user_id,
                        SessionEventKind::Result(NativeInstallResult {
                            sessionId: id,
                            packageName: installed_session.package_name.clone(),
                            status: STATUS_SUCCESS,
                            legacyStatus: INSTALL_SUCCEEDED,
                            statusMessage: Some("Session installed".to_owned()),
                            preapproval: false,
                            replacing: installed_session.replacing,
                        }),
                    ));
                    let session_commit_event = PackageSessionCommitEvent::successful(
                        session.info_scrubbed(true),
                        installed_session.replacing,
                    )?;
                    update.work.push(InstallerWork::PackageSessionCommitted {
                        event: session_commit_event,
                    });
                    update.events.push(event(
                        id,
                        session.user_id,
                        SessionEventKind::Finished(true),
                    ));
                    deactivate_session(session, &mut update.events);
                    queue_data_loader_release(
                        session,
                        DataLoaderReleaseReason::Complete,
                        &mut update.work,
                    );
                    // setSessionApplied()/destroyInternal() releases the stage for both staged
                    // and non-staged sessions; staged owner records remain queryable afterwards.
                    update.work.push(InstallerWork::RemoveStage {
                        session_id: id,
                        lease: session.stage_lease.take(),
                    });
                }
                if should_retire_root(&state, session_id) {
                    update.work.push(InstallerWork::RetireSessionSet {
                        root_session_id: session_id,
                    });
                }
                Ok(update)
            }
        }
    }

    /// Completes the transient restore work edge without changing persisted session readiness.
    /// API 34 uses this for a non-ready root deferred until BOOT_COMPLETED and when
    /// `sys.boot_completed` made the whole restore invocation return early.
    pub fn complete_recovered_staged_without_install(
        &self,
        session_id: i32,
        session_generation: u64,
    ) -> Result<AuthorityUpdate, String> {
        let mut state = self.state();
        let root = state
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        if root.session_generation != session_generation {
            return Err(format!(
                "stale staged restore deferral for session {session_id} generation {session_generation}; current generation is {}",
                root.session_generation
            ));
        }
        if root.parent_session_id != INVALID_SESSION_ID
            || !root.params.staged
            || !root.committed
            || root.is_terminal()
        {
            return Err(format!(
                "session {session_id} is no longer a committed nonterminal staged root"
            ));
        }
        if !root.work_in_flight {
            return Err(format!(
                "session {session_id} has no current staged restore work"
            ));
        }
        root.work_in_flight = false;
        Ok(AuthorityUpdate::none())
    }

    /// ACTION_BOOT_COMPLETED continuation for a root returned as `DeferredVerification` by the
    /// authoritative StagingManager batch.
    pub fn resume_deferred_staged_verification(
        &self,
        session_id: i32,
        session_generation: u64,
    ) -> Result<AuthorityUpdate, String> {
        let mut state = self.state();
        let root = state
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        if root.session_generation != session_generation {
            return Err(format!(
                "stale deferred verification for session {session_id} generation {session_generation}; current generation is {}",
                root.session_generation
            ));
        }
        if root.parent_session_id != INVALID_SESSION_ID
            || !root.params.staged
            || !root.committed
            || root.is_terminal()
            || root.session_ready
        {
            return Err(format!(
                "session {session_id} is no longer eligible for deferred staged verification"
            ));
        }
        if root.work_in_flight {
            return Err(format!(
                "session {session_id} already has work in flight during deferred verification"
            ));
        }
        root.work_in_flight = true;
        Ok(AuthorityUpdate {
            persist: PersistMode::None,
            events: Vec::new(),
            work: vec![InstallerWork::Verify { session_id }],
            staged_apex_transition: false,
            revoke_session_generations: Vec::new(),
        })
    }

    pub fn set_permissions_result(
        &self,
        session_id: i32,
        accepted: bool,
    ) -> Result<AuthorityUpdate, String> {
        let now = self.environment.now_millis();
        let mut state = self.state();
        let (root_id, preapproval_requested, committed) = {
            let Some(session) = state.sessions.get(&session_id) else {
                // PackageInstallerService deliberately treats a concurrently removed session as
                // a no-op after enforcing INSTALL_PACKAGES.
                return Ok(AuthorityUpdate::none());
            };
            if !session.sealed && !session.preapproval_requested {
                return Err("setPermissionsResult not allowed before sealing".to_owned());
            }
            if session.destroyed {
                return Err("setPermissionsResult not allowed after destruction".to_owned());
            }
            (
                if session.parent_session_id != INVALID_SESSION_ID && session.committed {
                    session.parent_session_id
                } else {
                    session_id
                },
                session.preapproval_requested,
                session.committed,
            )
        };
        if !accepted {
            return fail_root(
                &mut state,
                root_id,
                INSTALL_FAILED_ABORTED,
                "User rejected permissions",
                now,
            );
        }
        state
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| unknown(session_id))?
            .permissions_accepted = true;
        let mut update = AuthorityUpdate::scheduled();
        if preapproval_requested && !committed {
            let session = state
                .sessions
                .get(&session_id)
                .ok_or_else(|| unknown(session_id))?;
            update.events.push(event(
                session_id,
                session.user_id,
                SessionEventKind::Result(NativeInstallResult {
                    sessionId: session_id,
                    packageName: session.params.appPackageName.clone(),
                    status: STATUS_SUCCESS,
                    legacyStatus: INSTALL_SUCCEEDED,
                    statusMessage: None,
                    preapproval: true,
                    replacing: false,
                }),
            ));
        } else if committed {
            {
                let root = state
                    .sessions
                    .get_mut(&root_id)
                    .ok_or_else(|| unknown(root_id))?;
                if root.work_in_flight {
                    // Repeated UI acceptance may race the already-posted MSG_INSTALL equivalent;
                    // API-34's verification-in-progress guard makes that an idempotent no-op.
                    return Ok(update);
                }
                root.active_count = root.active_count.saturating_add(1);
                if root.active_count == 1 {
                    update.events.push(event(
                        root_id,
                        root.user_id,
                        SessionEventKind::ActiveChanged(true),
                    ));
                }
            }
            set_root_work_in_flight(&mut state, root_id, true)?;
            update.work.push(InstallerWork::Verify {
                session_id: root_id,
            });
        }
        Ok(update)
    }

    pub fn request_preapproval(
        &self,
        session_id: i32,
        details: &NativePreapprovalDetails,
        calling_uid: i32,
    ) -> Result<AuthorityUpdate, String> {
        if details.packageName.is_empty()
            || details.label.is_empty()
            || details.localeTag.is_empty()
        {
            return Err("invalid preapproval details".to_owned());
        }
        let available = self.environment.preapproval_available()?;
        let mut state = self.state();
        let session = owner_session_mut(&mut state, session_id, calling_uid)?;
        if session.params.multiPackage {
            return Err("preapproval not supported for multi-package parent".to_owned());
        }
        assert_prepared_not_sealed(session, "requestUserPreapproval")?;
        if session.preapproval_requested {
            return Err("preapproval already requested".to_owned());
        }
        session.preapproval_details = Some(details.clone());
        let mut update = AuthorityUpdate::scheduled();
        if !available {
            update.events.push(event(
                session_id,
                session.user_id,
                SessionEventKind::Result(NativeInstallResult {
                    sessionId: session_id,
                    packageName: Some(details.packageName.clone()),
                    status: STATUS_FAILURE_BLOCKED,
                    legacyStatus: -129,
                    statusMessage: Some("Pre-approval is unavailable".to_owned()),
                    preapproval: false,
                    replacing: false,
                }),
            ));
        } else {
            session.preapproval_requested = true;
            update.work.push(InstallerWork::Preapprove {
                session_id,
                details: details.clone(),
            });
        }
        Ok(update)
    }

    pub fn complete_preapproval(
        &self,
        session_id: i32,
        requires_user_action: bool,
    ) -> Result<AuthorityUpdate, String> {
        let state = self.state();
        let session = state
            .sessions
            .get(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        if session.destroyed || !session.preapproval_requested {
            return Ok(AuthorityUpdate::none());
        }
        let mut update = AuthorityUpdate::none();
        if requires_user_action && !session.permissions_accepted {
            update.events.push(event(
                session_id,
                session.user_id,
                SessionEventKind::UserActionRequired {
                    action: "android.content.pm.action.CONFIRM_PRE_APPROVAL".to_owned(),
                    reason: 0,
                },
            ));
        } else {
            update.events.push(event(
                session_id,
                session.user_id,
                SessionEventKind::Result(NativeInstallResult {
                    sessionId: session_id,
                    packageName: session.params.appPackageName.clone(),
                    status: STATUS_SUCCESS,
                    legacyStatus: INSTALL_SUCCEEDED,
                    statusMessage: None,
                    preapproval: true,
                    replacing: false,
                }),
            ));
        }
        Ok(update)
    }

    pub fn transfer(
        &self,
        session_id: i32,
        package_name: &str,
        calling_uid: i32,
    ) -> Result<AuthorityUpdate, String> {
        if package_name.is_empty() {
            return Err("destination package must not be empty".to_owned());
        }
        let user_id = {
            let state = self.state();
            state
                .sessions
                .get(&session_id)
                .ok_or_else(|| unknown(session_id))?
                .user_id
        };
        let package_snapshot = self.environment.fresh_package_snapshot(calling_uid)?;
        let destination_uid = package_snapshot.package_uid(package_name, user_id)?;
        if destination_uid == INVALID_UID {
            return Err("Destination package has no install identity".to_owned());
        }
        if !self
            .environment
            .has_uid_permission(destination_uid, PERMISSION_INSTALL_PACKAGES)?
        {
            return Err(format!(
                "Destination package {package_name} does not have {PERMISSION_INSTALL_PACKAGES}"
            ));
        }
        self.environment
            .ensure_package_snapshot_current(package_snapshot.receipt())?;
        let mut state = self.state();
        let session = owner_session_mut(&mut state, session_id, calling_uid)?;
        assert_prepared_not_sealed(session, "transfer")?;
        if session.open_writers != 0 {
            return Err("Files still open".to_owned());
        }
        // Match SessionParams.areHiddenOptionsSet(): only information visible through
        // SessionInfo may survive transfer to a different installer authority.
        if !transfer_options_are_visible(&session.params) {
            return Err("Can only transfer sessions that use public options".to_owned());
        }
        session.sealed = true;
        let old_lease = session.stage_lease.take();
        session.installer_uid = destination_uid;
        session.installer_package = Some(package_name.to_owned());
        session.installer_package_uid = destination_uid;
        session.initiating_package = Some(package_name.to_owned());
        session.originating_package = None;
        session.update_owner_package = Some(package_name.to_owned());
        Ok(AuthorityUpdate {
            persist: PersistMode::Blocking,
            events: Vec::new(),
            work: old_lease
                .into_iter()
                .map(|lease| InstallerWork::ReleaseStageLease { lease })
                .collect(),
            staged_apex_transition: false,
            revoke_session_generations: Vec::new(),
        })
    }

    pub fn abandon(&self, session_id: i32, calling_uid: i32) -> Result<AuthorityUpdate, String> {
        let now = self.environment.now_millis();
        let mut state = self.state();
        {
            let session = state
                .sessions
                .get(&session_id)
                .ok_or_else(|| unknown(session_id))?;
            assert_owner_or_system(session, calling_uid)?;
            if session.parent_session_id != INVALID_SESSION_ID {
                return Err("abandon not allowed on child session".to_owned());
            }
            if session.is_terminal() {
                return Ok(AuthorityUpdate::none());
            }
        }
        abandon_root(&mut state, session_id, now)
    }

    pub fn set_app_metadata(
        &self,
        session_id: i32,
        length: i64,
        present: bool,
        calling_uid: i32,
    ) -> Result<AuthorityUpdate, String> {
        if !(0..=MAX_APP_METADATA_BYTES).contains(&length) {
            return Err(format!(
                "App metadata exceeds {MAX_APP_METADATA_BYTES} bytes"
            ));
        }
        let mut state = self.state();
        let session = owner_session_mut(&mut state, session_id, calling_uid)?;
        assert_prepared_not_sealed(session, "setAppMetadata")?;
        session.has_app_metadata = present;
        Ok(AuthorityUpdate::scheduled())
    }

    pub fn query_info(
        &self,
        session_id: i32,
        calling_uid: i32,
        calling_pid: i32,
        include_icon: bool,
    ) -> Result<Option<NativeInstallSessionInfo>, String> {
        let (info, stage) = {
            let state = self.state();
            let Some(session) = state.sessions.get(&session_id) else { return Ok(None) };
            if session.params.staged && session.destroyed {
                return Ok(None);
            }
            (
                session.info(include_icon, calling_uid),
                session.stage.clone(),
            )
        };
        let package_snapshot = self.environment.fresh_package_snapshot(calling_uid)?;
        let result = if should_filter(&*package_snapshot, calling_uid, &info)? {
            None
        } else {
            Some(enrich_session_path(
                &*self.environment,
                &self.storage,
                info,
                stage.as_ref(),
                calling_uid,
                calling_pid,
            )?)
        };
        self.environment
            .ensure_package_snapshot_current(package_snapshot.receipt())?;
        Ok(result)
    }

    pub fn all_sessions(
        &self,
        user_id: i32,
        calling_uid: i32,
        calling_pid: i32,
    ) -> Result<Vec<NativeInstallSessionInfo>, String> {
        let package_snapshot = self.environment.fresh_package_snapshot(calling_uid)?;
        self.environment.enforce_cross_user(
            calling_uid,
            calling_pid,
            user_id,
            true,
            false,
            "getAllSessions",
        )?;
        let infos: Vec<_> = self
            .state()
            .sessions
            .values()
            .filter(|session| {
                session.user_id == user_id
                    && session.parent_session_id == INVALID_SESSION_ID
                    && !(session.params.staged && session.destroyed)
            })
            .map(|session| (session.info(false, calling_uid), session.stage.clone()))
            .collect();
        let result = infos
            .into_iter()
            .filter_map(|(info, stage)| {
                match should_filter(&*package_snapshot, calling_uid, &info) {
                    Ok(false) => Some(enrich_session_path(
                        &*self.environment,
                        &self.storage,
                        info,
                        stage.as_ref(),
                        calling_uid,
                        calling_pid,
                    )),
                    Ok(true) => None,
                    Err(error) => Some(Err(error)),
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.environment
            .ensure_package_snapshot_current(package_snapshot.receipt())?;
        Ok(result)
    }

    pub fn my_sessions(
        &self,
        installer_package: &str,
        user_id: i32,
        calling_uid: i32,
        calling_pid: i32,
    ) -> Result<Vec<NativeInstallSessionInfo>, String> {
        self.environment.enforce_cross_user(
            calling_uid,
            calling_pid,
            user_id,
            true,
            false,
            "getMySessions",
        )?;
        self.environment
            .check_package(calling_uid, installer_package)?;
        let sessions: Vec<_> = self
            .state()
            .sessions
            .values()
            .filter(|session| {
                session.user_id == user_id
                    && session.parent_session_id == INVALID_SESSION_ID
                    && session.installer_uid == calling_uid
                    && session.installer_package.as_deref() == Some(installer_package)
            })
            // API-34 getMySessions generates owner-selected records as SYSTEM_UID, so installer
            // provenance fields are not scrubbed after the AppOps/package ownership check.
            .map(|session| (session.info(false, SYSTEM_UID), session.stage.clone()))
            .collect();
        sessions
            .into_iter()
            .map(|(info, stage)| {
                enrich_session_path(
                    &*self.environment,
                    &self.storage,
                    info,
                    stage.as_ref(),
                    calling_uid,
                    calling_pid,
                )
            })
            .collect()
    }

    pub fn staged_sessions(
        &self,
        calling_uid: i32,
        calling_pid: i32,
    ) -> Result<Vec<NativeInstallSessionInfo>, String> {
        let package_snapshot = self.environment.fresh_package_snapshot(calling_uid)?;
        let infos: Vec<_> = self
            .state()
            .sessions
            .values()
            .filter(|session| session.params.staged && !session.destroyed)
            .map(|session| (session.info(false, calling_uid), session.stage.clone()))
            .collect();
        let result = infos
            .into_iter()
            .filter_map(|(info, stage)| {
                match should_filter(&*package_snapshot, calling_uid, &info) {
                    Ok(false) => Some(enrich_session_path(
                        &*self.environment,
                        &self.storage,
                        info,
                        stage.as_ref(),
                        calling_uid,
                        calling_pid,
                    )),
                    Ok(true) => None,
                    Err(error) => Some(Err(error)),
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.environment
            .ensure_package_snapshot_current(package_snapshot.receipt())?;
        Ok(result)
    }

    pub fn session_properties(
        &self,
        session_id: i32,
    ) -> Result<(bool, Vec<i32>, i32, bool, i32, bool, bool), String> {
        let state = self.state();
        let session = state
            .sessions
            .get(&session_id)
            .ok_or_else(|| unknown(session_id))?;
        Ok((
            session.params.multiPackage,
            session.child_session_ids.clone(),
            session.parent_session_id,
            session.params.staged,
            session.params.installFlags,
            session.params.applicationEnabledSettingPersistent,
            session.params.requestUpdateOwnership
                || session.params.installFlags & INSTALL_REQUEST_UPDATE_OWNERSHIP != 0,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn uninstall(
        &self,
        package_name: &str,
        version_code: i64,
        caller_package: &str,
        flags: i32,
        user_id: i32,
        calling_uid: i32,
        calling_pid: i32,
        existing_only: bool,
    ) -> Result<AuthorityUpdate, String> {
        let package_snapshot = self.environment.fresh_package_snapshot(calling_uid)?;
        self.environment.enforce_cross_user(
            calling_uid,
            calling_pid,
            user_id,
            true,
            true,
            "uninstall",
        )?;
        if !self.environment.is_root_or_shell(calling_uid) {
            self.environment
                .check_package(calling_uid, caller_package)?;
        }
        let has_delete =
            self.has_permission(calling_uid, calling_pid, PERMISSION_DELETE_PACKAGES)?;
        if existing_only && !has_delete {
            return Err(format!("missing permission {PERMISSION_DELETE_PACKAGES}"));
        }
        let silent = has_delete
            || self
                .environment
                .can_silently_install(caller_package, calling_uid)?;
        if !silent {
            let target_sdk = package_snapshot.package_target_sdk(caller_package, user_id)?;
            if target_sdk >= 28
                && !self.has_permission(
                    calling_uid,
                    calling_pid,
                    PERMISSION_REQUEST_DELETE_PACKAGES,
                )?
            {
                return Err(format!(
                    "missing permission {PERMISSION_REQUEST_DELETE_PACKAGES}"
                ));
            }
        }
        self.environment
            .ensure_package_snapshot_current(package_snapshot.receipt())?;
        Ok(AuthorityUpdate {
            persist: PersistMode::None,
            events: Vec::new(),
            work: vec![InstallerWork::Uninstall {
                package_name: package_name.to_owned(),
                version_code,
                caller_package: caller_package.to_owned(),
                flags,
                user_id,
                calling_uid,
                silent,
                existing_only,
            }],
            staged_apex_transition: false,
            revoke_session_generations: Vec::new(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn install_existing(
        &self,
        package_name: &str,
        install_flags: i32,
        install_reason: i32,
        user_id: i32,
        allowlisted_permissions: &[String],
        calling_uid: i32,
        calling_pid: i32,
    ) -> Result<AuthorityUpdate, String> {
        let permitted =
            self.has_permission(calling_uid, calling_pid, PERMISSION_INSTALL_PACKAGES)?
                || self.has_permission(
                    calling_uid,
                    calling_pid,
                    PERMISSION_INSTALL_EXISTING_PACKAGES,
                )?;
        if !permitted {
            return Err(format!(
                "missing {PERMISSION_INSTALL_PACKAGES} or {PERMISSION_INSTALL_EXISTING_PACKAGES}"
            ));
        }
        self.environment.enforce_cross_user(
            calling_uid,
            calling_pid,
            user_id,
            true,
            true,
            "installExistingPackage",
        )?;
        let install_restricted = self.environment.is_install_restricted(user_id)?;
        Ok(AuthorityUpdate {
            persist: PersistMode::None,
            events: Vec::new(),
            work: vec![InstallerWork::InstallExisting {
                package_name: package_name.to_owned(),
                install_flags,
                install_reason,
                user_id,
                calling_uid,
                install_restricted,
                allowlisted_permissions: allowlisted_permissions.to_vec(),
            }],
            staged_apex_transition: false,
            revoke_session_generations: Vec::new(),
        })
    }

    pub fn check_constraints(
        &self,
        installer_package: &str,
        package_names: &[String],
        constraints: &NativeInstallConstraints,
        timeout_millis: i64,
        calling_uid: i32,
    ) -> Result<(u64, AuthorityUpdate), String> {
        let package_snapshot = self.environment.fresh_package_snapshot(calling_uid)?;
        if !(0..=MAX_CONSTRAINT_TIMEOUT_MILLIS).contains(&timeout_millis) {
            return Err(format!("Invalid timeoutMillis={timeout_millis}"));
        }
        if package_snapshot
            .package_name_for_uid(calling_uid)?
            .as_deref()
            != Some(installer_package)
        {
            return Err("installer package does not match caller".to_owned());
        }
        if !self.environment.is_system_root_or_shell(calling_uid) {
            for package in package_names {
                if !package_snapshot.is_valid_constraint_package(installer_package, package)? {
                    return Err(format!("Caller has no access to package {package}"));
                }
            }
        }
        self.environment
            .ensure_package_snapshot_current(package_snapshot.receipt())?;
        let mut state = self.state();
        let request_id = state.next_constraint_request_id;
        state.next_constraint_request_id = state.next_constraint_request_id.wrapping_add(1).max(1);
        Ok((
            request_id,
            AuthorityUpdate {
                persist: PersistMode::None,
                events: Vec::new(),
                work: vec![InstallerWork::CheckConstraints {
                    request_id,
                    package_names: package_names.to_vec(),
                    constraints: constraints.clone(),
                    timeout_millis,
                }],
                staged_apex_transition: false,
                revoke_session_generations: Vec::new(),
            },
        ))
    }

    pub fn constraint_result(satisfied: bool) -> NativeInstallConstraintsResult {
        NativeInstallConstraintsResult {
            constraintsSatisfied: satisfied,
        }
    }

    pub fn set_bypass_staged(&self, value: bool, calling_uid: i32) -> Result<(), String> {
        self.enforce_system_root_shell(calling_uid)?;
        self.state().bypass_next_staged_installer_check = value;
        Ok(())
    }

    pub fn set_bypass_apex(&self, value: bool, calling_uid: i32) -> Result<(), String> {
        self.enforce_system_root_shell(calling_uid)?;
        self.state().bypass_next_allowed_apex_update_check = value;
        Ok(())
    }

    pub fn disable_verification_for_uid(&self, uid: i32, calling_uid: i32) -> Result<(), String> {
        self.enforce_system_root_shell(calling_uid)?;
        self.state().disable_verification_for_uid = uid;
        Ok(())
    }

    pub fn set_unlimited_silent_updates(
        &self,
        package: Option<&str>,
        calling_uid: i32,
    ) -> Result<(), String> {
        self.enforce_system_root_shell(calling_uid)?;
        self.state().unlimited_silent_updates = package.map(str::to_owned);
        Ok(())
    }

    pub fn set_silent_throttle(&self, seconds: i64, calling_uid: i32) -> Result<(), String> {
        self.enforce_system_root_shell(calling_uid)?;
        self.state().silent_update_throttle_seconds = seconds;
        Ok(())
    }

    pub fn expire_sessions(&self) -> AuthorityUpdate {
        let now = self.environment.now_millis();
        let mut state = self.state();
        let roots: Vec<_> = state
            .sessions
            .values()
            .filter(|session| session.parent_session_id == INVALID_SESSION_ID)
            .filter(|session| {
                if session.params.staged {
                    session.is_terminal()
                        && now.saturating_sub(session.updated_millis)
                            >= MAX_STAGED_TERMINAL_AGE_MILLIS
                } else {
                    now.saturating_sub(session.created_millis) >= MAX_SESSION_AGE_MILLIS
                }
            })
            .map(|session| session.session_id)
            .collect();
        let mut update = AuthorityUpdate::scheduled();
        for root in roots {
            remove_root(&mut state, root, &mut update);
        }
        update
    }

    /// Applies PackageInstallerService's low-storage session policy for one private volume.
    ///
    /// The returned stage requests are the exact younger directory sessions Storage must retain
    /// while deleting every other discovered stage on that volume. Old sessions abandon their
    /// root once, preserving the normal staged-abort, callback, lease-revocation and persistence
    /// work in `AuthorityUpdate`; an orphaned child never manufactures a replacement root.
    pub fn free_stage_dirs(
        &self,
        volume_uuid: Option<&str>,
    ) -> Result<(AuthorityUpdate, Vec<StageLeaseRequest>), String> {
        let now = self.environment.now_millis();
        let mut state = self.state();
        let target_volume = volume_uuid.map(str::to_owned);
        let mut retained = Vec::new();
        let mut roots_to_abandon = BTreeSet::new();
        for session in state.sessions.values() {
            let Some(StageLocation::Directory(_)) = session.stage.as_ref() else {
                continue;
            };
            if session.params.volumeUuid != target_volume {
                continue;
            }
            if now.saturating_sub(session.created_millis) < MAX_SESSION_AGE_ON_LOW_STORAGE_MILLIS {
                retained.push(stage_lease_request(session)?);
                continue;
            }
            let root_id = if session.parent_session_id == INVALID_SESSION_ID {
                session.session_id
            } else {
                session.parent_session_id
            };
            if state.sessions.contains_key(&root_id) {
                roots_to_abandon.insert(root_id);
            } else {
                log::error!(
                    "PackageInstaller freeStageDirs found orphan session {} parent {}",
                    session.session_id,
                    session.parent_session_id
                );
            }
        }

        let mut update = AuthorityUpdate::scheduled();
        for root_id in roots_to_abandon {
            let should_abandon = state
                .sessions
                .get(&root_id)
                .map(|root| !root.destroyed && !root.is_terminal())
                .unwrap_or(false);
            if !should_abandon {
                continue;
            }
            let abandon = abandon_root(&mut state, root_id, now)?;
            update.events.extend(abandon.events);
            update.work.extend(abandon.work);
            update
                .revoke_session_generations
                .extend(abandon.revoke_session_generations);
            update.staged_apex_transition |= abandon.staged_apex_transition;
        }
        Ok((update, retained))
    }

    pub fn on_installer_package_deleted(
        &self,
        app_id: i32,
        user_id: i32,
    ) -> Result<AuthorityUpdate, String> {
        let now = self.environment.now_millis();
        let mut state = self.state();
        let roots: Vec<_> = state
            .sessions
            .values()
            .filter(|session| session.parent_session_id == INVALID_SESSION_ID)
            .filter(|session| uid_app_id(session.installer_uid) == app_id)
            .filter(|session| user_id == -1 || uid_user_id(session.installer_uid) == user_id)
            .filter(|session| !session.is_terminal() && !session.destroyed)
            .map(|session| session.session_id)
            .collect();
        let mut update = AuthorityUpdate::scheduled();
        for root in roots {
            let abandon = abandon_root(&mut state, root, now)?;
            update.events.extend(abandon.events);
            update.work.extend(abandon.work);
            update
                .revoke_session_generations
                .extend(abandon.revoke_session_generations);
            update.staged_apex_transition |= abandon.staged_apex_transition;
        }
        Ok(update)
    }

    fn has_permission(&self, uid: i32, pid: i32, permission: &str) -> Result<bool, String> {
        self.environment.has_permission(uid, pid, permission)
    }

    fn enforce_system_root_shell(&self, uid: i32) -> Result<(), String> {
        if self.environment.is_system_root_or_shell(uid) {
            Ok(())
        } else {
            Err("Operation only allowed for system, root, or shell".to_owned())
        }
    }
}

fn translated_storage_allocate_flags(install_flags: i32) -> i32 {
    if install_flags & INSTALL_ALLOCATE_AGGRESSIVE != 0 {
        STORAGE_MANAGER_FLAG_ALLOCATE_AGGRESSIVE
    } else {
        0
    }
}

fn validate_install_volume_uuid(
    volume_uuid: Option<&str>,
    description: &str,
) -> Result<(), String> {
    if volume_uuid.map_or(false, |uuid| uuid.is_empty() || uuid.contains('/')) {
        Err(format!("{description} has an invalid private-volume UUID"))
    } else {
        Ok(())
    }
}

fn java_string_hash(value: Option<&str>) -> i32 {
    value.map_or(0, |value| {
        value.encode_utf16().fold(0_i32, |hash, unit| {
            hash.wrapping_mul(31).wrapping_add(i32::from(unit))
        })
    })
}

fn live_private_volumes(
    environment: &dyn PackageInstallerEnvironment,
) -> Result<Vec<PackageInstallerPrivateVolume>, String> {
    environment.ensure_install_volume_storage_ready()?;
    let volumes = environment.mounted_writable_private_volumes()?;
    let mut seen = BTreeSet::new();
    let mut internal_seen = false;
    for volume in &volumes {
        validate_install_volume_uuid(
            volume.volume_uuid.as_deref(),
            "Storage install-volume candidate",
        )?;
        if volume.internal != volume.volume_uuid.is_none() {
            return Err(
                "Storage install-volume candidate has inconsistent internal-volume identity"
                    .to_owned(),
            );
        }
        if !volume.canonical_path.starts_with('/')
            || volume.canonical_path == "/"
            || volume.canonical_path.ends_with('/')
            || volume
                .canonical_path
                .split('/')
                .skip(1)
                .any(|part| part.is_empty() || part == "." || part == "..")
        {
            return Err("Storage install-volume candidate path is not canonical".to_owned());
        }
        if !seen.insert(volume.volume_uuid.clone()) {
            return Err("Storage returned a duplicate install-volume candidate".to_owned());
        }
        if volume.internal {
            if internal_seen {
                return Err("Storage returned multiple internal private volumes".to_owned());
            }
            internal_seen = true;
        }
    }
    Ok(volumes)
}

fn check_fit_on_volume(
    environment: &dyn PackageInstallerEnvironment,
    caller: &PackageInstallerInstallVolumeCallerContext,
    volume: Option<&PackageInstallerPrivateVolume>,
    params: &NativeInstallSessionParams,
) -> Result<bool, String> {
    let Some(volume) = volume else { return Ok(false) };
    let resolved_uuid = environment.install_volume_uuid_for_path(&volume.canonical_path)?;
    if resolved_uuid.as_deref() != volume.volume_uuid.as_deref() {
        return Err(format!(
            "Storage changed the UUID for install-volume path {:?}",
            volume.canonical_path
        ));
    }
    let flags = translated_storage_allocate_flags(params.installFlags);
    let available = environment.install_volume_allocatable_bytes(
        caller,
        resolved_uuid.as_deref(),
        flags | STORAGE_MANAGER_FLAG_ALLOCATE_NON_CACHE_ONLY,
    )?;
    if available < 0 {
        return Err("Storage returned negative non-cache allocatable bytes".to_owned());
    }
    if params.sizeBytes <= available {
        return Ok(true);
    }
    let cache_clearable = environment.install_volume_allocatable_bytes(
        caller,
        resolved_uuid.as_deref(),
        flags | STORAGE_MANAGER_FLAG_ALLOCATE_CACHE_ONLY,
    )?;
    if cache_clearable < 0 {
        return Err("Storage returned negative cache-clearable bytes".to_owned());
    }
    let total = available
        .checked_add(cache_clearable)
        .ok_or_else(|| "Storage allocatable-byte result overflowed".to_owned())?;
    Ok(params.sizeBytes <= total)
}

fn fits_on_internal(
    environment: &dyn PackageInstallerEnvironment,
    caller: &PackageInstallerInstallVolumeCallerContext,
    params: &NativeInstallSessionParams,
) -> Result<bool, String> {
    let volumes = live_private_volumes(environment)?;
    check_fit_on_volume(
        environment,
        caller,
        volumes.iter().find(|volume| volume.internal),
        params,
    )
}

/// PI-owned API-34 `InstallLocationUtils.resolveInstallVolume` decision.
///
/// This function retains no input. Its caller holds one Package snapshot receipt across the
/// complete create-session operation and verifies currentness before mutating PI state.
pub(crate) fn resolve_install_volume(
    environment: &dyn PackageInstallerEnvironment,
    package_snapshot: &dyn PackageInstallerPackageSnapshot,
    caller: &PackageInstallerInstallVolumeCallerContext,
    params: &NativeInstallSessionParams,
) -> Result<Option<String>, String> {
    environment.ensure_install_volume_storage_ready()?;
    let force_allow_on_external = environment.force_allow_on_external()?;
    let allow_3rd_party_on_internal = environment.allow_3rd_party_on_internal()?;
    let existing = match params.appPackageName.as_deref() {
        Some(package_name) => package_snapshot.installed_package_placement(package_name)?,
        None => None,
    };
    if let Some(existing) = &existing {
        validate_install_volume_uuid(
            existing.volume_uuid.as_deref(),
            "Package installed placement",
        )?;
    }

    let volumes = live_private_volumes(environment)?;
    let internal = volumes.iter().find(|volume| volume.internal);
    let mut allowed: Vec<_> = volumes
        .iter()
        .filter(|volume| !volume.internal || allow_3rd_party_on_internal)
        .collect();
    // API 34 stores these candidates in ArrayMap. Its key iteration is signed Java String-hash
    // order (with Storage enumeration order retained for hash collisions), not insertion order.
    allowed.sort_by_key(|volume| java_string_hash(volume.volume_uuid.as_deref()));

    if let Some(existing) = &existing {
        if existing.system_app {
            if check_fit_on_volume(environment, caller, internal, params)? {
                return Ok(None);
            }
            return Err(format!(
                "Not enough space on existing volume {:?} for system app {:?}",
                existing.volume_uuid, params.appPackageName
            ));
        }
    }

    if !force_allow_on_external && params.installLocation == INSTALL_LOCATION_INTERNAL_ONLY {
        if let Some(existing) = &existing {
            if existing.volume_uuid.is_some() {
                return Err(format!(
                    "Cannot automatically move {:?} from {:?} to internal storage",
                    params.appPackageName, existing.volume_uuid
                ));
            }
        }
        if !allow_3rd_party_on_internal {
            return Err("Not allowed to install non-system apps on internal storage".to_owned());
        }
        if check_fit_on_volume(environment, caller, internal, params)? {
            return Ok(None);
        }
        return Err("Requested internal only, but not enough space".to_owned());
    }

    if let Some(existing) = &existing {
        let existing_volume = if existing.volume_uuid.is_none() {
            internal
        } else {
            allowed
                .iter()
                .copied()
                .find(|volume| volume.volume_uuid.as_deref() == existing.volume_uuid.as_deref())
        };
        if check_fit_on_volume(environment, caller, existing_volume, params)? {
            return Ok(existing.volume_uuid.clone());
        }
        return Err(format!(
            "Not enough space on existing volume {:?} for {:?}",
            existing.volume_uuid, params.appPackageName
        ));
    }

    let mut best_candidate = allowed.first().copied();
    match allowed.len().cmp(&1) {
        std::cmp::Ordering::Equal => {
            if check_fit_on_volume(environment, caller, best_candidate, params)? {
                return Ok(best_candidate.and_then(|volume| volume.volume_uuid.clone()));
            }
        }
        std::cmp::Ordering::Greater => {
            let flags = translated_storage_allocate_flags(params.installFlags);
            let mut best_available = i64::MIN;
            for volume in &allowed {
                let resolved_uuid =
                    environment.install_volume_uuid_for_path(&volume.canonical_path)?;
                if resolved_uuid.as_deref() != volume.volume_uuid.as_deref() {
                    return Err(format!(
                        "Storage changed the UUID for install-volume path {:?}",
                        volume.canonical_path
                    ));
                }
                let available = environment.install_volume_allocatable_bytes(
                    caller,
                    resolved_uuid.as_deref(),
                    flags,
                )?;
                if available < 0 {
                    return Err("Storage returned negative allocatable bytes".to_owned());
                }
                // ArrayMap iteration plus `>=` makes the later equal-sized volume win in API 34.
                if available >= best_available {
                    best_candidate = Some(volume);
                    best_available = available;
                }
            }
            if best_available >= params.sizeBytes {
                return Ok(best_candidate.and_then(|volume| volume.volume_uuid.clone()));
            }
        }
        std::cmp::Ordering::Less => {}
    }

    if !allowed.is_empty()
        && params.sizeBytes == JAVA_INTEGER_MAX_VALUE
        && environment.install_skip_size_check_for_max_int()?
    {
        return Ok(best_candidate.and_then(|volume| volume.volume_uuid.clone()));
    }

    Err(format!(
        "No special requests, but no room on allowed volumes; allow3rdPartyOnInternal={allow_3rd_party_on_internal}"
    ))
}

fn validate_params_shape(params: &mut NativeInstallSessionParams) -> Result<(), String> {
    if !params.multiPackage && !matches!(params.mode, MODE_FULL_INSTALL | MODE_INHERIT_EXISTING) {
        return Err(format!("Invalid install mode: {}", params.mode));
    }
    if params
        .appPackageName
        .as_ref()
        .map_or(false, |name| name.chars().count() > MAX_PACKAGE_NAME_LENGTH)
    {
        params.appPackageName = None;
    }
    if let Some(label) = params.appLabel.take() {
        params.appLabel = Some(trim_chars(&label, MAX_SAFE_LABEL_LENGTH));
    }
    if let Some(requested) = &params.requestedInstallerPackageName {
        if requested.chars().count() >= MAX_PACKAGE_NAME_LENGTH {
            params.requestedInstallerPackageName = None;
        }
    }
    let granted: BTreeSet<_> = params.grantedPermissions.iter().cloned().collect();
    let denied: BTreeSet<_> = params.deniedPermissions.iter().cloned().collect();
    if !granted.is_disjoint(&denied) {
        return Err("permission cannot be both granted and denied".to_owned());
    }
    match params.dataLoaderType {
        0 => {
            params.dataLoaderPackageName = None;
            params.dataLoaderClassName = None;
            params.dataLoaderArguments = None;
        }
        DATA_LOADER_STREAMING | DATA_LOADER_INCREMENTAL => {
            if params
                .dataLoaderPackageName
                .as_deref()
                .map_or(true, str::is_empty)
                || params
                    .dataLoaderClassName
                    .as_deref()
                    .map_or(true, str::is_empty)
            {
                return Err("data loader package and class are required".to_owned());
            }
        }
        other => return Err(format!("Invalid data loader type: {other}")),
    }
    Ok(())
}

fn reconcile_recovered(state: &mut InstallerState) -> Result<(), String> {
    let ids: BTreeSet<_> = state.sessions.keys().copied().collect();
    let mut invalid_staged_state = Vec::new();
    for session in state.sessions.values_mut() {
        session
            .child_session_ids
            .retain(|child| ids.contains(child));
        // Preserve a missing parent ID. PackageInstaller boot reconciliation must diagnose an
        // orphan staged child; silently turning it into a root changes its install authority.
        if session.session_ready as u8
            + session.session_applied as u8
            + session.session_failed as u8
            > 1
        {
            invalid_staged_state.push(session.session_id);
            continue;
        }
        session.active_count = 0;
        session.open_writers = 0;
        session.work_in_flight = false;
        session.pending_abandon = false;
        session.data_loader_finished = false;
        session.data_loader_in_flight = false;
        session.data_loader_generation = 0;
        session.data_loader_cleanup_requested = false;
    }
    for id in invalid_staged_state {
        log::error!("PackageInstaller: dropping recovered session {id} with invalid staged state");
        state.sessions.remove(&id);
    }
    let mut cyclic = Vec::new();
    for root in ids {
        let mut visiting = BTreeSet::new();
        if validate_acyclic(root, &state.sessions, &mut visiting).is_err() {
            cyclic.push(root);
        }
    }
    // Never repair a corrupt cycle by promoting its members to independent roots. That changes
    // atomic install authority and can install a child on its own after reboot. Drop every record
    // whose graph reaches the cycle; its ID remains allocated and Storage reconciliation removes
    // the now-unclaimed stage.
    cyclic.sort_unstable();
    cyclic.dedup();
    for id in cyclic {
        log::error!("PackageInstaller: dropping cyclic recovered session graph at {id}");
        state.sessions.remove(&id);
    }

    let graph: BTreeMap<_, _> = state
        .sessions
        .iter()
        .map(|(id, session)| {
            (
                *id,
                (
                    session.parent_session_id,
                    session.params.multiPackage,
                    session.params.staged,
                ),
            )
        })
        .collect();
    for (parent_id, parent) in &mut state.sessions {
        let parent_is_multi = parent.params.multiPackage;
        let parent_staged = parent.params.staged;
        parent.child_session_ids.retain(|child_id| {
            graph
                .get(child_id)
                .map_or(false, |(recorded_parent, child_is_multi, child_staged)| {
                    parent_is_multi
                        && !*child_is_multi
                        && *recorded_parent == *parent_id
                        && *child_staged == parent_staged
                })
        });
    }
    Ok(())
}

/// Removes the complete atomic set containing any legacy `stageCid` record.
///
/// API-34 retains `stageCid` only as a readable XML shape. There is no vold operation which can
/// turn it into a mounted directory, so repairing one member into an independent session would
/// both violate multi-package atomicity and manufacture storage authority. IDs remain allocated
/// for this boot, matching PackageInstaller's non-reuse rule.
fn retire_legacy_external_session_sets(state: &mut InstallerState) {
    let mut retired = state
        .sessions
        .iter()
        .filter_map(|(id, session)| {
            matches!(
                session.stage.as_ref(),
                Some(StageLocation::ExternalContainer(_))
            )
            .then_some(*id)
        })
        .collect::<BTreeSet<_>>();
    if retired.is_empty() {
        return;
    }

    loop {
        let mut changed = false;
        for (id, session) in &state.sessions {
            let shares_atomic_set = retired.contains(id)
                || (session.parent_session_id != INVALID_SESSION_ID
                    && retired.contains(&session.parent_session_id))
                || session
                    .child_session_ids
                    .iter()
                    .any(|child| retired.contains(child));
            if shares_atomic_set {
                changed |= retired.insert(*id);
                for child in &session.child_session_ids {
                    changed |= retired.insert(*child);
                }
            }
        }
        if !changed {
            break;
        }
    }

    for id in retired {
        if state.sessions.remove(&id).is_some() {
            log::error!(
                "PackageInstaller: abandoning recovered session {id}: legacy external-container stages are not executable on API 34"
            );
        }
    }
}

fn validate_session_set_stages(
    state: &InstallerState,
    root_id: i32,
    operation: &str,
) -> Result<(), String> {
    let root = state
        .sessions
        .get(&root_id)
        .ok_or_else(|| unknown(root_id))?;
    validate_session_stage(root, operation)?;
    for child_id in &root.child_session_ids {
        let child = state
            .sessions
            .get(child_id)
            .ok_or_else(|| format!("Session {root_id} references missing child {child_id}"))?;
        validate_session_stage(child, operation)?;
    }
    Ok(())
}

fn validate_session_set_leases(
    state: &InstallerState,
    root_id: i32,
    operation: &str,
) -> Result<(), String> {
    let root = state
        .sessions
        .get(&root_id)
        .ok_or_else(|| unknown(root_id))?;
    validate_supplied_stage_lease(root, root.stage_lease.as_ref(), operation)?;
    for child_id in &root.child_session_ids {
        let child = state
            .sessions
            .get(child_id)
            .ok_or_else(|| format!("Session {root_id} references missing child {child_id}"))?;
        validate_supplied_stage_lease(child, child.stage_lease.as_ref(), operation)?;
    }
    Ok(())
}

fn session_set_stage_leases(
    state: &InstallerState,
    root_id: i32,
) -> Result<Vec<StageLease>, String> {
    validate_session_set_stages(state, root_id, "staged abort")?;
    validate_session_set_leases(state, root_id, "staged abort")?;
    let root = state
        .sessions
        .get(&root_id)
        .ok_or_else(|| unknown(root_id))?;
    let mut leases = Vec::with_capacity(if root.params.multiPackage {
        root.child_session_ids.len()
    } else {
        1
    });
    if root.params.multiPackage {
        for child_id in &root.child_session_ids {
            let child = state
                .sessions
                .get(child_id)
                .ok_or_else(|| format!("Session {root_id} references missing child {child_id}"))?;
            leases.push(
                child
                    .stage_lease
                    .clone()
                    .ok_or_else(|| format!("Session {child_id} has no Storage lease"))?,
            );
        }
    } else {
        leases.push(
            root.stage_lease
                .clone()
                .ok_or_else(|| format!("Session {root_id} has no Storage lease"))?,
        );
    }
    Ok(leases)
}

fn validate_session_stage(session: &SessionRecord, operation: &str) -> Result<(), String> {
    match (&session.stage, session.params.multiPackage) {
        (None, true) => Ok(()),
        (Some(StageLocation::Directory(_)), false) => Ok(()),
        (Some(StageLocation::ExternalContainer(_)), _) => {
            Err(legacy_external_stage_error(session.session_id, operation))
        }
        (None, false) => Err(format!(
            "PackageInstaller {operation} rejected leaf session {} without a directory stage",
            session.session_id
        )),
        (Some(StageLocation::Directory(_)), true) => Err(format!(
            "PackageInstaller {operation} rejected multi-package parent {} with a leaf stage",
            session.session_id
        )),
    }
}

fn stage_lease_request(session: &SessionRecord) -> Result<StageLeaseRequest, String> {
    let stage = match &session.stage {
        Some(StageLocation::Directory(path)) if !session.params.multiPackage => {
            StageLocation::Directory(path.clone())
        }
        Some(StageLocation::ExternalContainer(_)) => {
            return Err(legacy_external_stage_error(
                session.session_id,
                "stage lease request",
            ))
        }
        Some(StageLocation::Directory(_)) | None => {
            return Err(format!(
                "PackageInstaller cannot issue a stage lease request for session {}",
                session.session_id
            ))
        }
    };
    Ok(StageLeaseRequest {
        session_id: session.session_id,
        user_id: session.user_id,
        installer_uid: session.installer_uid,
        session_generation: session.session_generation,
        volume_uuid: session.params.volumeUuid.clone(),
        stage,
    })
}

fn validate_stage_lease_receipt(receipt: &StageLeaseReceipt) -> Result<(), String> {
    let StageLocation::Directory(path) = &receipt.request.stage else {
        return Err("Storage cannot issue a lease for an external-container stage".to_owned());
    };
    if receipt.request.session_id <= 0
        || receipt.request.user_id < 0
        || receipt.request.installer_uid < 0
        || receipt.request.session_generation == 0
        || receipt.storage_generation == 0
        || receipt.directory_identity.device == 0
        || receipt.directory_identity.inode == 0
        || receipt.directory_identity.canonical_path != *path
    {
        return Err("Storage returned an invalid stage lease receipt".to_owned());
    }
    Ok(())
}

fn stage_lease_from_receipt(receipt: StageLeaseReceipt, lease_generation: u64) -> StageLease {
    StageLease {
        request: receipt.request,
        lease_generation,
        storage_generation: receipt.storage_generation,
        directory_identity: receipt.directory_identity,
    }
}

fn validate_supplied_stage_lease(
    session: &SessionRecord,
    supplied: Option<&StageLease>,
    operation: &str,
) -> Result<(), String> {
    if session.params.multiPackage {
        return if supplied.is_none() {
            Ok(())
        } else {
            Err(format!(
                "PackageInstaller {operation} received a stage lease for multi-package parent {}",
                session.session_id
            ))
        };
    }
    let current = session.stage_lease.as_ref().ok_or_else(|| {
        format!(
            "PackageInstaller {operation} rejected session {} without a current Storage lease",
            session.session_id
        )
    })?;
    if supplied == Some(current) && current.request == stage_lease_request(session)? {
        Ok(())
    } else {
        Err(format!(
            "PackageInstaller {operation} rejected stale stage lease for session {}",
            session.session_id
        ))
    }
}

fn legacy_external_stage_error(session_id: i32, operation: &str) -> String {
    format!(
        "PackageInstaller {operation} rejected session {session_id}: legacy external-container stages are not executable on API 34"
    )
}

fn validate_acyclic(
    id: i32,
    sessions: &BTreeMap<i32, SessionRecord>,
    visiting: &mut BTreeSet<i32>,
) -> Result<(), String> {
    if !visiting.insert(id) {
        return Err(format!("cycle through session {id}"));
    }
    if let Some(session) = sessions.get(&id) {
        for child in &session.child_session_ids {
            validate_acyclic(*child, sessions, visiting)?;
        }
    }
    visiting.remove(&id);
    Ok(())
}

fn session_set_contains_apex(sessions: &BTreeMap<i32, SessionRecord>, id: i32) -> bool {
    let Some(session) = sessions.get(&id) else {
        return false;
    };
    session.params.installFlags & INSTALL_APEX != 0
        || session
            .child_session_ids
            .iter()
            .any(|child| session_set_contains_apex(sessions, *child))
}

fn allocate_session_id(
    environment: &dyn PackageInstallerEnvironment,
    state: &mut InstallerState,
) -> Result<i32, String> {
    // Mirrors PackageInstallerService's do/while: the first attempt plus 32 retries.
    for _ in 0..=32 {
        let id = environment.random_session_id()?;
        if id > 0 && state.allocated.insert(id) {
            return Ok(id);
        }
    }
    Err("Failed to allocate session ID".to_owned())
}

fn allocate_session_generation(state: &mut InstallerState) -> Result<u64, String> {
    let generation = state.next_session_generation;
    if generation == 0 {
        return Err("PackageInstaller session generation exhausted".to_owned());
    }
    state.next_session_generation = generation
        .checked_add(1)
        .ok_or_else(|| "PackageInstaller session generation exhausted".to_owned())?;
    Ok(generation)
}

fn allocate_stage_lease_generation(state: &mut InstallerState) -> Result<u64, String> {
    let generation = state.next_stage_lease_generation;
    if generation == 0 {
        return Err("PackageInstaller stage lease generation exhausted".to_owned());
    }
    state.next_stage_lease_generation = generation
        .checked_add(1)
        .ok_or_else(|| "PackageInstaller stage lease generation exhausted".to_owned())?;
    Ok(generation)
}

fn session_work(session: &SessionRecord) -> SessionInstallWork {
    SessionInstallWork {
        session_id: session.session_id,
        session_generation: session.session_generation,
        user_id: session.user_id,
        original_installer_uid: session.original_installer_uid,
        original_installer_package: session.original_installer_package.clone(),
        installer_uid: session.installer_uid,
        installer_package: session.installer_package.clone(),
        installer_package_uid: session.installer_package_uid,
        installer_attribution_tag: session.installer_attribution_tag.clone(),
        initiating_package: session.initiating_package.clone(),
        originating_package: session.originating_package.clone(),
        update_owner_package: session.update_owner_package.clone(),
        params: session.params.clone(),
        stage: session.stage.clone(),
        stage_lease: session.stage_lease.clone(),
        parent_session_id: session.parent_session_id,
        child_session_ids: session.child_session_ids.clone(),
        created_millis: session.created_millis,
        committed_millis: session.committed_millis,
        committed: session.committed,
        sealed: session.sealed,
        session_ready: session.session_ready,
        session_applied: session.session_applied,
        session_failed: session.session_failed,
        session_error_code: session.session_error_code,
        session_error_message: session.session_error_message.clone(),
        permissions_accepted: session.permissions_accepted,
        user_action_required: session.user_action_required,
        package_name: session.package_name.clone(),
        version_code: session.version_code,
        files: session.files.clone(),
        checksums: session.checksums.clone(),
        has_app_metadata: session.has_app_metadata,
        data_loader_finished: session.data_loader_finished,
        data_loader_generation: session.data_loader_generation,
        incremental_finalization: None,
    }
}

fn owner_session_mut(
    state: &mut InstallerState,
    id: i32,
    uid: i32,
) -> Result<&mut SessionRecord, String> {
    let session = state.sessions.get_mut(&id).ok_or_else(|| unknown(id))?;
    assert_owner(session, uid)?;
    Ok(session)
}

fn assert_owner(session: &SessionRecord, uid: i32) -> Result<(), String> {
    if uid == ROOT_UID || uid == session.installer_uid {
        Ok(())
    } else {
        Err(format!("Session does not belong to uid {uid}"))
    }
}

fn assert_owner_or_system(session: &SessionRecord, uid: i32) -> Result<(), String> {
    if uid == SYSTEM_UID || uid == ROOT_UID || uid == session.installer_uid {
        Ok(())
    } else {
        Err(format!("Session does not belong to uid {uid}"))
    }
}

fn assert_read_access(session: &SessionRecord, uid: i32, verifier: bool) -> Result<(), String> {
    if uid != ROOT_UID && uid != session.installer_uid && !(session.sealed && verifier) {
        return Err(format!(
            "Caller has no access to session {}",
            session.session_id
        ));
    }
    if !session.prepared || session.destroyed {
        return Err("session is not readable".to_owned());
    }
    Ok(())
}

/// This is the API 34 `SessionParams.areHiddenOptionsSet()` predicate used by transfer.  Its
/// historical name is counterintuitive; preserve the source expression exactly so transfer
/// admits the same observable parameter sets as AOSP.
fn transfer_options_are_visible(params: &NativeInstallSessionParams) -> bool {
    const TRANSFER_HIDDEN_FLAGS: i32 = INSTALL_REQUEST_DOWNGRADE
        | INSTALL_ALLOW_DOWNGRADE
        | INSTALL_DONT_KILL_APP
        | INSTALL_INSTANT_APP
        | INSTALL_FULL_APP
        | INSTALL_VIRTUAL_PRELOAD
        | INSTALL_ALLOCATE_AGGRESSIVE;
    (params.installFlags & TRANSFER_HIDDEN_FLAGS) != params.installFlags
        || params.abiOverride.is_some()
        || params.volumeUuid.is_some()
}

fn assert_prepared_not_destroyed(session: &SessionRecord, operation: &str) -> Result<(), String> {
    if !session.prepared {
        Err(format!("{operation} before prepared"))
    } else if session.destroyed {
        Err(format!("{operation} not allowed after destruction"))
    } else {
        Ok(())
    }
}

fn assert_prepared_not_committed_destroyed(
    session: &SessionRecord,
    operation: &str,
) -> Result<(), String> {
    assert_prepared_not_destroyed(session, operation)?;
    if session.committed {
        Err(format!("{operation} not allowed after commit"))
    } else {
        Ok(())
    }
}

fn assert_prepared_not_sealed(session: &SessionRecord, operation: &str) -> Result<(), String> {
    assert_prepared_not_committed_destroyed(session, operation)?;
    if session.sealed {
        Err(format!("{operation} not allowed after sealing"))
    } else {
        Ok(())
    }
}

fn seal_root(state: &mut InstallerState, root_id: i32, calling_uid: i32) -> Result<(), String> {
    let children = {
        let root = state
            .sessions
            .get(&root_id)
            .ok_or_else(|| unknown(root_id))?;
        assert_owner(root, calling_uid)?;
        if root.parent_session_id != INVALID_SESSION_ID {
            return Err("operation not allowed on child session".to_owned());
        }
        root.child_session_ids.clone()
    };
    validate_session_set_stages(state, root_id, "seal")?;
    validate_session_set_leases(state, root_id, "seal")?;
    for id in std::iter::once(root_id).chain(children.into_iter()) {
        let session = state.sessions.get_mut(&id).ok_or_else(|| unknown(id))?;
        assert_prepared_not_destroyed(session, "seal")?;
        if session.open_writers != 0 {
            return Err("Files still open".to_owned());
        }
        session.sealed = true;
    }
    Ok(())
}

fn activate_root(
    state: &mut InstallerState,
    root_id: i32,
    events: &mut Vec<SessionEvent>,
) -> Result<(), String> {
    let session = state
        .sessions
        .get_mut(&root_id)
        .ok_or_else(|| unknown(root_id))?;
    session.active_count = session.active_count.saturating_add(1);
    if session.active_count == 1 {
        events.push(event(
            root_id,
            session.user_id,
            SessionEventKind::ActiveChanged(true),
        ));
    }
    Ok(())
}

fn deactivate_session(session: &mut SessionRecord, events: &mut Vec<SessionEvent>) {
    if session.active_count > 0 {
        session.active_count -= 1;
        if session.active_count == 0 {
            events.push(event(
                session.session_id,
                session.user_id,
                SessionEventKind::ActiveChanged(false),
            ));
        }
    }
}

fn set_root_work_in_flight(
    state: &mut InstallerState,
    root_id: i32,
    work_in_flight: bool,
) -> Result<(), String> {
    let child_ids = state
        .sessions
        .get(&root_id)
        .ok_or_else(|| unknown(root_id))?
        .child_session_ids
        .clone();
    for id in std::iter::once(root_id).chain(child_ids.into_iter()) {
        state
            .sessions
            .get_mut(&id)
            .ok_or_else(|| unknown(id))?
            .work_in_flight = work_in_flight;
    }
    Ok(())
}

fn root_needs_data_loader(state: &InstallerState, root_id: i32) -> Result<bool, String> {
    let root = state
        .sessions
        .get(&root_id)
        .ok_or_else(|| unknown(root_id))?;
    Ok(std::iter::once(root_id)
        .chain(root.child_session_ids.iter().copied())
        .filter_map(|id| state.sessions.get(&id))
        .any(|session| session.params.dataLoaderType != 0 && !session.data_loader_finished))
}

fn begin_root_data_loader(state: &mut InstallerState, root_id: i32) -> Result<u64, String> {
    let child_ids = state
        .sessions
        .get(&root_id)
        .ok_or_else(|| unknown(root_id))?
        .child_session_ids
        .clone();
    let generation = state
        .sessions
        .get(&root_id)
        .ok_or_else(|| unknown(root_id))?
        .data_loader_generation
        .checked_add(1)
        .ok_or_else(|| "DataLoader generation exhausted".to_owned())?;
    for id in std::iter::once(root_id).chain(child_ids.into_iter()) {
        let session = state.sessions.get_mut(&id).ok_or_else(|| unknown(id))?;
        // The root carries the generation token even when only a child is streamed.
        session.data_loader_generation = generation;
        session.data_loader_in_flight = true;
    }
    Ok(generation)
}

fn end_root_data_loader(state: &mut InstallerState, root_id: i32) -> Result<(), String> {
    let child_ids = state
        .sessions
        .get(&root_id)
        .ok_or_else(|| unknown(root_id))?
        .child_session_ids
        .clone();
    for id in std::iter::once(root_id).chain(child_ids.into_iter()) {
        state
            .sessions
            .get_mut(&id)
            .ok_or_else(|| unknown(id))?
            .data_loader_in_flight = false;
    }
    Ok(())
}

fn set_root_data_loader_finished(state: &mut InstallerState, root_id: i32) -> Result<(), String> {
    let child_ids = state
        .sessions
        .get(&root_id)
        .ok_or_else(|| unknown(root_id))?
        .child_session_ids
        .clone();
    for id in std::iter::once(root_id).chain(child_ids.into_iter()) {
        let session = state.sessions.get_mut(&id).ok_or_else(|| unknown(id))?;
        if session.params.dataLoaderType != 0 {
            session.data_loader_finished = true;
        }
    }
    Ok(())
}

fn queue_data_loader_release(
    session: &mut SessionRecord,
    reason: DataLoaderReleaseReason,
    work: &mut Vec<InstallerWork>,
) {
    if session.params.dataLoaderType == 0 || session.data_loader_cleanup_requested {
        return;
    }
    session.data_loader_in_flight = false;
    session.data_loader_cleanup_requested = true;
    work.push(InstallerWork::ReleaseDataLoader {
        session: session_work(session),
        reason,
    });
}

fn abandon_root(
    state: &mut InstallerState,
    root_id: i32,
    now: i64,
) -> Result<AuthorityUpdate, String> {
    let (abort_staged, notify_staged_apex, work_in_flight, child_ids) = {
        let root = state
            .sessions
            .get(&root_id)
            .ok_or_else(|| unknown(root_id))?;
        (
            root.params.staged && root.committed,
            root.params.staged
                && root.committed
                && root.session_ready
                && session_set_contains_apex(&state.sessions, root_id),
            root.work_in_flight,
            root.child_session_ids.clone(),
        )
    };
    // Explicit abandon marks staged sessions destroyed too. This is the durable distinction
    // between abandonment and a retained staged verification/activation failure.
    for id in std::iter::once(root_id).chain(child_ids.into_iter()) {
        let session = state.sessions.get_mut(&id).ok_or_else(|| unknown(id))?;
        session.destroyed = true;
        session.pending_abandon = work_in_flight;
        session.updated_millis = now;
    }
    // PackageInstallerSession defers callback and cleanup while validation/verification/install
    // owns the stage. Its completion on the same owner scheduler performs the terminal edge.
    if work_in_flight {
        return Ok(AuthorityUpdate::scheduled());
    }
    let leases = if abort_staged {
        session_set_stage_leases(state, root_id)?
    } else {
        Vec::new()
    };
    let mut update = fail_root(
        state,
        root_id,
        INSTALL_FAILED_ABORTED,
        "Session was abandoned",
        now,
    )?;
    update.staged_apex_transition = notify_staged_apex;
    if abort_staged {
        update.work.insert(
            0,
            InstallerWork::AbortStaged {
                session_id: root_id,
                leases,
            },
        );
    }
    Ok(update)
}

fn finish_pending_abandon(
    state: &mut InstallerState,
    root_id: i32,
    now: i64,
) -> Result<AuthorityUpdate, String> {
    let (abort_staged, notify_staged_apex) = {
        let root = state
            .sessions
            .get(&root_id)
            .ok_or_else(|| unknown(root_id))?;
        (
            root.params.staged && root.committed,
            root.params.staged
                && root.committed
                && root.session_ready
                && session_set_contains_apex(&state.sessions, root_id),
        )
    };
    let leases = if abort_staged {
        session_set_stage_leases(state, root_id)?
    } else {
        Vec::new()
    };
    let mut update = fail_root(
        state,
        root_id,
        INSTALL_FAILED_ABORTED,
        "Session was abandoned",
        now,
    )?;
    update.staged_apex_transition = notify_staged_apex;
    if abort_staged {
        update.work.insert(
            0,
            InstallerWork::AbortStaged {
                session_id: root_id,
                leases,
            },
        );
    }
    Ok(update)
}

fn fail_root(
    state: &mut InstallerState,
    root_id: i32,
    code: i32,
    message: &str,
    now: i64,
) -> Result<AuthorityUpdate, String> {
    let child_ids = state
        .sessions
        .get(&root_id)
        .ok_or_else(|| unknown(root_id))?
        .child_session_ids
        .clone();
    let mut update = AuthorityUpdate::scheduled();
    for id in std::iter::once(root_id).chain(child_ids.into_iter()) {
        let session = state.sessions.get_mut(&id).ok_or_else(|| unknown(id))?;
        session.work_in_flight = false;
        session.pending_abandon = false;
        if session.session_failed || session.session_applied {
            continue;
        }
        session.session_ready = false;
        session.session_applied = false;
        session.session_failed = true;
        session.session_error_code = code;
        session.session_error_message = message.to_owned();
        session.final_status = code;
        session.final_message = message.to_owned();
        session.destroyed |= !session.params.staged;
        session.updated_millis = now;
        update
            .revoke_session_generations
            .push((id, session.session_generation));
        update.events.push(event(
            id,
            session.user_id,
            SessionEventKind::Result(install_result(
                session,
                public_status_for_legacy(code),
                code,
                message,
            )),
        ));
        update.events.push(event(
            id,
            session.user_id,
            SessionEventKind::Finished(false),
        ));
        deactivate_session(session, &mut update.events);
        queue_data_loader_release(session, DataLoaderReleaseReason::Cancel, &mut update.work);
        // API-34 setSessionFailed() always invokes destroyInternal(). A staged record retains its
        // observable failed state but does not retain the Storage-owned stage contents.
        update.work.push(InstallerWork::RemoveStage {
            session_id: id,
            lease: session.stage_lease.take(),
        });
    }
    if should_retire_root(state, root_id) {
        update.work.push(InstallerWork::RetireSessionSet {
            root_session_id: root_id,
        });
    }
    Ok(update)
}

fn should_retire_root(state: &InstallerState, root_id: i32) -> bool {
    state.sessions.get(&root_id).map_or(false, |session| {
        !session.params.staged || session.destroyed || !session.committed
    })
}

fn public_status_for_legacy(status: i32) -> i32 {
    match status {
        INSTALL_SUCCEEDED => STATUS_SUCCESS,
        -1 | -5 | -6 | -7 | -8 | -10 | -13 | -112 => STATUS_FAILURE_CONFLICT,
        -2
        | -3
        | -11
        | -15
        | INSTALL_FAILED_PACKAGE_CHANGED
        | -24
        | -25
        | -26
        | -109..=-100
        | -117
        | -118 => STATUS_FAILURE_INVALID,
        -4 | -18 | -19 | -20 => STATUS_FAILURE_STORAGE,
        -9 | -12 | -14 | -16 | -17 | -28 | -29 | -111 | -113 => STATUS_FAILURE_INCOMPATIBLE,
        -21 | -22 | INSTALL_FAILED_ABORTED => STATUS_FAILURE_ABORTED,
        -129 => STATUS_FAILURE_BLOCKED,
        _ => STATUS_FAILURE,
    }
}

fn remove_root(state: &mut InstallerState, root_id: i32, update: &mut AuthorityUpdate) {
    let children = state
        .sessions
        .get(&root_id)
        .map(|session| session.child_session_ids.clone())
        .unwrap_or_default();
    for id in std::iter::once(root_id).chain(children.into_iter()) {
        if let Some(mut session) = state.sessions.remove(&id) {
            update
                .revoke_session_generations
                .push((id, session.session_generation));
            queue_data_loader_release(
                &mut session,
                DataLoaderReleaseReason::Cancel,
                &mut update.work,
            );
            update.work.push(InstallerWork::RemoveStage {
                session_id: id,
                lease: session.stage_lease.take(),
            });
            let count = state
                .historical_by_installer
                .entry(session.installer_uid)
                .or_default();
            *count = count.saturating_add(1);
        }
    }
}

fn should_filter(
    package_snapshot: &dyn PackageInstallerPackageSnapshot,
    calling_uid: i32,
    info: &NativeInstallSessionInfo,
) -> Result<bool, String> {
    if calling_uid == info.installerUid {
        return Ok(false);
    }
    let Some(package) = info.appPackageName.as_deref() else { return Ok(false) };
    Ok(!package_snapshot.can_query_package(calling_uid, package)?)
}

fn enrich_session_path(
    environment: &dyn PackageInstallerEnvironment,
    storage: &LatePackageInstallerStorage,
    mut info: NativeInstallSessionInfo,
    stage: Option<&StageLocation>,
    calling_uid: i32,
    calling_pid: i32,
) -> Result<NativeInstallSessionInfo, String> {
    if matches!(stage, Some(StageLocation::ExternalContainer(_))) {
        return Err(legacy_external_stage_error(
            info.sessionId,
            "session path query",
        ));
    }
    if environment.has_permission(
        calling_uid,
        calling_pid,
        PERMISSION_READ_INSTALLED_SESSION_PATHS,
    )? {
        info.resolvedBaseCodePath = storage
            .require("session-path resolution")?
            .resolved_base_code_path(info.sessionId, stage)?;
    }
    Ok(info)
}

#[cfg(test)]
mod stage_lease_tests {
    use super::*;

    fn receipt(stage: StageLocation) -> StageLeaseReceipt {
        StageLeaseReceipt {
            request: StageLeaseRequest {
                session_id: 41,
                user_id: 10,
                installer_uid: 10041,
                session_generation: 7,
                volume_uuid: None,
                stage,
            },
            storage_generation: 11,
            directory_identity: StageDirectoryIdentity {
                canonical_path: "/data/app/vmdl41.tmp".to_owned(),
                device: 2,
                inode: 3,
            },
            created: true,
        }
    }

    #[test]
    fn storage_receipt_requires_exact_directory_identity() {
        assert!(
            validate_stage_lease_receipt(&receipt(StageLocation::Directory(
                "/data/app/vmdl41.tmp".to_owned()
            )))
            .is_ok()
        );

        let mut changed = receipt(StageLocation::Directory("/data/app/vmdl41.tmp".to_owned()));
        changed.directory_identity.canonical_path = "/data/app/vmdl42.tmp".to_owned();
        assert!(validate_stage_lease_receipt(&changed).is_err());
        assert!(
            validate_stage_lease_receipt(&receipt(StageLocation::ExternalContainer(
                "smdl41.tmp".to_owned()
            )))
            .is_err()
        );
    }

    #[test]
    fn runtime_generations_are_nonzero_and_never_wrap() {
        let mut state = NativePackageInstallerAuthority::empty_state();
        assert_eq!(allocate_session_generation(&mut state).unwrap(), 1);
        assert_eq!(allocate_stage_lease_generation(&mut state).unwrap(), 1);
        state.next_session_generation = u64::MAX;
        state.next_stage_lease_generation = u64::MAX;
        assert!(allocate_session_generation(&mut state).is_err());
        assert!(allocate_stage_lease_generation(&mut state).is_err());
    }
}

fn install_result(
    session: &SessionRecord,
    status: i32,
    legacy_status: i32,
    message: &str,
) -> NativeInstallResult {
    NativeInstallResult {
        sessionId: session.session_id,
        packageName: session.package_name.clone(),
        status,
        legacyStatus: legacy_status,
        statusMessage: Some(message.to_owned()),
        preapproval: session.preapproval_requested && !session.committed,
        replacing: false,
    }
}

fn event(session_id: i32, user_id: i32, kind: SessionEventKind) -> SessionEvent {
    SessionEvent {
        session_id,
        user_id,
        kind,
    }
}

fn unknown(id: i32) -> String {
    format!("unknown session {id}")
}

fn validate_ext_filename(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\0')
        || name.chars().count() > 255
    {
        Err(format!("Invalid name: {name}"))
    } else {
        Ok(())
    }
}

fn trim_chars(value: &str, maximum: usize) -> String {
    value.chars().take(maximum).collect()
}

fn uid_user_id(uid: i32) -> i32 {
    uid.div_euclid(100_000)
}

fn uid_app_id(uid: i32) -> i32 {
    uid.rem_euclid(100_000)
}
