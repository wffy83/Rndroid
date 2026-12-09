// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StorageManager's process-start facts for Android 14.
//!
//! This module does not own PackageManager, PermissionManager, AppOps, UserManager, or vold
//! policy.  Their owners publish only the facts consumed by API-34 StorageManagerService.  The
//! mutable projection stays under Storage's lock on each original caller thread; queued work
//! uses its existing Handler. AMS reads an immutable snapshot through
//! [`ProcessStorageSnapshotAdapter`] without taking an owner lock or issuing a Binder transaction.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_storage_process;
#[cfg(not(native_services_image))]
extern crate native_package_installer;
#[cfg(not(native_services_image))]
extern crate native_user_storage_reset_facts;

mod app_data;
pub(crate) mod cloud_media_provider;
mod listener_registration;
pub use listener_registration::StorageInternalBroadcastSource;
pub use native_framework::native_storage_listener_client::StorageDiskScanned;
pub mod packageinstaller_stage;
pub mod settings;
mod storage_session_controller;
pub mod system_server;
mod vold_listener;

pub use app_data::*;
pub use storage_session_controller::{
    ExternalStorageServiceBindingSource,
    ExternalStorageServiceCloseConnectionRequest,
    ExternalStorageServiceConnectionCloser,
    ExternalStorageServiceConnectionReceipt,
    ExternalStorageServiceConnectionRequest,
    ExternalStorageServiceConnectionSink,
    ExternalStorageServiceEndSessionRequest,
    ExternalStorageServiceResetFailureKiller,
    ExternalStorageSessionResetAttachmentReceipt,
    NativeExternalStorageSessionResetAttachment,
    NativeExternalStorageSessionResetBinder,
    NativeStorageSessionControllerResetAttachment,
    StorageManagerFreeCache,
};
#[cfg(not(native_services_image))]
pub use storage_session_controller::{
    ExternalStorageServiceCloseConnectionReceipt,
    ExternalStorageServiceEndSessionReceipt,
    ExternalStorageServiceResetInvalidationSink,
    ExternalStorageServiceResetLease,
    ExternalStorageSessionResetBinder,
    NativeStorageSessionControllerResetAdapter,
    StorageSessionControllerResetInvalidationSink,
    StorageSessionControllerResetSessionSink,
    StorageSessionControllerSessionReceipt,
    StorageSessionCallFailure,
    StorageSessionVolumeMount,
};
pub use system_server::*;
pub use vold_listener::{
    StorageManagerDestroyUserKeyError,
    StorageManagerUserStorageVoldProducer,
    StorageManagerVoldCompletionSink,
    StorageUserDataError,
};
#[cfg(not(native_services_image))]
pub use vold_listener::{
    StorageManagerCredentialFact,
    StorageManagerSystemUnlockedUsersProducer,
    StorageManagerVoldProducer,
    StorageManagerVoldResetEffectsSource,
    StorageSessionControllerResetAdapter,
    StorageSessionControllerResetHandlerCancellation,
    StorageSessionControllerResetHandlerCancellationReceipt,
    StorageSessionControllerResetReceipt,
    StorageSessionControllerResetRequest,
    StoragedUserStartedReceipt,
    StoragedUserStartedRequest,
};

use crate::native_activity_manager_runtime::process::{
    ProcessStartSpec, ProcessStorageProfile, ProcessStorageSource,
};
use crate::native_package_installer::{
    IncrementalPerUidReadTimeout, PackageInstallerResolvedInheritedLink,
    PackageInstallerStreamingStorage, PackageInstallerStreamingStorageFile,
    PackageInstallerStreamingStorageInputs, PackageInstallerStreamingStorageModeInputs,
    SessionInstallWork, StageLocation,
};
use crate::native_user_package_install_user_facts::{
    PackageInstallStorageFacts, PackageInstallStorageUserFacts, PackageInstallUserFactsSnapshot,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, CStr, CString};
use std::fmt;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicPtr, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

const VOLD_ERROR_CAPACITY: usize = 512;
const APPLICATION_BIND_SELINUX_LABEL_CAPACITY: usize = 256;
const STORAGE_FLAGS_MASK: i32 = STORAGE_FLAG_DE | STORAGE_FLAG_CE;

#[repr(C)]
#[derive(Clone, Copy)]
struct NativeApplicationBindPathMetadata {
    device: u64,
    inode: u64,
    uid: u32,
    gid: u32,
    mode: u32,
    selinux_label: [c_char; APPLICATION_BIND_SELINUX_LABEL_CAPACITY],
}

impl Default for NativeApplicationBindPathMetadata {
    fn default() -> Self {
        Self {
            device: 0,
            inode: 0,
            uid: 0,
            gid: 0,
            mode: 0,
            selinux_label: [0; APPLICATION_BIND_SELINUX_LABEL_CAPACITY],
        }
    }
}

extern "C" {
    fn native_storage_verify_application_bind_app_data_paths(
        credential_protected_path: *const c_char,
        device_protected_path: *const c_char,
        expected_uid: u32,
        expected_ce_inode: u64,
        verify_credential_protected: i32,
        credential_protected_metadata: *mut NativeApplicationBindPathMetadata,
        device_protected_metadata: *mut NativeApplicationBindPathMetadata,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_verify_application_data_volume_root(
        data_root: *const c_char,
        device: *mut u64,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_ensure_app_dirs_created(
        user_id: u32,
        package_name: *const c_char,
        app_uid: u32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_remount_app_storage_dirs(
        uid: u32,
        pid: i32,
        package_names: *const *const c_char,
        package_count: usize,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_probe_stage_directory(
        stage_directory: *const c_char,
        device: *mut u64,
        inode: *mut u64,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_open_stage_file(
        stage_directory: *const c_char,
        expected_device: u64,
        expected_inode: u64,
        name: *const c_char,
        mode: u32,
        file_fd: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_copy_stage_file(
        stage_fd: i32,
        incoming_fd: i32,
        offset_bytes: i64,
        length_bytes: i64,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_supports_checkpoint(
        supported: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_ping(error: *mut c_char, error_size: usize) -> i32;
    fn native_storage_needs_checkpoint(
        needed: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_start_checkpoint(retries: i32, error: *mut c_char, error_size: usize) -> i32;
    fn native_storage_commit_checkpoint(error: *mut c_char, error_size: usize) -> i32;
    fn native_storage_abort_checkpoint(
        message: *const c_char,
        retry: i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
}

pub const MOUNT_EXTERNAL_NONE: i32 = 0;
pub const MOUNT_EXTERNAL_DEFAULT: i32 = 1;
pub const MOUNT_EXTERNAL_INSTALLER: i32 = 2;
pub const MOUNT_EXTERNAL_PASS_THROUGH: i32 = 3;
pub const MOUNT_EXTERNAL_ANDROID_WRITABLE: i32 = 4;

const PER_USER_RANGE: u32 = 100_000;
const FIRST_APPLICATION_APP_ID: u32 = 10_000;
const LAST_APPLICATION_APP_ID: u32 = 19_999;
const FIRST_SDK_SANDBOX_APP_ID: u32 = 20_000;
const LAST_SDK_SANDBOX_APP_ID: u32 = 29_999;
const SYSTEM_APPLICATION_PACKAGE_NAME: &str = "android";
const SYSTEM_APPLICATION_UID: u32 = 1_000;
const SYSTEM_APPLICATION_USER_ID: u32 = 0;
static NEXT_APPLICATION_BIND_VERIFICATION_NONCE: AtomicU64 = AtomicU64::new(1);

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn user_id(uid: u32) -> u32 {
    uid / PER_USER_RANGE
}

fn app_id(uid: u32) -> u32 {
    uid % PER_USER_RANGE
}

fn is_application_uid(uid: u32) -> bool {
    (FIRST_APPLICATION_APP_ID..=LAST_APPLICATION_APP_ID).contains(&app_id(uid))
}

fn is_sdk_sandbox_uid(uid: u32) -> bool {
    (FIRST_SDK_SANDBOX_APP_ID..=LAST_SDK_SANDBOX_APP_ID).contains(&app_id(uid))
}

fn valid_package_path_token(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && !value.contains('/')
        && !value.contains('\\')
        && !value.contains('\0')
}

fn valid_private_volume_uuid(volume_uuid: Option<&str>) -> bool {
    volume_uuid.map_or(true, |uuid| {
        !uuid.is_empty() && !uuid.contains('/') && !uuid.contains('\\') && !uuid.contains('\0')
    })
}

fn canonical_absolute_path(value: &str) -> bool {
    if value.is_empty() || value.contains('\0') {
        return false;
    }
    let mut components = Path::new(value).components();
    matches!(components.next(), Some(Component::RootDir))
        && components.all(|component| matches!(component, Component::Normal(_)))
}

fn resolved_package_data_path(
    storage_root: &str,
    user_id: u32,
    package_name: &str,
) -> Result<String, ProcessStorageError> {
    if !canonical_absolute_path(storage_root) || !valid_package_path_token(package_name) {
        return Err(ProcessStorageError::InvalidInput(
            "invalid Environment app-data root or package".to_owned(),
        ));
    }
    let path = Path::new(storage_root)
        .join(user_id.to_string())
        .join(package_name);
    let path = path.to_str().ok_or_else(|| {
        ProcessStorageError::InvalidInput("Environment app-data path is not valid UTF-8".to_owned())
    })?;
    if !canonical_absolute_path(path) {
        return Err(ProcessStorageError::InvalidInput(
            "Environment produced a non-canonical app-data path".to_owned(),
        ));
    }
    Ok(path.to_owned())
}

fn verify_application_data_volume_mount(
    mount: &ApplicationDataPrivateVolumeMount,
) -> Result<VerifiedApplicationDataVolumePaths, ProcessStorageError> {
    if !valid_private_volume_uuid(mount.volume_uuid.as_deref())
        || !canonical_absolute_path(&mount.data_root)
        || Path::new(&mount.data_root).parent().is_none()
    {
        return Err(ProcessStorageError::InvalidInput(
            "invalid Environment private-volume data root".to_owned(),
        ));
    }
    let data_root = CString::new(mount.data_root.as_str()).map_err(|_| {
        ProcessStorageError::InvalidInput(
            "Environment private-volume data root contains NUL".to_owned(),
        )
    })?;
    let mut device = 0;
    let mut error = [0 as c_char; VOLD_ERROR_CAPACITY];
    let status = unsafe {
        native_storage_verify_application_data_volume_root(
            data_root.as_ptr(),
            &mut device,
            error.as_mut_ptr(),
            error.len(),
        )
    };
    if status != 0 {
        return Err(ProcessStorageError::PathVerification(
            vold_error(status, &error).to_string(),
        ));
    }
    if device == 0 {
        return Err(ProcessStorageError::PathVerification(
            "Environment private-volume root has no filesystem identity".to_owned(),
        ));
    }
    let credential_protected_root = PathBuf::from(&mount.data_root).join("user");
    let device_protected_root = PathBuf::from(&mount.data_root).join("user_de");
    let credential_protected_root = credential_protected_root
        .to_str()
        .filter(|path| canonical_absolute_path(path))
        .ok_or_else(|| {
            ProcessStorageError::InvalidInput(
                "Environment CE private-volume root is invalid".to_owned(),
            )
        })?
        .to_owned();
    let device_protected_root = device_protected_root
        .to_str()
        .filter(|path| canonical_absolute_path(path))
        .ok_or_else(|| {
            ProcessStorageError::InvalidInput(
                "Environment DE private-volume root is invalid".to_owned(),
            )
        })?
        .to_owned();
    Ok(VerifiedApplicationDataVolumePaths {
        data_root: mount.data_root.clone(),
        credential_protected_root,
        device_protected_root,
        device,
    })
}

fn validate_application_bind_path_request(
    request: &ApplicationBindAppDataPathVerificationRequest,
) -> Result<(), ProcessStorageError> {
    if !valid_package_path_token(&request.package_name)
        || !valid_private_volume_uuid(request.volume_uuid.as_deref())
        || request.package_uid > i32::MAX as u32
        || user_id(request.package_uid) != request.user_id
        || !canonical_absolute_path(&request.credential_protected_data_dir)
        || !canonical_absolute_path(&request.device_protected_data_dir)
        || Path::new(&request.credential_protected_data_dir)
            .file_name()
            .and_then(|name| name.to_str())
            != Some(request.package_name.as_str())
        || Path::new(&request.device_protected_data_dir)
            .file_name()
            .and_then(|name| name.to_str())
            != Some(request.package_name.as_str())
        || request.credential_protected_data_dir == request.device_protected_data_dir
    {
        return Err(ProcessStorageError::InvalidInput(
            "invalid application app-data path verification identity".to_owned(),
        ));
    }
    Ok(())
}

fn application_bind_path_metadata(
    metadata: NativeApplicationBindPathMetadata,
) -> Result<ApplicationBindAppDataPathMetadata, ProcessStorageError> {
    if metadata.device == 0
        || metadata.inode == 0
        || metadata.uid == 0
        || metadata.gid == 0
        || metadata.mode & 0o700 != 0o700
        || metadata.mode & 0o022 != 0
    {
        return Err(ProcessStorageError::PathVerification(
            "native app-data verifier returned invalid directory metadata".to_owned(),
        ));
    }
    // SAFETY: the bridge zero-initializes the fixed buffer and rejects labels which would fill it.
    let selinux_label = unsafe { CStr::from_ptr(metadata.selinux_label.as_ptr()) }
        .to_str()
        .map_err(|_| {
            ProcessStorageError::PathVerification(
                "native app-data verifier returned non-UTF-8 SELinux label".to_owned(),
            )
        })?
        .to_owned();
    if !selinux_label.starts_with("u:object_r:") || !selinux_label.contains(":s0") {
        return Err(ProcessStorageError::PathVerification(
            "native app-data verifier returned an invalid SELinux label".to_owned(),
        ));
    }
    Ok(ApplicationBindAppDataPathMetadata {
        device: metadata.device,
        inode: metadata.inode,
        uid: metadata.uid,
        gid: metadata.gid,
        mode: metadata.mode,
        selinux_label,
    })
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AppOpMode {
    Allowed,
    Ignored,
    Errored,
    Foreground,
    #[default]
    Default,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageProcessStorageFacts {
    pub package_name: String,
    pub uid: u32,
    pub installed: bool,
    pub instant_app: bool,
    pub signed_with_platform_key: bool,
    pub no_app_data_storage: bool,
    pub volume_uuid: Option<String>,
    pub ce_data_inode: u64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UidProcessStorageFacts {
    /// Full Android UID. All installed entries below must have this UID.
    pub uid: u32,
    pub packages: BTreeMap<String, PackageProcessStorageFacts>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PackageAppOpsFacts {
    pub request_install_packages: AppOpMode,
    pub manage_external_storage: AppOpMode,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageAppOp {
    RequestInstallPackages,
    ManageExternalStorage,
    LegacyStorage,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProviderAppIds {
    pub media_store: Option<u32>,
    pub downloads: Option<u32>,
    pub external_storage_documents: Option<u32>,
}

pub(crate) enum StorageProviderKind { Media, Downloads, ExternalStorage }

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct UserProcessStorageFacts {
    /// True only after the emulated-volume FUSE session is mounted and any API-28-or-earlier OBB
    /// migration has completed.
    pub fuse_mounted: bool,
    /// Device-encrypted user storage has completed UserDataPreparer/installd preparation.
    pub de_storage_prepared: bool,
    pub ce_storage_prepared: bool,
    /// Storage/vold-owned key state from the latest complete `getUnlockedUsers` replay. `None`
    /// invalidates Package-install reads across vold death/reconnect.
    pub key_unlocked: Option<bool>,
    /// UserManager's live lifecycle projection. `None` means the narrow User source has not
    /// supplied this user and Package install must fail closed instead of assuming stopped or
    /// locked.
    pub install_lifecycle: Option<InstallUserLifecycleFacts>,
}

/// UserDataPreparer/vold completion for one exact user and private volume.
///
/// This remains volume-scoped because API-34 prepares internal storage first and each adopted
/// private volume independently. A successful internal preparation must never make a remounted
/// adopted volume ready.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserVolumeStoragePreparationFacts {
    pub user_id: u32,
    pub volume_uuid: Option<String>,
    pub de_prepared: bool,
    pub ce_prepared: bool,
}

/// UserDataPreparer entry point represented by Storage's narrow completion seam.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StorageUserDataPreparerBatchOperation {
    Prepare {
        user_id: i32,
        requested_storage_flags: i32,
    },
    Destroy {
        user_id: i32,
        requested_storage_flags: i32,
    },
    Reconcile {
        volume_uuid: Option<String>,
    },
}

/// Whether UserDataPreparer reached the end of its synchronous volume loop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageUserDataPreparerBatchStatus {
    Complete,
    Aborted,
}

/// One DE/CE delta from UserDataPreparer's completed owner-side effect sequence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageUserStorageFlagOutcome {
    Unchanged,
    Prepared,
    Invalidated,
}

/// One user/private-volume delta in a UserDataPreparer completion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StorageUserVolumeBatchResult {
    pub user_id: i32,
    pub volume_uuid: Option<String>,
    pub de: StorageUserStorageFlagOutcome,
    pub ce: StorageUserStorageFlagOutcome,
}

/// Storage's projection of the actual per-volume UserDataPreparer effects.
/// Existing AppData/Account readers consume only their specific user and volume; completing
/// one operation never publishes a complete user/volume matrix or a new readiness phase.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StorageUserDataPreparerBatchCompletion {
    pub operation: StorageUserDataPreparerBatchOperation,
    pub status: StorageUserDataPreparerBatchStatus,
    pub volumes: Vec<StorageUserVolumeBatchResult>,
}

/// D05/Environment-resolved paths passed to Storage's native filesystem verifier.
///
/// The resolver remains authoritative for volume layout. Storage neither synthesizes a data root
/// nor accepts an unverified path directly into its live process-bind snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationBindAppDataPathVerificationRequest {
    pub volume_uuid: Option<String>,
    pub package_name: String,
    pub user_id: u32,
    /// Full package UID for this user, not an appId or an isolated process UID.
    pub package_uid: u32,
    /// Package's persisted CE inode returned by installd. It is zero for a fresh install while CE
    /// is locked and no CE directory exists yet; that path remains structurally resolved but
    /// unavailable until unlock/preparation.
    pub ce_data_inode: u64,
    pub credential_encrypted_storage_unlocked: bool,
    pub credential_protected_data_dir: String,
    pub device_protected_data_dir: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationBindAppDataPathMetadata {
    pub device: u64,
    pub inode: u64,
    pub uid: u32,
    pub gid: u32,
    pub mode: u32,
    pub selinux_label: String,
}

/// Unforgeable outside this crate: only Storage's native verifier can construct the receipt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedApplicationBindAppDataPathReceipt {
    volume_uuid: Option<String>,
    package_name: String,
    user_id: u32,
    package_uid: u32,
    credential_protected_data_dir: String,
    device_protected_data_dir: String,
    ce_data_inode: u64,
    credential_protected_metadata: Option<ApplicationBindAppDataPathMetadata>,
    device_protected_metadata: ApplicationBindAppDataPathMetadata,
    verification_nonce: u64,
    resolution_storage_generation: u64,
    storage_generation: u64,
}

impl VerifiedApplicationBindAppDataPathReceipt {
    pub fn volume_uuid(&self) -> Option<&str> {
        self.volume_uuid.as_deref()
    }

    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    pub fn package_uid(&self) -> u32 {
        self.package_uid
    }

    pub fn credential_protected_data_dir(&self) -> &str {
        &self.credential_protected_data_dir
    }

    pub fn device_protected_data_dir(&self) -> &str {
        &self.device_protected_data_dir
    }

    pub fn credential_protected_metadata(&self) -> Option<&ApplicationBindAppDataPathMetadata> {
        self.credential_protected_metadata.as_ref()
    }

    pub fn device_protected_metadata(&self) -> &ApplicationBindAppDataPathMetadata {
        &self.device_protected_metadata
    }

    pub fn storage_generation(&self) -> u64 {
        self.storage_generation
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NativeApplicationBindAppDataPathVerifier;

impl NativeApplicationBindAppDataPathVerifier {
    /// Always verifies DE through an O_NOFOLLOW descriptor. Unlocked CE receives the same live
    /// inode/ownership/mode/label check; locked CE retains Package's persisted inode when one
    /// exists and otherwise remains explicitly unavailable, structurally bound to the current
    /// Environment root/generation.
    pub fn verify(
        &self,
        request: &ApplicationBindAppDataPathVerificationRequest,
    ) -> Result<VerifiedApplicationBindAppDataPathReceipt, ProcessStorageError> {
        validate_application_bind_path_request(request)?;
        let credential_protected_path =
            CString::new(request.credential_protected_data_dir.as_str()).map_err(|_| {
                ProcessStorageError::InvalidInput(
                    "credential-protected app-data path contains NUL".to_owned(),
                )
            })?;
        let device_protected_path = CString::new(request.device_protected_data_dir.as_str())
            .map_err(|_| {
                ProcessStorageError::InvalidInput(
                    "device-protected app-data path contains NUL".to_owned(),
                )
            })?;
        let mut credential_protected_metadata = NativeApplicationBindPathMetadata::default();
        let mut device_protected_metadata = NativeApplicationBindPathMetadata::default();
        let mut error = [0 as c_char; VOLD_ERROR_CAPACITY];
        let status = unsafe {
            native_storage_verify_application_bind_app_data_paths(
                credential_protected_path.as_ptr(),
                device_protected_path.as_ptr(),
                request.package_uid,
                request.ce_data_inode,
                i32::from(request.credential_encrypted_storage_unlocked),
                &mut credential_protected_metadata,
                &mut device_protected_metadata,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status != 0 {
            let error = vold_error(status, &error);
            return Err(ProcessStorageError::PathVerification(error.to_string()));
        }
        let credential_protected_metadata = request
            .credential_encrypted_storage_unlocked
            .then(|| application_bind_path_metadata(credential_protected_metadata))
            .transpose()?;
        let device_protected_metadata = application_bind_path_metadata(device_protected_metadata)?;
        if credential_protected_metadata
            .as_ref()
            .map_or(false, |metadata| {
                metadata.uid != request.package_uid
                    || metadata.gid != request.package_uid
                    || (request.ce_data_inode != 0 && metadata.inode != request.ce_data_inode)
            })
            || device_protected_metadata.uid != request.package_uid
            || device_protected_metadata.gid != request.package_uid
            || credential_protected_metadata
                .as_ref()
                .map_or(false, |metadata| {
                    metadata.selinux_label != device_protected_metadata.selinux_label
                })
        {
            return Err(ProcessStorageError::PathVerification(
                "native app-data receipt identity changed across verification".to_owned(),
            ));
        }
        let verification_nonce = NEXT_APPLICATION_BIND_VERIFICATION_NONCE
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |nonce| {
                nonce.checked_add(1)
            })
            .map_err(|_| ProcessStorageError::GenerationExhausted)?;
        Ok(VerifiedApplicationBindAppDataPathReceipt {
            volume_uuid: request.volume_uuid.clone(),
            package_name: request.package_name.clone(),
            user_id: request.user_id,
            package_uid: request.package_uid,
            ce_data_inode: request.ce_data_inode,
            credential_protected_data_dir: request.credential_protected_data_dir.clone(),
            device_protected_data_dir: request.device_protected_data_dir.clone(),
            credential_protected_metadata,
            device_protected_metadata,
            verification_nonce,
            resolution_storage_generation: 0,
            storage_generation: 0,
        })
    }
}

/// Package-owned values used only as an exact query key/default-storage selector. Storage does
/// not retain this request or infer Package policy from it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationBindStorageRequest {
    /// Exact nonzero Package snapshot generation that supplied every Package-owned selector
    /// below. Storage rejects a request until its Handler has consumed that same generation.
    pub package_generation: u64,
    pub package_name: String,
    pub user_id: u32,
    pub process_uid: u32,
    pub package_uid: u32,
    pub volume_uuid: Option<String>,
    pub default_to_device_protected_storage: bool,
    pub app_data_allowed: bool,
}

/// Storage-owned half of AMS's bindApplication projection from one immutable generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationBindStorageSnapshot {
    pub package_generation: u64,
    pub storage_generation: u64,
    pub package_name: String,
    pub user_id: u32,
    pub process_uid: u32,
    pub package_uid: u32,
    pub data_dir: String,
    pub credential_protected_data_dir: String,
    pub device_protected_data_dir: String,
    pub default_to_device_protected_storage: bool,
    pub app_data_allowed: bool,
    pub app_data_paths_verified: bool,
    pub credential_encrypted_storage_unlocked: bool,
    pub credential_protected_data_prepared: bool,
    pub device_protected_data_prepared: bool,
}

/// Owner-neutral Package input for API-34's framework-loaded system application join.
///
/// Integration maps one immutable Package `android`/user-zero projection into this carrier, then
/// independently revalidates that Package projection before installing it. Storage retains none
/// of these Package facts; it uses them only to bind its one current immutable snapshot to the
/// same identity and completed Package AppData preparation attempt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SystemApplicationStorageJoinRequest {
    pub package_generation: u64,
    pub package_name: String,
    pub uid: u32,
    pub user_id: u32,
    /// Package's `ApplicationInfo.dataDir`, checked against Storage's canonical selected root.
    pub package_data_dir: String,
    pub default_to_device_protected_storage: bool,
    pub app_data_allowed: bool,
    pub preparation_required: bool,
    pub preparation_generation: u64,
    pub device_protected_storage_requested: bool,
    /// Package's boot-plan fact only; Storage still relies on its own live key/preparation facts.
    pub credential_protected_storage_requested: bool,
    pub preparation_succeeded: bool,
}

/// Storage-owned half of `ActivityThread.installSystemApplicationInfo` for `android`/user zero.
///
/// All paths and readiness facts come from one immutable Storage generation.  It contains no
/// Package state beyond the input generation/identity echo needed for Integration's separate
/// Package currentness check.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SystemApplicationStorageProjection {
    pub package_generation: u64,
    pub storage_generation: u64,
    pub package_name: String,
    pub uid: u32,
    pub user_id: u32,
    pub data_dir: String,
    pub credential_protected_data_dir: String,
    pub device_protected_data_dir: String,
    pub default_to_device_protected_storage: bool,
    pub app_data_allowed: bool,
    pub app_data_paths_verified: bool,
    pub credential_encrypted_storage_unlocked: bool,
    pub credential_protected_data_prepared: bool,
    pub device_protected_data_prepared: bool,
}

/// StorageManager/vold-mounted private-volume identity used to bind a UUID to filesystem
/// receipts. `device` is the live root filesystem `st_dev`, captured by the volume owner.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationBindPrivateVolumeFacts {
    pub volume_uuid: Option<String>,
    pub device: u64,
}

/// One mounted private-volume data root from API-34 Environment/VolumeInfo.
///
/// Internal storage uses Environment's boot-stable `ANDROID_DATA`; adoptable storage supplies the
/// mounted private `VolumeInfo.path`. API-34 Environment uses these CE/DE layouts for native FBE,
/// emulated FBE and legacy encryption alike; key/preparation facts determine accessibility.
/// Consumers never supply CE/DE package paths.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationDataPrivateVolumeMount {
    pub volume_uuid: Option<String>,
    pub data_root: String,
}

impl ApplicationDataPrivateVolumeMount {
    pub fn internal_from_environment() -> Result<Self, ProcessStorageError> {
        let data_root = std::env::var("ANDROID_DATA")
            .map_err(|_| ProcessStorageError::DependencyNotReady("Environment ANDROID_DATA"))?;
        if data_root.is_empty() {
            return Err(ProcessStorageError::InvalidInput(
                "Environment ANDROID_DATA is empty".to_owned(),
            ));
        }
        Ok(Self {
            volume_uuid: None,
            data_root,
        })
    }
}

/// One generation-bound, ordered mounted-writable private-volume projection.
///
/// This is a locked read of Storage's one live `VolumeInfo` registry in original ArrayMap order.
/// The version tracks private-volume changes/reset, not unrelated AppData snapshot mutations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StorageMountedWritablePrivateVolumeProjection {
    storage_generation: u64,
    mounts: Vec<ApplicationDataPrivateVolumeMount>,
}

/// StorageManager's live internal-volume facts needed by AccountManagerService to open one
/// user's DE database and, when unlocked, attach its CE database.
///
/// Account continues to own the database names, schema and recovery order.  This projection only
/// carries Environment's descriptor-verified `/data` root together with the UserDataPreparer and
/// vold key facts from one immutable Storage generation; Integration must not reconstruct those
/// facts from filesystem existence or a literal path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountDatabaseStorageProjection {
    storage_generation: u64,
    user_id: u32,
    android_data_root: String,
    key_unlocked: bool,
}

impl AccountDatabaseStorageProjection {
    pub fn storage_generation(&self) -> u64 {
        self.storage_generation
    }

    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    pub fn android_data_root(&self) -> &str {
        &self.android_data_root
    }

    pub fn key_unlocked(&self) -> bool {
        self.key_unlocked
    }
}

impl StorageMountedWritablePrivateVolumeProjection {
    /// Returns the private-volume registry version that supplied every ordered mount.
    pub fn storage_generation(&self) -> u64 {
        self.storage_generation
    }

    /// Returns the live mounted-writable private volumes in original ArrayMap order.
    pub fn mounts(&self) -> &[ApplicationDataPrivateVolumeMount] {
        &self.mounts
    }
}

/// Direct local view of the existing VolumeInfo owner. This is not a second volume store.
pub(crate) trait StorageVolumeQuery: Send + Sync {
    fn mounted_private_volumes(&self) -> Result<StorageMountedWritablePrivateVolumeProjection, ProcessStorageError>;
}

type StorageVolumeQuerySource = Arc<Mutex<Option<Arc<dyn StorageVolumeQuery>>>>;

#[derive(Clone, Debug, Eq, PartialEq)]
struct VerifiedApplicationDataVolumePaths {
    data_root: String,
    credential_protected_root: String,
    device_protected_root: String,
    device: u64,
}

/// Package identity/inode inputs used to resolve one app's paths. The resolver obtains user-key,
/// volume root and generation facts directly from Storage's immutable snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationDataPathResolutionRequest {
    /// Exact Package generation that supplied the UID, volume and persisted CE inode.
    pub package_generation: u64,
    pub volume_uuid: Option<String>,
    pub package_name: String,
    pub user_id: u32,
    pub package_uid: u32,
    pub ce_data_inode: u64,
}

/// UserManager-owned facts consumed by AppDataHelper's post-commit selection. Storage retains
/// only this narrow projection; it does not copy User records or lifecycle state machines.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InstallUserLifecycleFacts {
    pub running: bool,
    pub unlocking_or_unlocked: bool,
    /// Echo of Storage's key fact in User's combined snapshot. Storage validates this during the
    /// generation-checked return edge but never treats it as a User-owned update.
    pub key_unlocked: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessStorageConfig {
    /// Boot-stable `persist.zygote.app_data_isolation` value.
    pub app_data_isolation_enabled: bool,
    /// Boot-stable `persist.sys.vold_app_data_isolation_enabled` value.
    pub vold_app_data_isolation_enabled: bool,
    /// SystemConfig's boot-stable app-data-isolation allowlist.
    pub app_data_isolation_allowlist: BTreeSet<String>,
}

impl Default for ProcessStorageConfig {
    fn default() -> Self {
        Self {
            app_data_isolation_enabled: true,
            vold_app_data_isolation_enabled: false,
            app_data_isolation_allowlist: BTreeSet::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProjectionReadiness {
    pub package: bool,
    pub app_ops: bool,
    pub providers: bool,
    pub users: bool,
    pub vold: bool,
    /// True after Storage has reconstructed the complete persisted session-to-stage map.
    pub package_installer_stages: bool,
    /// True after StorageManager has published the complete mounted-writable private-volume set.
    pub private_volumes: bool,
    /// True after UserManager has published lifecycle facts for the complete known-user set.
    pub install_users: bool,
    /// True after Storage/vold has published the complete unlocked-user set.
    pub storage_keys: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct PackageInstallerStageFacts {
    user_id: i32,
    stage: StageLocation,
    install_flags: i32,
    directory_identity: Option<(u64, u64)>,
    prepared_mode: Option<PackageInstallerPreparedMode>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum PackageInstallerPreparedMode {
    Regular,
    Incremental {
        package_name: Option<String>,
        inherited_code_parent: Option<String>,
        inherited_directory_identity: Option<(u64, u64)>,
    },
}

#[derive(Clone, Debug)]
struct ProcessStorageSnapshot {
    generation: u64,
    package_generation: u64,
    readiness: ProjectionReadiness,
    config: ProcessStorageConfig,
    providers: ProviderAppIds,
    media_store_authority_process_name: Option<String>,
    packages: Arc<PackageStorageIndex>,
    uid_app_ops: BTreeMap<u32, PackageAppOpsFacts>,
    app_ops: BTreeMap<(u32, String), PackageAppOpsFacts>,
    legacy_storage_uids: BTreeSet<u32>,
    // Original StorageManagerService.mCeStoragePreparedUsers, independent of known-user rows.
    ce_storage_prepared_users: BTreeSet<u32>,
    users: BTreeMap<u32, UserProcessStorageFacts>,
    user_volume_preparation: BTreeMap<(u32, Option<String>), UserVolumeStoragePreparationFacts>,
    application_bind_private_volume_devices: BTreeMap<Option<String>, u64>,
    application_data_volume_paths: BTreeMap<Option<String>, VerifiedApplicationDataVolumePaths>,
    application_bind_app_data: BTreeMap<(u32, String), VerifiedApplicationBindAppDataPathReceipt>,
    last_application_bind_verification_nonce: u64,
    // This is the sole ordering index for the mounted-private-volume lookup projections below.
    // It is populated directly from the existing IVold/VolumeInfo lifecycle and is intentionally
    // separate from the BTree lookup indexes, whose ordering is not observable volume order.
    mounted_writable_private_volume_order: Vec<Option<String>>,
    mounted_writable_private_volumes: BTreeSet<Option<String>>,
    package_installer_stages: BTreeMap<i32, PackageInstallerStageFacts>,
}

/// A Package generation keeps one copy of each row. Storage lookups by name only
/// need its UID. Publications that change other Storage state share this index.
#[derive(Clone, Debug, Default)]
struct PackageStorageIndex {
    by_uid: BTreeMap<u32, UidProcessStorageFacts>,
    uid_by_user_and_name: BTreeMap<u32, BTreeMap<String, u32>>,
}

impl PackageStorageIndex {
    fn package(&self, user: u32, name: &str) -> Option<&PackageProcessStorageFacts> {
        let uid = self.uid_by_user_and_name.get(&user)?.get(name)?;
        self.by_uid.get(uid)?.packages.get(name)
    }

    fn remove_package(&mut self, uid: u32, name: &str) -> bool {
        if let Some(names) = self.uid_by_user_and_name.get_mut(&user_id(uid)) {
            names.remove(name);
        }
        if let Some(facts) = self.by_uid.get_mut(&uid) {
            facts.packages.remove(name);
            if !facts.packages.is_empty() {
                return false;
            }
        }
        self.by_uid.remove(&uid);
        true
    }

    fn remove_user(&mut self, user: u32) {
        self.uid_by_user_and_name.remove(&user);
        self.by_uid.retain(|uid, _| user_id(*uid) != user);
    }
}

impl ProcessStorageSnapshot {
    fn new(config: ProcessStorageConfig) -> Self {
        Self {
            generation: 0,
            package_generation: 0,
            readiness: ProjectionReadiness::default(),
            config,
            providers: ProviderAppIds::default(),
            media_store_authority_process_name: None,
            packages: Arc::default(),
            uid_app_ops: BTreeMap::new(),
            app_ops: BTreeMap::new(),
            legacy_storage_uids: BTreeSet::new(),
            ce_storage_prepared_users: BTreeSet::new(),
            users: BTreeMap::new(),
            user_volume_preparation: BTreeMap::new(),
            application_bind_private_volume_devices: BTreeMap::new(),
            application_data_volume_paths: BTreeMap::new(),
            application_bind_app_data: BTreeMap::new(),
            last_application_bind_verification_nonce: 0,
            mounted_writable_private_volume_order: Vec::new(),
            mounted_writable_private_volumes: BTreeSet::new(),
            package_installer_stages: BTreeMap::new(),
        }
    }

    fn require_isolation_base_ready(&self) -> Result<(), ProcessStorageError> {
        if !self.readiness.package {
            return Err(ProcessStorageError::DependencyNotReady("PackageManager"));
        }
        if !self.readiness.providers {
            return Err(ProcessStorageError::DependencyNotReady(
                "storage provider identities",
            ));
        }
        Ok(())
    }

    fn app_data_info(
        &self,
        user: u32,
        package_name: &str,
    ) -> Result<AppDataInfo, ProcessStorageError> {
        let package = self
            .packages
            .package(user, package_name)
            .filter(|package| package.installed)
            .ok_or_else(|| ProcessStorageError::UnknownPackage {
                user_id: user,
                package_name: package_name.to_owned(),
            })?;
        if package.ce_data_inode == 0 {
            return Err(ProcessStorageError::CeDataInodeUnavailable {
                user_id: user,
                package_name: package_name.to_owned(),
            });
        }
        Ok(AppDataInfo {
            package_name: package.package_name.clone(),
            volume_uuid: package.volume_uuid.clone(),
            ce_data_inode: package.ce_data_inode,
            uid: package.uid,
        })
    }

    fn isolation_profile(
        &self,
        request: &ProcessIsolationRequest,
    ) -> Result<ProcessIsolationProfile, ProcessStorageError> {
        self.require_isolation_base_ready()?;
        if user_id(request.start_uid) != request.user_id
            || user_id(request.package_uid) != request.user_id
        {
            return Err(ProcessStorageError::InvalidInput(
                "isolation UID belongs to a different Android user".to_owned(),
            ));
        }
        if request.isolated && request.sdk_sandbox {
            return Err(ProcessStorageError::InvalidInput(
                "SDK sandbox cannot also be an isolated process".to_owned(),
            ));
        }
        if !(MOUNT_EXTERNAL_NONE..=MOUNT_EXTERNAL_ANDROID_WRITABLE)
            .contains(&request.mount_external)
        {
            return Err(ProcessStorageError::InvalidInput(format!(
                "invalid external-storage mount mode {}",
                request.mount_external
            )));
        }

        let target_packages = if request.sdk_sandbox {
            vec![request.sdk_sandbox_client_package.clone().ok_or_else(|| {
                ProcessStorageError::InvalidInput(
                    "SDK sandbox client package is missing".to_owned(),
                )
            })?]
        } else {
            let uid_facts = self
                .packages.by_uid
                .get(&request.package_uid)
                .ok_or_else(|| ProcessStorageError::IncompletePackageFacts {
                    uid: request.package_uid,
                    package_name: request.package_name.clone(),
                })?;
            if !uid_facts.packages.contains_key(&request.package_name) {
                return Err(ProcessStorageError::IncompletePackageFacts {
                    uid: request.package_uid,
                    package_name: request.package_name.clone(),
                });
            }
            uid_facts
                .packages
                .values()
                .filter(|package| package.installed)
                .map(|package| package.package_name.clone())
                .collect()
        };

        let mut package_data = Vec::with_capacity(target_packages.len());
        for package_name in &target_packages {
            package_data.push(self.app_data_info(request.user_id, package_name)?);
        }

        let target_package_set: BTreeSet<_> = target_packages.iter().cloned().collect();
        let mut allowlisted_data = Vec::new();
        for package_name in self
            .config
            .app_data_isolation_allowlist
            .difference(&target_package_set)
        {
            // SystemConfig can retain a package absent from this product/user. AOSP warns and
            // skips that entry; a present package with inode zero is not safe to bind by name.
            match self.app_data_info(request.user_id, package_name) {
                Ok(info) => allowlisted_data.push(info),
                Err(ProcessStorageError::UnknownPackage { .. }) => {}
                Err(error) => return Err(error),
            }
        }

        let eligible_identity = is_application_uid(request.start_uid)
            || request.isolated
            || request.sdk_sandbox
            || is_sdk_sandbox_uid(request.start_uid);
        let mut bind_mount_app_data_dirs = self.config.app_data_isolation_enabled
            && eligible_identity
            && request.app_data_directory_isolation_enabled;

        if !request.sdk_sandbox {
            let package = self
                .packages
                .package(request.user_id, &request.package_name)
                .filter(|package| package.installed)
                .ok_or_else(|| ProcessStorageError::UnknownPackage {
                    user_id: request.user_id,
                    package_name: request.package_name.clone(),
                })?;
            if package.no_app_data_storage {
                bind_mount_app_data_dirs = false;
                package_data.clear();
                allowlisted_data.clear();
            }
        }

        let external_service = self.providers.media_store == Some(app_id(request.start_uid));
        let special_mount = matches!(
            request.mount_external,
            MOUNT_EXTERNAL_NONE
                | MOUNT_EXTERNAL_INSTALLER
                | MOUNT_EXTERNAL_PASS_THROUGH
                | MOUNT_EXTERNAL_ANDROID_WRITABLE
        );
        let needs_storage_dirs = self.config.vold_app_data_isolation_enabled
            && is_application_uid(request.start_uid)
            && !external_service
            && !special_mount;
        let (mut bind_mount_app_storage_dirs, mut bind_mount_pending) = if needs_storage_dirs {
            if !self.readiness.users {
                return Err(ProcessStorageError::DependencyNotReady("UserManager"));
            }
            if !self.readiness.vold {
                return Err(ProcessStorageError::DependencyNotReady("vold/FUSE"));
            }
            let user = self.users.get(&request.user_id).ok_or(
                ProcessStorageError::IncompleteUserFacts {
                    user_id: request.user_id,
                },
            )?;
            (user.fuse_mounted, !user.fuse_mounted)
        } else {
            (false, false)
        };

        // Isolated processes must not regain package data through a shared package UID.
        if request.isolated {
            package_data.clear();
            allowlisted_data.clear();
        }
        // WebView/app-zygote children inherit their parent's already-specialized mount namespace.
        if request.preisolated_parent {
            bind_mount_app_data_dirs = false;
            bind_mount_app_storage_dirs = false;
            bind_mount_pending = false;
        }

        let prepare_storage_dirs = if bind_mount_app_storage_dirs {
            package_data
                .iter()
                .map(|info| StorageAppDir {
                    package_name: info.package_name.clone(),
                    app_uid: info.uid,
                })
                .collect()
        } else {
            Vec::new()
        };

        Ok(ProcessIsolationProfile {
            generation: self.generation,
            package_data,
            allowlisted_data,
            bind_mount_app_data_dirs,
            bind_mount_app_storage_dirs,
            bind_mount_pending,
            prepare_storage_dirs,
        })
    }

    fn application_bind_storage_snapshot(
        &self,
        request: &ApplicationBindStorageRequest,
    ) -> Result<ApplicationBindStorageSnapshot, ProcessStorageError> {
        if request.package_generation == 0
            || !valid_package_path_token(&request.package_name)
            || !valid_private_volume_uuid(request.volume_uuid.as_deref())
            || request.process_uid > i32::MAX as u32
            || request.package_uid > i32::MAX as u32
            || user_id(request.process_uid) != request.user_id
            || user_id(request.package_uid) != request.user_id
        {
            return Err(ProcessStorageError::InvalidInput(
                "invalid application-bind Storage request identity".to_owned(),
            ));
        }
        if !self.readiness.package {
            return Err(ProcessStorageError::DependencyNotReady("PackageManager"));
        }
        if self.package_generation != request.package_generation {
            return Err(ProcessStorageError::StalePackageGeneration {
                expected: request.package_generation,
                actual: self.package_generation,
            });
        }
        let package = self
            .packages
            .package(request.user_id, &request.package_name)
            .filter(|package| package.installed)
            .ok_or_else(|| ProcessStorageError::UnknownPackage {
                user_id: request.user_id,
                package_name: request.package_name.clone(),
            })?;
        if package.uid != request.package_uid
            || package.volume_uuid != request.volume_uuid
            || request.app_data_allowed && package.no_app_data_storage
        {
            return Err(ProcessStorageError::IncompletePackageFacts {
                uid: request.package_uid,
                package_name: request.package_name.clone(),
            });
        }
        if !self.readiness.users {
            return Err(ProcessStorageError::DependencyNotReady(
                "UserManager/storage user recovery",
            ));
        }
        if !self.readiness.storage_keys {
            return Err(ProcessStorageError::DependencyNotReady(
                "Storage/vold unlocked-user facts",
            ));
        }
        let user =
            self.users
                .get(&request.user_id)
                .ok_or(ProcessStorageError::IncompleteUserFacts {
                    user_id: request.user_id,
                })?;
        let ce_unlocked = user
            .key_unlocked
            .ok_or(ProcessStorageError::IncompleteUserFacts {
                user_id: request.user_id,
            })?;
        if !request.app_data_allowed {
            return Ok(ApplicationBindStorageSnapshot {
                package_generation: request.package_generation,
                storage_generation: self.generation,
                package_name: request.package_name.clone(),
                user_id: request.user_id,
                process_uid: request.process_uid,
                package_uid: request.package_uid,
                data_dir: String::new(),
                credential_protected_data_dir: String::new(),
                device_protected_data_dir: String::new(),
                default_to_device_protected_storage: request.default_to_device_protected_storage,
                app_data_allowed: false,
                app_data_paths_verified: false,
                credential_encrypted_storage_unlocked: ce_unlocked,
                credential_protected_data_prepared: false,
                device_protected_data_prepared: false,
            });
        }
        if !self.readiness.private_volumes {
            return Err(ProcessStorageError::DependencyNotReady(
                "StorageManager private volumes",
            ));
        }
        if !self
            .mounted_writable_private_volumes
            .contains(&request.volume_uuid)
        {
            return Err(ProcessStorageError::VolumeUnavailable(
                request.volume_uuid.clone(),
            ));
        }
        if !self
            .application_bind_private_volume_devices
            .contains_key(&request.volume_uuid)
        {
            return Err(ProcessStorageError::DependencyNotReady(
                "StorageManager private-volume device identity",
            ));
        }
        if !self
            .application_data_volume_paths
            .contains_key(&request.volume_uuid)
        {
            return Err(ProcessStorageError::DependencyNotReady(
                "Environment private-volume paths",
            ));
        }
        let preparation = self
            .user_volume_preparation
            .get(&(request.user_id, request.volume_uuid.clone()))
            .ok_or(ProcessStorageError::DependencyNotReady(
                "UserDataPreparer private-volume facts",
            ))?;
        if !preparation.de_prepared {
            return Err(ProcessStorageError::DependencyNotReady(
                "device-encrypted user storage",
            ));
        }
        if ce_unlocked && !preparation.ce_prepared {
            return Err(ProcessStorageError::DependencyNotReady(
                "credential-encrypted user storage",
            ));
        }
        let receipt = self
            .application_bind_app_data
            .get(&(request.user_id, request.package_name.clone()))
            .ok_or_else(|| ProcessStorageError::AppDataPathReceiptUnavailable {
                user_id: request.user_id,
                package_name: request.package_name.clone(),
            })?;
        if receipt.package_uid != request.package_uid
            || receipt.volume_uuid != request.volume_uuid
            || receipt.user_id != request.user_id
            || receipt.package_name != request.package_name
            || receipt.ce_data_inode != package.ce_data_inode
        {
            return Err(ProcessStorageError::PathVerification(
                "application app-data receipt does not match current Package query".to_owned(),
            ));
        }
        if ce_unlocked && receipt.credential_protected_metadata.is_none() {
            return Err(ProcessStorageError::AppDataPathReceiptUnavailable {
                user_id: request.user_id,
                package_name: request.package_name.clone(),
            });
        }
        let data_dir = if request.default_to_device_protected_storage {
            receipt.device_protected_data_dir.clone()
        } else {
            receipt.credential_protected_data_dir.clone()
        };
        Ok(ApplicationBindStorageSnapshot {
            package_generation: request.package_generation,
            storage_generation: self.generation,
            package_name: request.package_name.clone(),
            user_id: request.user_id,
            process_uid: request.process_uid,
            package_uid: request.package_uid,
            data_dir,
            credential_protected_data_dir: receipt.credential_protected_data_dir.clone(),
            device_protected_data_dir: receipt.device_protected_data_dir.clone(),
            default_to_device_protected_storage: request.default_to_device_protected_storage,
            app_data_allowed: true,
            app_data_paths_verified: true,
            credential_encrypted_storage_unlocked: ce_unlocked,
            credential_protected_data_prepared: preparation.ce_prepared,
            device_protected_data_prepared: preparation.de_prepared,
        })
    }

    /// Produces Storage's typed half of the framework `android` system-application join from one
    /// immutable generation. The internal private volume is selected by its `None` UUID through
    /// the live Storage/Environment snapshot; this never synthesizes a `/data` path.
    fn system_application_storage_projection(
        &self,
        request: &SystemApplicationStorageJoinRequest,
    ) -> Result<SystemApplicationStorageProjection, ProcessStorageError> {
        validate_system_application_storage_join_request(request)?;
        let storage = self.application_bind_storage_snapshot(&ApplicationBindStorageRequest {
            package_generation: request.package_generation,
            package_name: request.package_name.clone(),
            user_id: request.user_id,
            process_uid: request.uid,
            package_uid: request.uid,
            // The framework package's system Application is on the boot-stable internal private
            // volume. The current canonical root and device identity still come from Storage's
            // mounted-volume snapshot, not this selector.
            volume_uuid: None,
            default_to_device_protected_storage: request.default_to_device_protected_storage,
            app_data_allowed: request.app_data_allowed,
        })?;
        if storage.package_generation != request.package_generation {
            return Err(ProcessStorageError::StalePackageGeneration {
                expected: request.package_generation,
                actual: storage.package_generation,
            });
        }
        if storage.storage_generation == 0 {
            return Err(ProcessStorageError::DependencyNotReady(
                "Storage system-application generation",
            ));
        }
        if storage.package_name != request.package_name
            || storage.user_id != request.user_id
            || storage.process_uid != request.uid
            || storage.package_uid != request.uid
            || storage.default_to_device_protected_storage
                != request.default_to_device_protected_storage
            || storage.app_data_allowed != request.app_data_allowed
        {
            return Err(ProcessStorageError::PathVerification(
                "system application Storage snapshot does not match its Package join input"
                    .to_owned(),
            ));
        }
        if storage.data_dir != request.package_data_dir {
            return Err(ProcessStorageError::PathVerification(
                "framework android Package dataDir disagrees with Storage's canonical path"
                    .to_owned(),
            ));
        }
        if !storage.app_data_paths_verified {
            return Err(ProcessStorageError::AppDataPathReceiptUnavailable {
                user_id: request.user_id,
                package_name: request.package_name.clone(),
            });
        }
        if !storage.device_protected_data_prepared {
            return Err(ProcessStorageError::DependencyNotReady(
                "device-encrypted user storage",
            ));
        }
        if storage.credential_encrypted_storage_unlocked
            && !storage.credential_protected_data_prepared
        {
            return Err(ProcessStorageError::DependencyNotReady(
                "credential-encrypted user storage",
            ));
        }
        Ok(SystemApplicationStorageProjection {
            package_generation: request.package_generation,
            storage_generation: storage.storage_generation,
            package_name: storage.package_name,
            uid: storage.package_uid,
            user_id: storage.user_id,
            data_dir: storage.data_dir,
            credential_protected_data_dir: storage.credential_protected_data_dir,
            device_protected_data_dir: storage.device_protected_data_dir,
            default_to_device_protected_storage: storage.default_to_device_protected_storage,
            app_data_allowed: storage.app_data_allowed,
            app_data_paths_verified: storage.app_data_paths_verified,
            credential_encrypted_storage_unlocked: storage.credential_encrypted_storage_unlocked,
            credential_protected_data_prepared: storage.credential_protected_data_prepared,
            device_protected_data_prepared: storage.device_protected_data_prepared,
        })
    }
}

fn recompute_de_storage_preparation(snapshot: &mut ProcessStorageSnapshot) {
    let aggregate: Vec<_> = snapshot
        .users
        .keys()
        .map(|user_id| {
            let de_prepared = !snapshot.mounted_writable_private_volumes.is_empty()
                && snapshot
                    .mounted_writable_private_volumes
                    .iter()
                    .all(|volume_uuid| {
                        snapshot
                            .user_volume_preparation
                            .get(&(*user_id, volume_uuid.clone()))
                            .map_or(false, |facts| facts.de_prepared)
                    });
            (*user_id, de_prepared)
        })
        .collect();
    for (user_id, de_prepared) in aggregate {
        if let Some(user) = snapshot.users.get_mut(&user_id) {
            user.de_storage_prepared = de_prepared;
        }
    }
}

fn validate_and_merge_user_data_preparer_completion(
    completion: &StorageUserDataPreparerBatchCompletion,
    replacement: &mut BTreeMap<(u32, Option<String>), UserVolumeStoragePreparationFacts>,
) -> Result<(), ProcessStorageError> {
    // This is a record of actual synchronous effects, not an authorization from a cached
    // users x VolumeInfo matrix. Internal prepare precedes the live adopted-volume query.
    let (target_user, requested_flags, prepare_operation) = match &completion.operation {
        StorageUserDataPreparerBatchOperation::Prepare { user_id, requested_storage_flags } =>
            (valid_completion_user(*user_id)?, valid_storage_flags(*requested_storage_flags)?, true),
        StorageUserDataPreparerBatchOperation::Destroy { user_id, requested_storage_flags } => {
            (valid_completion_user(*user_id)?, valid_storage_flags(*requested_storage_flags)?, false)
        }
        StorageUserDataPreparerBatchOperation::Reconcile { .. } => {
            return Err(ProcessStorageError::InvalidInput(
                "reconciliation uses its original invalidation-only completion".to_owned()));
        }
    };
    let mut seen_rows = BTreeSet::new();
    for row in &completion.volumes {
        let user_id = valid_completion_user(row.user_id)?;
        if !valid_private_volume_uuid(row.volume_uuid.as_deref())
            || !seen_rows.insert((user_id, row.volume_uuid.clone()))
            || target_user != user_id {
            return Err(ProcessStorageError::InvalidInput(
                "duplicate or mismatched UserDataPreparer batch row".to_owned()));
        }
        // prepareUserDataLI retries with FLAG_STORAGE_DE added. This real recovery effect
        // must survive even when the public operation originally requested CE only.
        let de_requested = requested_flags & STORAGE_FLAG_DE != 0
            || (prepare_operation && row.de != StorageUserStorageFlagOutcome::Unchanged);
        validate_storage_flag_outcome(row.de, de_requested, prepare_operation)?;
        validate_storage_flag_outcome(row.ce, requested_flags & STORAGE_FLAG_CE != 0,
            prepare_operation)?;
        let facts = replacement.entry((user_id, row.volume_uuid.clone()))
            .or_insert_with(|| UserVolumeStoragePreparationFacts {
                user_id, volume_uuid: row.volume_uuid.clone(),
                de_prepared: false, ce_prepared: false,
            });
        apply_storage_flag_outcome(&mut facts.de_prepared, row.de);
        apply_storage_flag_outcome(&mut facts.ce_prepared, row.ce);
        // Unknown DE is not a failed CE operation. Each bit describes only its completed
        // original effect; AppData still validates DE/CE/path/key requirements at its own use.
    }
    if completion.volumes.is_empty() {
        return Err(ProcessStorageError::InvalidInput(
            "UserDataPreparer batch has no attempted volume".to_owned()));
    }
    if completion.status == StorageUserDataPreparerBatchStatus::Complete
        && !seen_rows.contains(&(target_user, None)) {
        return Err(ProcessStorageError::InvalidInput(
            "complete UserDataPreparer batch omitted internal storage".to_owned()));
    }
    Ok(())
}

fn valid_completion_user(user_id: i32) -> Result<u32, ProcessStorageError> {
    u32::try_from(user_id).map_err(|_| {
        ProcessStorageError::InvalidInput(
            "UserDataPreparer completion has a negative user ID".to_owned(),
        )
    })
}

fn valid_storage_flags(storage_flags: i32) -> Result<i32, ProcessStorageError> {
    if storage_flags == 0 || storage_flags & !STORAGE_FLAGS_MASK != 0 {
        return Err(ProcessStorageError::InvalidInput(
            "UserDataPreparer completion has invalid storage flags".to_owned(),
        ));
    }
    Ok(storage_flags)
}

fn validate_storage_flag_outcome(
    outcome: StorageUserStorageFlagOutcome,
    requested: bool,
    prepare_operation: bool,
) -> Result<(), ProcessStorageError> {
    let valid = if requested {
        if prepare_operation {
            matches!(
                outcome,
                StorageUserStorageFlagOutcome::Prepared
                    | StorageUserStorageFlagOutcome::Invalidated
            )
        } else {
            outcome == StorageUserStorageFlagOutcome::Invalidated
        }
    } else {
        outcome == StorageUserStorageFlagOutcome::Unchanged
    };
    if valid {
        Ok(())
    } else {
        Err(ProcessStorageError::InvalidInput(
            "UserDataPreparer outcome does not match its operation flags".to_owned(),
        ))
    }
}

fn apply_storage_flag_outcome(prepared: &mut bool, outcome: StorageUserStorageFlagOutcome) {
    match outcome {
        StorageUserStorageFlagOutcome::Unchanged => {}
        StorageUserStorageFlagOutcome::Prepared => *prepared = true,
        StorageUserStorageFlagOutcome::Invalidated => *prepared = false,
    }
}

fn validate_system_application_storage_join_request(
    request: &SystemApplicationStorageJoinRequest,
) -> Result<(), ProcessStorageError> {
    if request.package_generation == 0
        || request.preparation_generation == 0
        || request.preparation_generation != request.package_generation
        || request.package_name != SYSTEM_APPLICATION_PACKAGE_NAME
        || request.uid != SYSTEM_APPLICATION_UID
        || request.user_id != SYSTEM_APPLICATION_USER_ID
        || user_id(request.uid) != request.user_id
        || !canonical_absolute_path(&request.package_data_dir)
    {
        return Err(ProcessStorageError::InvalidInput(
            "invalid framework android system-application Package join input".to_owned(),
        ));
    }
    if !request.app_data_allowed {
        return Err(ProcessStorageError::InvalidInput(
            "framework android system application cannot publish without app-data storage"
                .to_owned(),
        ));
    }
    if !request.preparation_required || !request.device_protected_storage_requested {
        return Err(ProcessStorageError::InvalidInput(
            "framework android Package AppData preparation omitted required device-encrypted storage"
                .to_owned(),
        ));
    }
    if !request.preparation_succeeded {
        return Err(ProcessStorageError::DependencyNotReady(
            "Package boot AppData preparation",
        ));
    }
    Ok(())
}

fn validate_receipt_against_storage(
    snapshot: &ProcessStorageSnapshot,
    receipt: &VerifiedApplicationBindAppDataPathReceipt,
) -> Result<(), ProcessStorageError> {
    if receipt.storage_generation != 0
        || receipt.resolution_storage_generation != snapshot.generation
        || receipt.verification_nonce == 0
        || receipt.verification_nonce <= snapshot.last_application_bind_verification_nonce
        || !valid_package_path_token(&receipt.package_name)
        || !valid_private_volume_uuid(receipt.volume_uuid.as_deref())
        || receipt.package_uid > i32::MAX as u32
        || user_id(receipt.package_uid) != receipt.user_id
        || !canonical_absolute_path(&receipt.credential_protected_data_dir)
        || !canonical_absolute_path(&receipt.device_protected_data_dir)
        || Path::new(&receipt.credential_protected_data_dir)
            .file_name()
            .and_then(|name| name.to_str())
            != Some(receipt.package_name.as_str())
        || Path::new(&receipt.device_protected_data_dir)
            .file_name()
            .and_then(|name| name.to_str())
            != Some(receipt.package_name.as_str())
        || receipt.credential_protected_data_dir == receipt.device_protected_data_dir
        || receipt
            .credential_protected_metadata
            .as_ref()
            .map_or(false, |metadata| {
                metadata.uid != receipt.package_uid
                    || metadata.gid != receipt.package_uid
                    || receipt.ce_data_inode != 0 && metadata.inode != receipt.ce_data_inode
            })
        || receipt.device_protected_metadata.uid != receipt.package_uid
        || receipt.device_protected_metadata.gid != receipt.package_uid
    {
        return Err(ProcessStorageError::PathVerification(
            "invalid or replayed application app-data verification receipt".to_owned(),
        ));
    }
    if !snapshot.readiness.package {
        return Err(ProcessStorageError::DependencyNotReady("PackageManager"));
    }
    let package = snapshot
        .packages
        .package(receipt.user_id, &receipt.package_name)
        .filter(|package| package.installed)
        .ok_or_else(|| ProcessStorageError::UnknownPackage {
            user_id: receipt.user_id,
            package_name: receipt.package_name.clone(),
        })?;
    if package.uid != receipt.package_uid
        || package.volume_uuid != receipt.volume_uuid
        || package.ce_data_inode != receipt.ce_data_inode
        || package.no_app_data_storage
    {
        return Err(ProcessStorageError::IncompletePackageFacts {
            uid: receipt.package_uid,
            package_name: receipt.package_name.clone(),
        });
    }
    if !snapshot.readiness.users {
        return Err(ProcessStorageError::DependencyNotReady(
            "UserManager/storage user recovery",
        ));
    }
    if !snapshot.readiness.storage_keys {
        return Err(ProcessStorageError::DependencyNotReady(
            "Storage/vold unlocked-user facts",
        ));
    }
    let user =
        snapshot
            .users
            .get(&receipt.user_id)
            .ok_or(ProcessStorageError::IncompleteUserFacts {
                user_id: receipt.user_id,
            })?;
    let ce_unlocked = user
        .key_unlocked
        .ok_or(ProcessStorageError::IncompleteUserFacts {
            user_id: receipt.user_id,
        })?;
    let preparation = snapshot
        .user_volume_preparation
        .get(&(receipt.user_id, receipt.volume_uuid.clone()))
        .ok_or(ProcessStorageError::DependencyNotReady(
            "UserDataPreparer private-volume facts",
        ))?;
    if !preparation.de_prepared || ce_unlocked && !preparation.ce_prepared {
        return Err(ProcessStorageError::DependencyNotReady(
            "UserDataPreparer private-volume preparation",
        ));
    }
    if ce_unlocked && receipt.credential_protected_metadata.is_none() {
        return Err(ProcessStorageError::PathVerification(
            "unlocked CE app-data receipt omitted live directory metadata".to_owned(),
        ));
    }
    if ce_unlocked && receipt.ce_data_inode == 0 {
        return Err(ProcessStorageError::CeDataInodeUnavailable {
            user_id: receipt.user_id,
            package_name: receipt.package_name.clone(),
        });
    }
    if !snapshot.readiness.private_volumes {
        return Err(ProcessStorageError::DependencyNotReady(
            "StorageManager private volumes",
        ));
    }
    if !snapshot
        .mounted_writable_private_volumes
        .contains(&receipt.volume_uuid)
    {
        return Err(ProcessStorageError::VolumeUnavailable(
            receipt.volume_uuid.clone(),
        ));
    }
    let expected_device = snapshot
        .application_bind_private_volume_devices
        .get(&receipt.volume_uuid)
        .ok_or(ProcessStorageError::DependencyNotReady(
            "StorageManager private-volume device identity",
        ))?;
    if receipt
        .credential_protected_metadata
        .as_ref()
        .map_or(false, |metadata| metadata.device != *expected_device)
        || receipt.device_protected_metadata.device != *expected_device
    {
        return Err(ProcessStorageError::PathVerification(
            "application app-data directory belongs to the wrong private volume".to_owned(),
        ));
    }
    let volume_paths = snapshot
        .application_data_volume_paths
        .get(&receipt.volume_uuid)
        .ok_or(ProcessStorageError::DependencyNotReady(
            "Environment private-volume paths",
        ))?;
    if volume_paths.device != *expected_device {
        return Err(ProcessStorageError::PathVerification(
            "Environment volume root and mounted device identity disagree".to_owned(),
        ));
    }
    let expected_ce = resolved_package_data_path(
        &volume_paths.credential_protected_root,
        receipt.user_id,
        &receipt.package_name,
    )?;
    let expected_de = resolved_package_data_path(
        &volume_paths.device_protected_root,
        receipt.user_id,
        &receipt.package_name,
    )?;
    if receipt.credential_protected_data_dir != expected_ce
        || receipt.device_protected_data_dir != expected_de
    {
        return Err(ProcessStorageError::PathVerification(
            "application app-data receipt escaped its Environment volume roots".to_owned(),
        ));
    }
    Ok(())
}

/// A read-copy-publish cell. Readers never wait or take a mutex. The single serialized publisher
/// waits only for the tiny raw-pointer pinning window before releasing the previous snapshot.
struct SnapshotCell {
    pointer: AtomicPtr<ProcessStorageSnapshot>,
    pinning_readers: AtomicUsize,
    publisher: Mutex<()>,
}

impl SnapshotCell {
    fn new(snapshot: ProcessStorageSnapshot) -> Self {
        Self {
            pointer: AtomicPtr::new(Arc::into_raw(Arc::new(snapshot)).cast_mut()),
            pinning_readers: AtomicUsize::new(0),
            publisher: Mutex::new(()),
        }
    }

    fn load(&self) -> Arc<ProcessStorageSnapshot> {
        self.pinning_readers.fetch_add(1, Ordering::SeqCst);
        let pointer = self.pointer.load(Ordering::SeqCst);
        // SAFETY: a publisher cannot release the cell-owned strong reference while the pin count
        // is nonzero. Incrementing it before dropping the pin gives the returned Arc ownership.
        unsafe { Arc::increment_strong_count(pointer) };
        self.pinning_readers.fetch_sub(1, Ordering::SeqCst);
        // SAFETY: the preceding increment created exactly one strong reference for this return.
        unsafe { Arc::from_raw(pointer) }
    }

    fn publish(&self, snapshot: ProcessStorageSnapshot) {
        let _publisher = lock_unpoisoned(&self.publisher);
        let replacement = Arc::into_raw(Arc::new(snapshot)).cast_mut();
        let previous = self.pointer.swap(replacement, Ordering::SeqCst);
        while self.pinning_readers.load(Ordering::SeqCst) != 0 {
            thread::yield_now();
        }
        // SAFETY: all readers that could have loaded `previous` have pinned their own Arc, and the
        // serialized swap transferred the cell-owned strong reference out of the pointer.
        unsafe { drop(Arc::from_raw(previous)) };
    }
}

impl Drop for SnapshotCell {
    fn drop(&mut self) {
        while self.pinning_readers.load(Ordering::SeqCst) != 0 {
            thread::yield_now();
        }
        let pointer = self.pointer.swap(ptr::null_mut(), Ordering::SeqCst);
        if !pointer.is_null() {
            // SAFETY: `&mut self` excludes publication, all pinning readers have left, and this is
            // the cell-owned strong reference created by `new` or the final `publish`.
            unsafe { drop(Arc::from_raw(pointer)) };
        }
    }
}

#[derive(Clone)]
pub struct ProcessStorageSnapshotAdapter {
    snapshots: Arc<SnapshotCell>,
    volume_query: StorageVolumeQuerySource,
}

impl ProcessStorageSnapshotAdapter {
    /// StorageManagerService's existing MediaStore authority process field. Read the
    /// same published snapshot as its real provider writer, without resolving a new provider.
    pub fn media_store_authority_process_name(&self) -> Option<String> {
        self.snapshots.load().media_store_authority_process_name.clone()
    }

    pub fn generation(&self) -> u64 {
        self.snapshots.load().generation
    }

    pub fn readiness(&self) -> ProjectionReadiness {
        self.snapshots.load().readiness
    }

    /// Reads the original VolumeInfo registry, independently of reset/FUSE or AppData readiness.
    /// This operation takes the original Storage lock; AMS's other snapshot reads stay lock-free.
    pub fn mounted_writable_private_volume_projection(
        &self,
    ) -> Result<StorageMountedWritablePrivateVolumeProjection, ProcessStorageError> {
        let source = lock_unpoisoned(&self.volume_query).clone().ok_or(
            ProcessStorageError::DependencyNotReady("StorageManager VolumeInfo owner"),
        )?;
        source.mounted_private_volumes()
    }

    /// Returns the exact Storage-owned readiness slice used by Account's database open path.
    ///
    /// AOSP always opens DE first.  CE readiness is required only when vold reports the user key
    /// unlocked, matching AccountManagerService's `mLocalUnlockedUsers` gate.  Internal `/data`
    /// is selected from Storage's verified VolumeInfo/Environment projection, never supplied by
    /// Account or by the process Integration layer.
    pub fn account_database_storage_projection(
        &self,
        user_id: u32,
    ) -> Result<AccountDatabaseStorageProjection, ProcessStorageError> {
        let snapshot = self.snapshots.load();
        if !snapshot.readiness.users {
            return Err(ProcessStorageError::DependencyNotReady("UserManager"));
        }
        if !snapshot.readiness.private_volumes {
            return Err(ProcessStorageError::DependencyNotReady(
                "StorageManager private volumes",
            ));
        }
        if !snapshot.readiness.storage_keys {
            return Err(ProcessStorageError::DependencyNotReady(
                "Storage/vold user keys",
            ));
        }
        let user = snapshot
            .users
            .get(&user_id)
            .ok_or(ProcessStorageError::IncompleteUserFacts { user_id })?;
        let key_unlocked = user
            .key_unlocked
            .ok_or(ProcessStorageError::IncompleteUserFacts { user_id })?;
        let preparation = snapshot
            .user_volume_preparation
            .get(&(user_id, None))
            .ok_or(ProcessStorageError::DependencyNotReady(
                "UserDataPreparer internal-volume facts",
            ))?;
        if !preparation.de_prepared {
            return Err(ProcessStorageError::DependencyNotReady(
                "device-encrypted user storage",
            ));
        }
        if key_unlocked && !preparation.ce_prepared {
            return Err(ProcessStorageError::DependencyNotReady(
                "credential-encrypted user storage",
            ));
        }
        let internal = snapshot.application_data_volume_paths.get(&None).ok_or(
            ProcessStorageError::DependencyNotReady("Environment internal data root"),
        )?;
        Ok(AccountDatabaseStorageProjection {
            storage_generation: snapshot.generation,
            user_id,
            android_data_root: internal.data_root.clone(),
            key_unlocked,
        })
    }

    /// Revalidates the one-generation Account database projection immediately before use.
    pub fn account_database_storage_projection_is_current(
        &self,
        projection: &AccountDatabaseStorageProjection,
    ) -> Result<bool, ProcessStorageError> {
        if projection.storage_generation == 0 {
            return Ok(false);
        }
        let snapshot = self.snapshots.load();
        if snapshot.generation != projection.storage_generation {
            return Ok(false);
        }
        drop(snapshot);
        Ok(self.account_database_storage_projection(projection.user_id)? == *projection)
    }

    /// Re-reads the same VolumeInfo owner. Unrelated Package/key/AppData snapshot changes do not
    /// make a volume query stale; disappearance of the actual owner is not an empty-list result.
    pub fn mounted_writable_private_volume_projection_is_current(
        &self,
        projection: &StorageMountedWritablePrivateVolumeProjection,
    ) -> Result<bool, ProcessStorageError> {
        if projection.storage_generation == 0 {
            return Ok(false);
        }
        Ok(self.mounted_writable_private_volume_projection()?.eq(projection))
    }

    /// Resolves Environment-owned CE/DE paths and obtains the matching filesystem receipt from one
    /// live Storage generation. A concurrent mount/key/user transition rejects the result.
    pub fn resolve_and_verify_application_data_paths(
        &self,
        request: &ApplicationDataPathResolutionRequest,
    ) -> Result<VerifiedApplicationBindAppDataPathReceipt, ProcessStorageError> {
        if request.package_generation == 0
            || !valid_package_path_token(&request.package_name)
            || !valid_private_volume_uuid(request.volume_uuid.as_deref())
            || request.package_uid > i32::MAX as u32
            || user_id(request.package_uid) != request.user_id
        {
            return Err(ProcessStorageError::InvalidInput(
                "invalid application-data path resolution identity".to_owned(),
            ));
        }
        let snapshot = self.snapshots.load();
        if !snapshot.readiness.package {
            return Err(ProcessStorageError::DependencyNotReady("PackageManager"));
        }
        if snapshot.package_generation != request.package_generation {
            return Err(ProcessStorageError::StalePackageGeneration {
                expected: request.package_generation,
                actual: snapshot.package_generation,
            });
        }
        let package = snapshot
            .packages
            .package(request.user_id, &request.package_name)
            .filter(|package| package.installed)
            .ok_or_else(|| ProcessStorageError::UnknownPackage {
                user_id: request.user_id,
                package_name: request.package_name.clone(),
            })?;
        if package.uid != request.package_uid
            || package.volume_uuid != request.volume_uuid
            || package.ce_data_inode != request.ce_data_inode
            || package.no_app_data_storage
        {
            return Err(ProcessStorageError::IncompletePackageFacts {
                uid: request.package_uid,
                package_name: request.package_name.clone(),
            });
        }
        if !snapshot.readiness.private_volumes {
            return Err(ProcessStorageError::DependencyNotReady(
                "StorageManager private volumes",
            ));
        }
        if !snapshot.readiness.users || !snapshot.readiness.storage_keys {
            return Err(ProcessStorageError::DependencyNotReady(
                "Storage user/key facts",
            ));
        }
        let volume = snapshot
            .application_data_volume_paths
            .get(&request.volume_uuid)
            .ok_or(ProcessStorageError::DependencyNotReady(
                "Environment private-volume paths",
            ))?;
        let user = snapshot.users.get(&request.user_id).ok_or(
            ProcessStorageError::IncompleteUserFacts {
                user_id: request.user_id,
            },
        )?;
        let ce_unlocked = user
            .key_unlocked
            .ok_or(ProcessStorageError::IncompleteUserFacts {
                user_id: request.user_id,
            })?;
        let preparation = snapshot
            .user_volume_preparation
            .get(&(request.user_id, request.volume_uuid.clone()))
            .ok_or(ProcessStorageError::DependencyNotReady(
                "UserDataPreparer private-volume facts",
            ))?;
        if ce_unlocked && request.ce_data_inode == 0 {
            return Err(ProcessStorageError::CeDataInodeUnavailable {
                user_id: request.user_id,
                package_name: request.package_name.clone(),
            });
        }
        if !preparation.de_prepared {
            return Err(ProcessStorageError::DependencyNotReady(
                "device-encrypted user storage",
            ));
        }
        if ce_unlocked && !preparation.ce_prepared {
            return Err(ProcessStorageError::DependencyNotReady(
                "credential-encrypted user storage",
            ));
        }
        let credential_protected_data_dir = resolved_package_data_path(
            &volume.credential_protected_root,
            request.user_id,
            &request.package_name,
        )?;
        let device_protected_data_dir = resolved_package_data_path(
            &volume.device_protected_root,
            request.user_id,
            &request.package_name,
        )?;
        let generation = snapshot.generation;
        drop(snapshot);

        let mut receipt = NativeApplicationBindAppDataPathVerifier::default().verify(
            &ApplicationBindAppDataPathVerificationRequest {
                volume_uuid: request.volume_uuid.clone(),
                package_name: request.package_name.clone(),
                user_id: request.user_id,
                package_uid: request.package_uid,
                ce_data_inode: request.ce_data_inode,
                credential_encrypted_storage_unlocked: ce_unlocked,
                credential_protected_data_dir,
                device_protected_data_dir,
            },
        )?;
        let current = self.snapshots.load().generation;
        if current != generation {
            return Err(ProcessStorageError::StaleGeneration {
                expected: generation,
                actual: current,
            });
        }
        receipt.resolution_storage_generation = generation;
        Ok(receipt)
    }

    /// Returns the Storage-owned half of bindApplication from one immutable live generation.
    pub fn application_bind_storage_snapshot(
        &self,
        request: &ApplicationBindStorageRequest,
    ) -> Result<ApplicationBindStorageSnapshot, ProcessStorageError> {
        self.snapshots
            .load()
            .application_bind_storage_snapshot(request)
    }

    /// Returns Storage's one-generation half of the `android`/user-zero system Application join.
    ///
    /// Integration supplies the transient Package projection through the owner-neutral request,
    /// then must revalidate both this result and Package's projection immediately before calling
    /// ActivityThread's `install_system_application`.
    pub fn system_application_storage_projection(
        &self,
        request: &SystemApplicationStorageJoinRequest,
    ) -> Result<SystemApplicationStorageProjection, ProcessStorageError> {
        self.snapshots
            .load()
            .system_application_storage_projection(request)
    }

    /// Re-derives the full Storage half from one current snapshot for the final system-application
    /// publication gate. A changed or zero generation is stale; Package currentness remains the
    /// separate Package owner check.
    pub fn system_application_storage_projection_is_current(
        &self,
        request: &SystemApplicationStorageJoinRequest,
        projection: &SystemApplicationStorageProjection,
    ) -> Result<bool, ProcessStorageError> {
        validate_system_application_storage_join_request(request)?;
        if projection.package_generation == 0
            || projection.storage_generation == 0
            || projection.package_generation != request.package_generation
            || projection.package_name != request.package_name
            || projection.uid != request.uid
            || projection.user_id != request.user_id
        {
            return Ok(false);
        }
        let snapshot = self.snapshots.load();
        if snapshot.generation != projection.storage_generation {
            return Ok(false);
        }
        Ok(snapshot.system_application_storage_projection(request)? == *projection)
    }

    /// Final lock-free generation check used immediately before AMS issues bindApplication.
    pub fn is_application_bind_storage_current(&self, storage_generation: u64) -> bool {
        storage_generation != 0 && self.snapshots.load().generation == storage_generation
    }

    pub fn isolation_profile(
        &self,
        request: &ProcessIsolationRequest,
    ) -> Result<ProcessIsolationProfile, ProcessStorageError> {
        self.snapshots.load().isolation_profile(request)
    }

    pub fn has_legacy_external_storage(&self, uid: u32) -> Result<bool, ProcessStorageError> {
        let snapshot = self.snapshots.load();
        // StorageManagerInternal.hasLegacyExternalStorage reads its UID set even before the
        // onUserStarting AppOps scan. A readiness gate here would invent a boot dependency.
        Ok(snapshot.legacy_storage_uids.contains(&uid))
    }

    pub fn is_fuse_mounted(&self, user_id: u32) -> Result<bool, ProcessStorageError> {
        let snapshot = self.snapshots.load();
        if !snapshot.readiness.vold {
            return Err(ProcessStorageError::DependencyNotReady("vold/FUSE"));
        }
        snapshot
            .users
            .get(&user_id)
            .map(|user| user.fuse_mounted)
            .ok_or(ProcessStorageError::IncompleteUserFacts { user_id })
    }

    pub fn is_ce_storage_prepared(&self, user_id: u32) -> Result<bool, ProcessStorageError> {
        Ok(self.snapshots.load().ce_storage_prepared_users.contains(&user_id))
    }

    fn app_data_facts(&self) -> AppDataStorageFacts {
        let snapshot = self.snapshots.load();
        AppDataStorageFacts {
            generation: snapshot.generation,
            private_volumes_ready: snapshot.readiness.private_volumes,
            install_users_ready: snapshot.readiness.install_users,
            storage_keys_ready: snapshot.readiness.storage_keys,
            mounted_writable_private_volumes: snapshot.mounted_writable_private_volumes.clone(),
            users: snapshot
                .users
                .iter()
                .filter_map(|(user_id, facts)| {
                    facts.install_lifecycle.zip(facts.key_unlocked).map(
                        |(lifecycle, key_unlocked)| {
                            (
                                *user_id,
                                AppDataUserStorageFacts {
                                    user_id: *user_id,
                                    running: lifecycle.running,
                                    unlocking_or_unlocked: lifecycle.unlocking_or_unlocked,
                                    key_unlocked,
                                    de_prepared: facts.de_storage_prepared,
                                    ce_prepared: facts.ce_storage_prepared,
                                },
                            )
                        },
                    )
                })
                .collect(),
        }
    }

    /// Narrow Storage-owned endpoint injected into User's `UserStorageKeyEffects` implementation.
    /// It reads key and CE facts from one immutable Storage generation and never calls User.
    pub fn package_install_user_storage_facts_adapter(
        &self,
    ) -> UserPackageInstallStorageFactsAdapter {
        UserPackageInstallStorageFactsAdapter {
            snapshots: Arc::clone(&self.snapshots),
        }
    }
}

/// Live Storage half of `UserStorageKeyEffects::package_install_user_storage_facts`.
///
/// The process Integration adapter delegates only that User trait method here. Keeping this type
/// independent of the full User service crate prevents Storage from depending on User authority
/// or caching its registry/lifecycle state.
#[derive(Clone)]
pub struct UserPackageInstallStorageFactsAdapter {
    snapshots: Arc<SnapshotCell>,
}

impl UserPackageInstallStorageFactsAdapter {
    pub fn package_install_user_storage_facts(
        &self,
        user_ids: &[u32],
    ) -> Result<PackageInstallStorageFacts, ProcessStorageError> {
        if user_ids.windows(2).any(|ids| ids[0] >= ids[1]) {
            return Err(ProcessStorageError::InvalidInput(
                "Package-install Storage user IDs are not strictly ascending and unique".to_owned(),
            ));
        }
        let snapshot = self.snapshots.load();
        if !snapshot.readiness.users {
            return Err(ProcessStorageError::DependencyNotReady(
                "UserManager user IDs",
            ));
        }
        if !snapshot.readiness.storage_keys {
            return Err(ProcessStorageError::DependencyNotReady(
                "Storage/vold unlocked-user facts",
            ));
        }
        let users = user_ids
            .iter()
            .map(|user_id| {
                let user = snapshot
                    .users
                    .get(user_id)
                    .ok_or(ProcessStorageError::IncompleteUserFacts { user_id: *user_id })?;
                let key_unlocked = user
                    .key_unlocked
                    .ok_or(ProcessStorageError::IncompleteUserFacts { user_id: *user_id })?;
                Ok(PackageInstallStorageUserFacts {
                    user_id: *user_id,
                    key_unlocked,
                    ce_storage_prepared: user.ce_storage_prepared,
                })
            })
            .collect::<Result<Vec<_>, ProcessStorageError>>()?;
        Ok(PackageInstallStorageFacts {
            generation: snapshot.generation,
            users,
        })
    }
}

impl AppDataStorageFactsSource for ProcessStorageSnapshotAdapter {
    fn snapshot(&self) -> AppDataStorageFacts {
        self.app_data_facts()
    }
}

/// StorageManager-owned mutable projection. Integration must call mutations on StorageManager's
/// existing Handler, after the producing owner has committed its corresponding generation.
pub struct ProcessStorageOwner {
    mutable: Arc<Mutex<ProcessStorageSnapshot>>,
    snapshots: Arc<SnapshotCell>,
    volume_query: StorageVolumeQuerySource,
}

impl ProcessStorageOwner {
    pub(crate) fn new(config: ProcessStorageConfig) -> (Self, ProcessStorageSnapshotAdapter) {
        let initial = ProcessStorageSnapshot::new(config);
        let snapshots = Arc::new(SnapshotCell::new(initial.clone()));
        let volume_query = Arc::new(Mutex::new(None));
        (
            Self {
                mutable: Arc::new(Mutex::new(initial)),
                snapshots: snapshots.clone(),
                volume_query: Arc::clone(&volume_query),
            },
            ProcessStorageSnapshotAdapter { snapshots, volume_query },
        )
    }

    pub(crate) fn attach_volume_query(&self, source: Arc<dyn StorageVolumeQuery>) -> Result<(), ProcessStorageError> {
        let mut attached = lock_unpoisoned(&self.volume_query);
        if attached.is_some() {
            return Err(ProcessStorageError::InvalidInput("VolumeInfo query owner already attached".to_owned()));
        }
        *attached = Some(source);
        Ok(())
    }

    fn mutate(&self, mutation: impl FnOnce(&mut ProcessStorageSnapshot)) {
        let mut mutable = lock_unpoisoned(&self.mutable);
        mutation(&mut mutable);
        mutable.generation = mutable.generation.saturating_add(1);
        self.snapshots.publish(mutable.clone());
    }

    fn generation(&self) -> u64 {
        self.snapshots.load().generation
    }


    /// Atomically publishes API-34 Environment/VolumeInfo private data roots after performing all
    /// root filesystem I/O lock-free. This is the production replacement for publishing UUIDs
    /// and device identities separately.
    pub fn replace_application_data_private_volume_mounts(
        &self,
        mounts: Vec<ApplicationDataPrivateVolumeMount>,
    ) -> Result<u64, ProcessStorageError> {
        let internal_data_root =
            ApplicationDataPrivateVolumeMount::internal_from_environment()?.data_root;
        let mut verified = BTreeMap::new();
        let mut order = Vec::with_capacity(mounts.len());
        for mount in mounts {
            if mount.volume_uuid.is_none() && mount.data_root != internal_data_root {
                return Err(ProcessStorageError::InvalidInput(
                    "internal private volume does not match Environment ANDROID_DATA".to_owned(),
                ));
            }
            let volume_uuid = mount.volume_uuid.clone();
            let paths = verify_application_data_volume_mount(&mount)?;
            if verified.insert(volume_uuid, paths).is_some() {
                return Err(ProcessStorageError::InvalidInput(
                    "duplicate Environment private-volume mount".to_owned(),
                ));
            }
            // Keep the source lifecycle order at the same point at which the root was verified;
            // the BTree lookup map above must never be used to derive an observable order later.
            order.push(mount.volume_uuid);
        }
        if !verified.contains_key(&None) {
            return Err(ProcessStorageError::InvalidInput(
                "Environment private-volume mounts omitted internal storage".to_owned(),
            ));
        }
        let mut mutable = lock_unpoisoned(&self.mutable);
        let generation = mutable.generation.saturating_add(1);
        if generation == mutable.generation {
            return Err(ProcessStorageError::GenerationExhausted);
        }
        let changed_volumes: BTreeSet<_> = mutable
            .application_data_volume_paths
            .keys()
            .chain(verified.keys())
            .filter(|volume_uuid| {
                mutable.application_data_volume_paths.get(*volume_uuid)
                    != verified.get(*volume_uuid)
            })
            .cloned()
            .collect();
        mutable
            .application_bind_app_data
            .retain(|_, receipt| !changed_volumes.contains(&receipt.volume_uuid));
        mutable
            .user_volume_preparation
            .retain(|(_, volume_uuid), _| !changed_volumes.contains(volume_uuid));
        mutable.mounted_writable_private_volume_order = order;
        mutable.mounted_writable_private_volumes = verified.keys().cloned().collect();
        mutable.application_bind_private_volume_devices = verified
            .iter()
            .map(|(volume_uuid, paths)| (volume_uuid.clone(), paths.device))
            .collect();
        mutable.application_data_volume_paths = verified;
        mutable.readiness.private_volumes = true;
        recompute_de_storage_preparation(&mut mutable);
        mutable.generation = generation;
        self.snapshots.publish(mutable.clone());
        Ok(generation)
    }

    /// Publishes one filesystem-verified AppData receipt after create/restorecon/migrate has
    /// completed. Verification performs I/O before this call; publication holds only Storage's
    /// short owner lock and advances the same generation consumed by AMS.
    pub fn publish_application_bind_app_data_receipt(
        &self,
        mut receipt: VerifiedApplicationBindAppDataPathReceipt,
    ) -> Result<u64, ProcessStorageError> {
        let mut mutable = lock_unpoisoned(&self.mutable);
        validate_receipt_against_storage(&mutable, &receipt)?;
        let generation = mutable.generation.saturating_add(1);
        if generation == mutable.generation {
            return Err(ProcessStorageError::GenerationExhausted);
        }
        receipt.storage_generation = generation;
        mutable.last_application_bind_verification_nonce = receipt.verification_nonce;
        mutable
            .application_bind_app_data
            .insert((receipt.user_id, receipt.package_name.clone()), receipt);
        mutable.generation = generation;
        self.snapshots.publish(mutable.clone());
        Ok(generation)
    }

    /// Reconstructs the complete verified receipt set after Storage/AppData recovery. Every item
    /// must already have passed the native descriptor verifier in this process generation.
    pub fn replace_application_bind_app_data_receipts(
        &self,
        receipts: Vec<VerifiedApplicationBindAppDataPathReceipt>,
    ) -> Result<u64, ProcessStorageError> {
        let mut mutable = lock_unpoisoned(&self.mutable);
        let generation = mutable.generation.saturating_add(1);
        if generation == mutable.generation {
            return Err(ProcessStorageError::GenerationExhausted);
        }
        let mut replacement = BTreeMap::new();
        let mut verification_nonces = BTreeSet::new();
        let mut last_verification_nonce = mutable.last_application_bind_verification_nonce;
        for mut receipt in receipts {
            validate_receipt_against_storage(&mutable, &receipt)?;
            if !verification_nonces.insert(receipt.verification_nonce) {
                return Err(ProcessStorageError::PathVerification(
                    "duplicate application app-data verification receipt".to_owned(),
                ));
            }
            last_verification_nonce = last_verification_nonce.max(receipt.verification_nonce);
            receipt.storage_generation = generation;
            let key = (receipt.user_id, receipt.package_name.clone());
            if replacement.insert(key, receipt).is_some() {
                return Err(ProcessStorageError::InvalidInput(
                    "duplicate application app-data receipt".to_owned(),
                ));
            }
        }
        mutable.application_bind_app_data = replacement;
        mutable.last_application_bind_verification_nonce = last_verification_nonce;
        mutable.generation = generation;
        self.snapshots.publish(mutable.clone());
        Ok(generation)
    }

    /// Clear/destroy/migrate starts by invalidating the old directory identity. The terminal
    /// success path must verify and publish a replacement receipt; failure remains unavailable.
    pub fn invalidate_application_bind_app_data(&self, user_id: u32, package_name: &str) {
        let package_name = package_name.to_owned();
        self.mutate(move |snapshot| {
            snapshot
                .application_bind_app_data
                .remove(&(user_id, package_name));
        });
    }

    /// Replaces PackageManager's complete process-storage projection atomically.
    ///
    /// `package_generation` is the exact immutable Package snapshot generation used to build
    /// `facts`. Production must publish this on StorageManager's existing Handler before AMS may
    /// join that Package generation. Zero, replayed and out-of-order generations fail closed.
    pub fn replace_package_facts(
        &self,
        package_generation: u64,
        facts: Vec<UidProcessStorageFacts>,
    ) -> Result<(), ProcessStorageError> {
        if package_generation == 0 {
            return Err(ProcessStorageError::InvalidInput(
                "PackageManager process-storage generation is zero".to_owned(),
            ));
        }
        let mut packages = PackageStorageIndex::default();
        for uid_facts in facts {
            let uid = uid_facts.uid;
            let names = packages.uid_by_user_and_name.entry(user_id(uid)).or_default();
            for (map_name, package) in &uid_facts.packages {
                if package.uid != uid || map_name != &package.package_name {
                    return Err(ProcessStorageError::IncompletePackageFacts {
                        uid,
                        package_name: package.package_name.clone(),
                    });
                }
                if names.insert(map_name.clone(), uid).is_some() {
                    return Err(ProcessStorageError::InvalidInput(format!(
                        "duplicate package {} for user {}",
                        package.package_name,
                        user_id(uid)
                    )));
                }
            }
            if packages.by_uid.insert(uid, uid_facts).is_some() {
                return Err(ProcessStorageError::InvalidInput(format!(
                    "duplicate PackageManager UID {uid}"
                )));
            }
        }
        let mut mutable = lock_unpoisoned(&self.mutable);
        if mutable.readiness.package && package_generation <= mutable.package_generation {
            return Err(ProcessStorageError::StalePackageGeneration {
                expected: package_generation,
                actual: mutable.package_generation,
            });
        }
        mutable
            .application_bind_app_data
            .retain(|(package_user_id, package_name), receipt| {
                packages
                    .package(*package_user_id, package_name)
                    .map_or(false, |package| {
                        package.installed
                            && package.uid == receipt.package_uid
                            && package.volume_uuid == receipt.volume_uuid
                            && package.ce_data_inode == receipt.ce_data_inode
                            && !package.no_app_data_storage
                    })
            });
        mutable.packages = Arc::new(packages);
        mutable.package_generation = package_generation;
        mutable.readiness.package = true;
        mutable.generation = mutable
            .generation
            .checked_add(1)
            .ok_or(ProcessStorageError::GenerationExhausted)?;
        self.snapshots.publish(mutable.clone());
        Ok(())
    }

    /// Missing entries are AppOps MODE_DEFAULT, matching `checkOperation`.
    pub fn replace_app_ops_facts(
        &self,
        uid_facts: BTreeMap<u32, PackageAppOpsFacts>,
        package_facts: BTreeMap<(u32, String), PackageAppOpsFacts>,
    ) {
        self.mutate(move |snapshot| {
            snapshot.uid_app_ops = uid_facts;
            snapshot.app_ops = package_facts;
            snapshot.readiness.app_ops = true;
        });
    }

    /// API-34 snapshots OP_LEGACY_STORAGE separately and retains its historical shared-UID
    /// last-update-wins behavior. Integration supplies the exact set produced by that scan.
    pub fn replace_legacy_storage_uids(&self, uids: BTreeSet<u32>) {
        self.mutate(move |snapshot| {
            snapshot.legacy_storage_uids = uids;
            snapshot.readiness.app_ops = true;
        });
    }

    /// Original updateLegacyStorageApps, called synchronously by the initial per-package
    /// scan and by its PackageMonitor on Storage's existing Handler. Preserve partial scan
    /// updates and shared-UID last-update-wins behavior under this same Storage lock.
    pub(crate) fn update_legacy_storage_apps(&self, package: &str, uid: i32, has_legacy: bool) {
        self.mutate(|snapshot| {
            native_framework::native_log_output::verbose(native_framework::native_log_output::SYSTEM, "StorageManagerService",
                &format!("Package {package} {} legacy storage",
                    if has_legacy { "has" } else { "does not have" }));
            if has_legacy {
                snapshot.legacy_storage_uids.insert(uid as u32);
            } else {
                snapshot.legacy_storage_uids.remove(&(uid as u32));
            }
        });
    }

    /// Synchronous `StorageManagerInternal.onAppOpsChanged` projection. The caller executes any
    /// returned AMS kill after releasing AppOps and Storage locks.
    pub fn on_app_op_changed(
        &self,
        op: StorageAppOp,
        uid: u32,
        package_name: Option<&str>,
        mode: AppOpMode,
        previous_mode: AppOpMode,
    ) -> Option<AppOpStorageAction> {
        let package_name = package_name.map(str::to_owned);
        self.mutate(|snapshot| match op {
            StorageAppOp::RequestInstallPackages => {
                let modes = if let Some(package_name) = &package_name {
                    snapshot
                        .app_ops
                        .entry((uid, package_name.clone()))
                        .or_default()
                } else {
                    snapshot.uid_app_ops.entry(uid).or_default()
                };
                modes.request_install_packages = mode;
            }
            StorageAppOp::ManageExternalStorage => {
                let modes = if let Some(package_name) = &package_name {
                    snapshot
                        .app_ops
                        .entry((uid, package_name.clone()))
                        .or_default()
                } else {
                    snapshot.uid_app_ops.entry(uid).or_default()
                };
                modes.manage_external_storage = mode;
            }
            StorageAppOp::LegacyStorage => {
                if mode == AppOpMode::Allowed {
                    snapshot.legacy_storage_uids.insert(uid);
                } else {
                    // Deliberately matches API-34's acknowledged shared-UID behavior.
                    snapshot.legacy_storage_uids.remove(&uid);
                }
            }
        });
        match op {
            StorageAppOp::RequestInstallPackages
                if previous_mode == AppOpMode::Allowed && mode != AppOpMode::Allowed =>
            {
                Some(AppOpStorageAction::KillUid { uid, op })
            }
            StorageAppOp::ManageExternalStorage if mode != AppOpMode::Allowed => {
                Some(AppOpStorageAction::KillUid { uid, op })
            }
            _ => None,
        }
    }

    pub fn on_package_removed(&self, uid: u32, package_name: &str) {
        let package_name = package_name.to_owned();
        self.mutate(move |snapshot| {
            let uid_empty = Arc::make_mut(&mut snapshot.packages).remove_package(uid, &package_name);
            snapshot
                .application_bind_app_data
                .remove(&(user_id(uid), package_name.clone()));
            snapshot.app_ops.remove(&(uid, package_name.clone()));
            for stage in snapshot.package_installer_stages.values_mut() {
                if stage.user_id as u32 == user_id(uid)
                    && matches!(
                        &stage.prepared_mode,
                        Some(PackageInstallerPreparedMode::Incremental {
                            package_name: Some(prepared_package),
                            ..
                        }) if prepared_package == &package_name
                    )
                {
                    stage.prepared_mode = None;
                }
            }
            if uid_empty {
                snapshot.uid_app_ops.remove(&uid);
            }
            // Matches StorageManagerService's PackageMonitor callback, including its API-34
            // shared-UID TODO/last-update behavior.
            snapshot.legacy_storage_uids.remove(&uid);
        });
    }

    pub fn set_provider_app_ids(&self, providers: ProviderAppIds) {
        self.mutate(move |snapshot| {
            snapshot.providers = providers;
            snapshot.readiness.providers = true;
        });
    }

    pub(crate) fn set_service_provider(&self, kind: StorageProviderKind, app_id: u32, process_name: String) {
        self.mutate(move |snapshot| match kind {
            StorageProviderKind::Media => {
                snapshot.providers.media_store = Some(app_id);
                snapshot.media_store_authority_process_name = Some(process_name);
            }
            StorageProviderKind::Downloads => snapshot.providers.downloads = Some(app_id),
            StorageProviderKind::ExternalStorage => snapshot.providers.external_storage_documents = Some(app_id),
        });
    }

    pub(crate) fn mark_provider_queries_complete(&self) {
        self.mutate(|snapshot| snapshot.readiness.providers = true);
    }

    /// Publishes UserManager's complete known-user set. A stopped user remains known and retains
    /// its boot-lifetime CE-prepared fact; FUSE remains false until the emulated-volume mounted
    /// callback has completed the legacy OBB migration.
    pub fn replace_known_users(&self, users: impl IntoIterator<Item = u32>) {
        let users: Vec<_> = users.into_iter().collect();
        self.mutate(move |snapshot| {
            snapshot.users.retain(|user_id, _| users.contains(user_id));
            snapshot
                .user_volume_preparation
                .retain(|(user_id, _), _| users.contains(user_id));
            snapshot
                .application_bind_app_data
                .retain(|(user_id, _), _| users.contains(user_id));
            for user_id in users {
                let ce_prepared = snapshot.ce_storage_prepared_users.contains(&user_id);
                snapshot.users.entry(user_id).or_default().ce_storage_prepared = ce_prepared;
            }
            snapshot.readiness.users = true;
            recompute_de_storage_preparation(snapshot);
            snapshot.readiness.storage_keys = snapshot
                .users
                .values()
                .all(|user| user.key_unlocked.is_some());
            snapshot.readiness.install_users = snapshot
                .users
                .values()
                .all(|user| user.install_lifecycle.is_some());
        });
    }

    pub fn mark_ce_storage_prepared(&self, user_id: u32) {
        self.mutate(move |snapshot| {
            snapshot.ce_storage_prepared_users.insert(user_id);
            // Existing per-user consumers observe the SAME set, without fabricating a User,
            // a volume result, or any key/install readiness when mark precedes User replay.
            if let Some(user) = snapshot.users.get_mut(&user_id) {
                user.ce_storage_prepared = true;
            }
        });
    }

    pub fn mark_de_storage_prepared(&self, user_id: u32) {
        self.mutate(move |snapshot| {
            let ce_prepared = snapshot.ce_storage_prepared_users.contains(&user_id);
            snapshot.users.entry(user_id).or_default().ce_storage_prepared = ce_prepared;
            let has_private_volumes = !snapshot.mounted_writable_private_volumes.is_empty();
            for volume_uuid in &snapshot.mounted_writable_private_volumes {
                let facts = snapshot
                    .user_volume_preparation
                    .entry((user_id, volume_uuid.clone()))
                    .or_insert_with(|| UserVolumeStoragePreparationFacts {
                        user_id,
                        volume_uuid: volume_uuid.clone(),
                        de_prepared: false,
                        ce_prepared: false,
                    });
                facts.de_prepared = true;
            }
            if has_private_volumes {
                recompute_de_storage_preparation(snapshot);
            } else if let Some(user) = snapshot.users.get_mut(&user_id) {
                user.de_storage_prepared = true;
            }
        });
    }

    /// A completed reconcileUsers cleanup only invalidates existing facts for its actual
    /// user/volume. It neither creates a matrix nor publishes prepared data or global readiness.
    /// Called synchronously while the caller still owns Package's original install lock.
    fn invalidate_reconciled_user_data(
        &self,
        completion: &StorageUserDataPreparerBatchCompletion,
    ) -> Result<(), ProcessStorageError> {
        let volume_uuid = match &completion.operation {
            StorageUserDataPreparerBatchOperation::Reconcile { volume_uuid } => volume_uuid,
            _ => return Err(ProcessStorageError::InvalidInput("expected reconciliation invalidation".into())),
        };
        if completion.status != StorageUserDataPreparerBatchStatus::Complete
            || completion.volumes.len() != 1
        {
            return Err(ProcessStorageError::InvalidInput("invalid reconciliation result".into()));
        }
        let row = &completion.volumes[0];
        let user_id = valid_completion_user(row.user_id)?;
        if &row.volume_uuid != volume_uuid
            || row.de != StorageUserStorageFlagOutcome::Invalidated
            || row.ce != StorageUserStorageFlagOutcome::Invalidated
        {
            return Err(ProcessStorageError::InvalidInput("reconciliation cannot prepare data".into()));
        }
        let mut snapshot = lock_unpoisoned(&self.mutable);
        let mut changed = false;
        if let Some(facts) = snapshot.user_volume_preparation.get_mut(&(user_id, volume_uuid.clone())) {
            changed = facts.de_prepared || facts.ce_prepared;
            facts.de_prepared = false;
            facts.ce_prepared = false;
        }
        let before = snapshot.application_bind_app_data.len();
        snapshot.application_bind_app_data.retain(|(receipt_user, _), receipt| {
            *receipt_user != user_id || &receipt.volume_uuid != volume_uuid
        });
        changed |= before != snapshot.application_bind_app_data.len();
        if snapshot.mounted_writable_private_volumes.contains(volume_uuid) {
            if let Some(user) = snapshot.users.get_mut(&user_id) {
                changed |= user.de_storage_prepared || user.ce_storage_prepared;
                user.de_storage_prepared = false;
            }
        }
        if changed {
            snapshot.generation = snapshot.generation.checked_add(1)
                .ok_or(ProcessStorageError::GenerationExhausted)?;
            self.snapshots.publish(snapshot.clone());
        }
        Ok(())
    }

    fn complete_user_data_preparer_batch(
        &self,
        completion: StorageUserDataPreparerBatchCompletion,
    ) -> Result<(), ProcessStorageError> {
        let mut mutable = lock_unpoisoned(&self.mutable);
        let mut replacement = mutable.user_volume_preparation.clone();
        validate_and_merge_user_data_preparer_completion(&completion, &mut replacement)?;
        let changed_preparation: BTreeSet<_> = replacement.keys()
            .filter(|key| mutable.user_volume_preparation.get(*key) != replacement.get(*key))
            .cloned().collect();
        mutable.application_bind_app_data.retain(|(user_id, _), receipt| {
            !changed_preparation.contains(&(*user_id, receipt.volume_uuid.clone()))
        });
        mutable.user_volume_preparation = replacement;
        // Recording one real operation does not assert that any user roster, path, mount,
        // FUSE replay or the complete matrix is ready.
        recompute_de_storage_preparation(&mut mutable);
        mutable.generation = mutable.generation.checked_add(1)
            .ok_or(ProcessStorageError::GenerationExhausted)?;
        self.snapshots.publish(mutable.clone());
        Ok(())
    }

    /// UserDataPreparer failure/reset invalidates the selected user-storage availability and all
    /// package receipts whose directory identity can no longer be trusted.
    pub fn invalidate_user_storage_preparation(
        &self,
        user_id: u32,
        invalidate_de: bool,
        invalidate_ce: bool,
    ) {
        self.mutate(move |snapshot| {
            if let Some(user) = snapshot.users.get_mut(&user_id) {
                if invalidate_de {
                    user.de_storage_prepared = false;
                }
            }
            for ((prepared_user, _), preparation) in &mut snapshot.user_volume_preparation {
                if *prepared_user == user_id {
                    if invalidate_de {
                        preparation.de_prepared = false;
                    }
                    if invalidate_ce {
                        preparation.ce_prepared = false;
                    }
                }
            }
            recompute_de_storage_preparation(snapshot);
            if invalidate_de || invalidate_ce {
                snapshot
                    .application_bind_app_data
                    .retain(|(receipt_user, _), _| *receipt_user != user_id);
            }
        });
    }

    /// Publishes vold's complete `getUnlockedUsers` result on StorageManager's existing Handler.
    /// Users omitted from the set are authoritatively locked; unknown IDs reject the entire
    /// generation instead of being silently retained as a second user registry.
    pub fn replace_unlocked_users(
        &self,
        unlocked_users: BTreeSet<u32>,
    ) -> Result<(), ProcessStorageError> {
        let mut mutable = lock_unpoisoned(&self.mutable);
        if !mutable.readiness.users {
            return Err(ProcessStorageError::DependencyNotReady(
                "UserManager user IDs",
            ));
        }
        if unlocked_users
            .iter()
            .any(|user_id| !mutable.users.contains_key(user_id))
        {
            return Err(ProcessStorageError::InvalidInput(
                "vold unlocked-user projection contains an unknown user".to_owned(),
            ));
        }
        let mut changed_users = BTreeSet::new();
        for (user_id, user) in &mut mutable.users {
            let unlocked = unlocked_users.contains(user_id);
            if user.key_unlocked != Some(unlocked) {
                changed_users.insert(*user_id);
            }
            user.key_unlocked = Some(unlocked);
        }
        mutable
            .application_bind_app_data
            .retain(|(user_id, _), _| !changed_users.contains(user_id));
        mutable.readiness.storage_keys = true;
        mutable.generation = mutable.generation.saturating_add(1);
        self.snapshots.publish(mutable.clone());
        Ok(())
    }

    /// Applies the post-IVold key result for one already-known user.
    ///
    /// API-34 updates `mLocalUnlockedUsers` immediately after the synchronous create/destroy
    /// transaction. Native Storage performs the equivalent update on its existing Handler. A
    /// newly-created partial user may not yet be in User's published roster; in that window the
    /// Vold producer's real unlocked-user set remains authoritative and the later complete
    /// known-user replay populates this snapshot instead of creating a second User record here.
    pub(crate) fn set_user_key_unlocked_if_known(
        &self,
        user_id: u32,
        unlocked: bool,
    ) -> Result<bool, ProcessStorageError> {
        let mut mutable = lock_unpoisoned(&self.mutable);
        if !mutable.readiness.users {
            return Err(ProcessStorageError::DependencyNotReady(
                "UserManager user IDs",
            ));
        }
        let Some(user) = mutable.users.get_mut(&user_id) else {
            // API-34 creates the key while the new UserInfo is still partial and before User's
            // final public roster update. VoldProducerState's actual mLocalUnlockedUsers set is
            // already authoritative; the complete snapshot will learn this user from the normal
            // known-users replay instead of inventing an early User record here.
            return Ok(false);
        };
        let changed = user.key_unlocked != Some(unlocked);
        user.key_unlocked = Some(unlocked);
        if changed {
            mutable
                .application_bind_app_data
                .retain(|(receipt_user, _), _| *receipt_user != user_id);
        }
        mutable.readiness.storage_keys = mutable
            .users
            .values()
            .all(|facts| facts.key_unlocked.is_some());
        mutable.generation = mutable.generation.saturating_add(1);
        self.snapshots.publish(mutable.clone());
        Ok(true)
    }

    /// Generation-checked return edge for User's combined Package-install snapshot.
    ///
    /// User obtained `key_unlocked` and `ce_storage_prepared` through
    /// [`UserPackageInstallStorageFactsAdapter`]. This method verifies those echoed values against
    /// the same still-current Storage generation, stores only User-owned running/unlocking facts,
    /// and never calls User. A concurrent Storage update or replayed User result fails closed.
    pub fn replace_install_user_facts(
        &self,
        facts: &PackageInstallUserFactsSnapshot,
    ) -> Result<(), ProcessStorageError> {
        if facts.storage_user_ids.len() != facts.lifecycle.len()
            || facts
                .storage_user_ids
                .iter()
                .zip(&facts.lifecycle)
                .any(|(user_id, lifecycle)| *user_id != lifecycle.user_id)
            || facts
                .storage_user_ids
                .windows(2)
                .any(|ids| ids[0] >= ids[1])
        {
            return Err(ProcessStorageError::InvalidInput(
                "User Package-install lifecycle does not exactly cover its Storage user IDs"
                    .to_owned(),
            ));
        }

        let mut mutable = lock_unpoisoned(&self.mutable);
        if mutable.generation != facts.generation.storage_generation {
            return Err(ProcessStorageError::StaleGeneration {
                expected: facts.generation.storage_generation,
                actual: mutable.generation,
            });
        }
        if !mutable.readiness.users || !mutable.readiness.storage_keys {
            return Err(ProcessStorageError::DependencyNotReady(
                "Storage Package-install user facts",
            ));
        }

        let mut replacement = BTreeMap::new();
        for lifecycle in &facts.lifecycle {
            let storage = mutable.users.get(&lifecycle.user_id).ok_or(
                ProcessStorageError::IncompleteUserFacts {
                    user_id: lifecycle.user_id,
                },
            )?;
            if storage.key_unlocked != Some(lifecycle.key_unlocked)
                || storage.ce_storage_prepared != lifecycle.ce_storage_prepared
            {
                return Err(ProcessStorageError::StaleGeneration {
                    expected: facts.generation.storage_generation,
                    actual: mutable.generation,
                });
            }
            replacement.insert(
                lifecycle.user_id,
                InstallUserLifecycleFacts {
                    running: lifecycle.running,
                    unlocking_or_unlocked: lifecycle.unlocking_or_unlocked,
                    key_unlocked: lifecycle.key_unlocked,
                },
            );
        }
        for (user_id, user) in &mut mutable.users {
            user.install_lifecycle = replacement.get(user_id).copied();
        }
        // This projection is complete for User's exact storage-reconciliation ID set. Users not
        // present are deliberately incomplete and an attempted AppData use fails per-user.
        mutable.readiness.install_users = true;
        mutable.generation = mutable.generation.saturating_add(1);
        self.snapshots.publish(mutable.clone());
        Ok(())
    }

    /// Publishes StorageManager's complete current mounted-writable private-volume UUID set.
    /// `None` is the internal private volume; non-empty strings identify adopted storage.
    pub fn replace_mounted_writable_private_volumes(
        &self,
        volumes: impl IntoIterator<Item = Option<String>>,
    ) -> Result<(), ProcessStorageError> {
        let mut replacement = BTreeSet::new();
        let mut order = Vec::new();
        for volume in volumes {
            if volume
                .as_deref()
                .map_or(false, |uuid| uuid.is_empty() || uuid.contains('/'))
            {
                return Err(ProcessStorageError::InvalidInput(
                    "private volume UUID is empty or contains a path separator".to_owned(),
                ));
            }
            if !replacement.insert(volume.clone()) {
                return Err(ProcessStorageError::InvalidInput(
                    "mounted private-volume projection contains a duplicate UUID".to_owned(),
                ));
            }
            order.push(volume);
        }
        if !replacement.contains(&None) {
            return Err(ProcessStorageError::InvalidInput(
                "mounted private-volume projection omitted internal storage".to_owned(),
            ));
        }
        self.mutate(move |snapshot| {
            snapshot.mounted_writable_private_volume_order = order;
            snapshot.mounted_writable_private_volumes = replacement;
            // A remount can reuse the UUID with a different filesystem identity. Until the
            // volume owner republishes st_dev facts and receipts are reverified, bind fails closed.
            snapshot.application_bind_private_volume_devices.clear();
            snapshot.application_data_volume_paths.clear();
            snapshot.application_bind_app_data.clear();
            snapshot.user_volume_preparation.clear();
            snapshot.readiness.private_volumes = true;
        });
        Ok(())
    }

    /// Publishes the live `st_dev` identity for the same mounted private-volume set. Integration
    /// obtains these facts from StorageManager/vold's opened volume roots; UUID strings alone are
    /// insufficient to authorize an AppData path receipt.
    pub fn replace_application_bind_private_volume_facts(
        &self,
        facts: Vec<ApplicationBindPrivateVolumeFacts>,
    ) -> Result<(), ProcessStorageError> {
        let mut mutable = lock_unpoisoned(&self.mutable);
        if !mutable.readiness.private_volumes {
            return Err(ProcessStorageError::DependencyNotReady(
                "StorageManager private volumes",
            ));
        }
        let mut replacement = BTreeMap::new();
        for fact in facts {
            if !valid_private_volume_uuid(fact.volume_uuid.as_deref())
                || fact.device == 0
                || !mutable
                    .mounted_writable_private_volumes
                    .contains(&fact.volume_uuid)
                || replacement
                    .insert(fact.volume_uuid.clone(), fact.device)
                    .is_some()
            {
                return Err(ProcessStorageError::InvalidInput(
                    "invalid or duplicate application-bind private-volume identity".to_owned(),
                ));
            }
        }
        if replacement.len() != mutable.mounted_writable_private_volumes.len() {
            return Err(ProcessStorageError::InvalidInput(
                "application-bind volume identities do not cover every mounted private volume"
                    .to_owned(),
            ));
        }
        mutable.application_bind_app_data.clear();
        mutable.application_data_volume_paths.clear();
        mutable.application_bind_private_volume_devices = replacement;
        mutable.generation = mutable.generation.saturating_add(1);
        self.snapshots.publish(mutable.clone());
        Ok(())
    }

    /// Invalidates volume mount facts immediately on Storage/vold reset. A stale adopted-volume
    /// UUID must never authorize post-commit AppData work.
    pub fn invalidate_mounted_private_volumes(&self) {
        self.mutate(|snapshot| {
            snapshot.readiness.private_volumes = false;
            snapshot.mounted_writable_private_volume_order.clear();
            snapshot.mounted_writable_private_volumes.clear();
            snapshot.application_bind_private_volume_devices.clear();
            snapshot.application_data_volume_paths.clear();
            snapshot.application_bind_app_data.clear();
            snapshot.user_volume_preparation.clear();
            for user in snapshot.users.values_mut() {
                user.de_storage_prepared = false;
            }
        });
    }

    /// Invalidates one private volume as soon as StorageManager observes eject/unmount/remove.
    /// A remount of the same UUID must republish the live root identity and new receipts.
    fn on_private_volume_unmounted(
        &self,
        volume_uuid: Option<String>,
    ) -> Result<(), ProcessStorageError> {
        if !valid_private_volume_uuid(volume_uuid.as_deref()) {
            return Err(ProcessStorageError::InvalidInput(
                "invalid private-volume UUID".to_owned(),
            ));
        }
        self.mutate(move |snapshot| {
            snapshot
                .mounted_writable_private_volume_order
                .retain(|mounted_volume_uuid| mounted_volume_uuid != &volume_uuid);
            snapshot
                .mounted_writable_private_volumes
                .remove(&volume_uuid);
            snapshot
                .application_bind_private_volume_devices
                .remove(&volume_uuid);
            snapshot.application_data_volume_paths.remove(&volume_uuid);
            snapshot
                .user_volume_preparation
                .retain(|(_, prepared_volume), _| prepared_volume != &volume_uuid);
            snapshot
                .application_bind_app_data
                .retain(|_, receipt| receipt.volume_uuid != volume_uuid);
            recompute_de_storage_preparation(snapshot);
            if volume_uuid.is_none() {
                snapshot.readiness.private_volumes = false;
            }
        });
        Ok(())
    }

    /// User stopping tears down that user's external-storage sessions before cleanup. Existing
    /// directory receipts are deliberately discarded so a later restart must verify them again.
    fn on_user_stopping(&self, user_id: u32) {
        self.mutate(move |snapshot| {
            if let Some(user) = snapshot.users.get_mut(&user_id) {
                user.fuse_mounted = false;
                user.install_lifecycle = None;
            }
            snapshot
                .application_bind_app_data
                .retain(|(receipt_user, _), _| *receipt_user != user_id);
            snapshot.readiness.install_users = false;
        });
    }

    pub fn on_user_removed(&self, user_id: u32) {
        self.mutate(move |snapshot| {
            snapshot.users.remove(&user_id);
            snapshot
                .user_volume_preparation
                .retain(|(prepared_user, _), _| *prepared_user != user_id);
            snapshot.readiness.storage_keys = snapshot
                .users
                .values()
                .all(|user| user.key_unlocked.is_some());
            snapshot.readiness.install_users = snapshot
                .users
                .values()
                .all(|user| user.install_lifecycle.is_some());
            Arc::make_mut(&mut snapshot.packages).remove_user(user_id);
            snapshot
                .application_bind_app_data
                .retain(|(package_user, _), _| *package_user != user_id);
            snapshot
                .app_ops
                .retain(|(uid, _), _| self::user_id(*uid) != user_id);
            snapshot
                .uid_app_ops
                .retain(|uid, _| self::user_id(*uid) != user_id);
            snapshot
                .package_installer_stages
                .retain(|_, stage| stage.user_id as u32 != user_id);
        });
    }

    /// Called after vold reconnect and emulated-volume replay has established the exact mounted
    /// set. CE `getUnlockedUsers` alone is not sufficient. Until this call, isolation queries fail
    /// closed as not ready.
    pub fn on_vold_reconnected(
        &self,
        fuse_mounted_users: BTreeSet<u32>,
    ) -> Result<(), ProcessStorageError> {
        let mut mutable = lock_unpoisoned(&self.mutable);
        if !mutable.readiness.users
            || fuse_mounted_users
                .iter()
                .any(|user_id| !mutable.users.contains_key(user_id))
        {
            return Err(ProcessStorageError::InvalidInput(
                "vold FUSE replay contains an unknown user".to_owned(),
            ));
        }
        for (user_id, user) in &mut mutable.users {
            user.fuse_mounted = fuse_mounted_users.contains(user_id);
        }
        mutable.readiness.vold = true;
        mutable.generation = mutable
            .generation
            .checked_add(1)
            .ok_or(ProcessStorageError::GenerationExhausted)?;
        self.snapshots.publish(mutable.clone());
        Ok(())
    }

    /// Vold death/reset invalidates FUSE readiness immediately; stale mounted=true facts must not
    /// reach a process start.
    pub fn on_vold_disconnected(&self) {
        self.mutate(|snapshot| {
            snapshot.readiness.vold = false;
            snapshot.readiness.private_volumes = false;
            // mLocalUnlockedUsers survives vold death/reset. Mount/preparation readiness is
            // invalidated independently; losing a daemon is not a user-key lock operation.
            snapshot.mounted_writable_private_volume_order.clear();
            snapshot.mounted_writable_private_volumes.clear();
            snapshot.application_bind_private_volume_devices.clear();
            snapshot.application_data_volume_paths.clear();
            snapshot.application_bind_app_data.clear();
            snapshot.user_volume_preparation.clear();
            for user in snapshot.users.values_mut() {
                user.fuse_mounted = false;
                user.de_storage_prepared = false;
            }
        });
    }

    /// Mirrors the emulated-volume transition. The returned action is executed by Integration on
    /// StorageManager's existing async worker, after releasing the owner lock.
    pub fn on_emulated_fuse_state(
        &self,
        user_id: u32,
        mounted_after_migration: bool,
    ) -> Result<Option<StorageRecoveryAction>, ProcessStorageError> {
        let mut mutable = lock_unpoisoned(&self.mutable);
        let user = mutable
            .users
            .get_mut(&user_id)
            .ok_or(ProcessStorageError::IncompleteUserFacts { user_id })?;
        user.fuse_mounted = mounted_after_migration;
        mutable.generation = mutable
            .generation
            .checked_add(1)
            .ok_or(ProcessStorageError::GenerationExhausted)?;
        self.snapshots.publish(mutable.clone());
        Ok(mounted_after_migration
            .then_some(StorageRecoveryAction::RemountPendingProcesses { user_id }))
    }

    /// Reconstructs Storage's complete stage authority from PackageInstaller's persisted sessions.
    /// Directory identities are opened and captured before the Storage snapshot lock is taken.
    pub fn replace_package_installer_stages(
        &self,
        stages: Vec<PackageInstallerStageRegistration>,
    ) -> Result<(), PackageInstallerStorageError> {
        let mut replacement = BTreeMap::new();
        for stage in stages {
            let facts = match package_installer_stage_facts(&stage) {
                Ok(facts) => facts,
                Err(error) => {
                    self.invalidate_package_installer_stages();
                    return Err(error);
                }
            };
            if replacement.insert(stage.session_id, facts).is_some() {
                self.invalidate_package_installer_stages();
                return Err(PackageInstallerStorageError::InvalidInput(format!(
                    "duplicate PackageInstaller stage for session {}",
                    stage.session_id
                )));
            }
        }
        self.mutate(move |snapshot| {
            snapshot.package_installer_stages = replacement;
            snapshot.readiness.package_installer_stages = true;
        });
        Ok(())
    }

    /// Adds a newly allocated stage after Storage has created it. No PackageInstaller lock may be
    /// held while the directory identity is probed.
    pub fn register_package_installer_stage(
        &self,
        stage: PackageInstallerStageRegistration,
    ) -> Result<(), PackageInstallerStorageError> {
        let session_id = stage.session_id;
        let facts = package_installer_stage_facts(&stage)?;
        let mut mutable = lock_unpoisoned(&self.mutable);
        if mutable.package_installer_stages.contains_key(&session_id) {
            return Err(PackageInstallerStorageError::InvalidInput(format!(
                "PackageInstaller stage already registered for session {session_id}"
            )));
        }
        mutable.package_installer_stages.insert(session_id, facts);
        mutable.generation = mutable.generation.saturating_add(1);
        self.snapshots.publish(mutable.clone());
        Ok(())
    }

    pub fn remove_package_installer_stage(&self, session_id: i32) {
        self.mutate(move |snapshot| {
            snapshot.package_installer_stages.remove(&session_id);
        });
    }

    /// Invalidates all stage handles after Storage's persisted-stage recovery is lost. Existing
    /// path strings are not treated as authority after this transition.
    pub fn invalidate_package_installer_stages(&self) {
        self.mutate(|snapshot| {
            snapshot.readiness.package_installer_stages = false;
            snapshot.package_installer_stages.clear();
        });
    }
}

const INSTALL_ALLOCATE_AGGRESSIVE: i32 = 0x0000_8000;
const STORAGE_ALLOCATE_AGGRESSIVE: i32 = 1;
const DATA_LOADER_STREAMING: i32 = 1;
const DATA_LOADER_INCREMENTAL: i32 = 2;
const INSTALLATION_LOCATION_DATA_APP: i32 = 0;
const REMOVE_MARKER_EXTENSION: &str = ".removed";
const APP_METADATA_FILE_NAME: &str = "app.metadata";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallerStageRegistration {
    pub session_id: i32,
    pub user_id: i32,
    pub stage: StageLocation,
    pub install_flags: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallerPackageSnapshot {
    pub generation: u64,
    /// Exact ApplicationInfo.scanSourceDir for the requested installed user package.
    pub installed_code_path: Option<String>,
    /// Package-validated DeviceConfig digester projection for all installed users.
    pub per_uid_read_timeouts: Vec<IncrementalPerUidReadTimeout>,
}

/// Package and DeviceConfig remain authoritative. The implementation must take one current
/// immutable Package snapshot per call; Storage never retains Package settings or parses
/// DeviceConfig configuration.
pub trait PackageInstallerPackageSource: Send + Sync {
    /// Returns code-path and timeout facts from one current Package snapshot. Storage invokes this
    /// again for every Incremental StartLoading generation; implementations must not session-cache
    /// the DeviceConfig projection.
    fn streaming_storage_snapshot(
        &self,
        user_id: i32,
        package_name: Option<&str>,
    ) -> Result<PackageInstallerPackageSnapshot, String>;
}

/// Existing StorageManager.allocateBytes authority. `fd` is borrowed only for this synchronous
/// call and `flags` uses StorageManager's allocation flag domain, not install flags.
pub trait PackageInstallerStageAllocator: Send + Sync {
    fn allocate_bytes(&self, fd: i32, bytes: i64, flags: i32) -> Result<(), String>;
}

#[derive(Clone)]
pub struct PackageInstallerStorageAdapter {
    mutable: Arc<Mutex<ProcessStorageSnapshot>>,
    snapshots: Arc<SnapshotCell>,
    packages: Arc<dyn PackageInstallerPackageSource>,
    allocator: Arc<dyn PackageInstallerStageAllocator>,
}

impl PackageInstallerStorageAdapter {
    pub fn new(
        storage: &ProcessStorageOwner,
        packages: Arc<dyn PackageInstallerPackageSource>,
        allocator: Arc<dyn PackageInstallerStageAllocator>,
    ) -> Self {
        Self {
            mutable: storage.mutable.clone(),
            snapshots: storage.snapshots.clone(),
            packages,
            allocator,
        }
    }

    fn prepare_storage_inputs(
        &self,
        session: &SessionInstallWork,
    ) -> Result<PackageInstallerStreamingStorageInputs, PackageInstallerStorageError> {
        let snapshot = self.snapshots.load();
        let stage = validate_package_installer_session(&snapshot, session)?;
        let (added_files, removed_files) = storage_installation_files(session)?;
        let stage_directory = match &stage.stage {
            StageLocation::Directory(path) => path.clone(),
            StageLocation::ExternalContainer(_) => {
                return Err(PackageInstallerStorageError::InvalidInput(
                    "DataLoader session requires a directory-backed stage".to_owned(),
                ))
            }
        };
        let (prepared_mode, mode) = match session.params.dataLoaderType {
            DATA_LOADER_STREAMING => (
                PackageInstallerPreparedMode::Regular,
                PackageInstallerStreamingStorageModeInputs::Regular,
            ),
            DATA_LOADER_INCREMENTAL => {
                let package_snapshot = self.package_snapshot(session)?;
                let inherited_code_parent =
                    self.inherited_code_parent(session, &package_snapshot)?;
                let inherited_directory_identity = inherited_code_parent
                    .as_deref()
                    .map(probe_stage_directory)
                    .transpose()?;
                let per_uid_read_timeouts = validated_per_uid_read_timeouts(&package_snapshot)?;
                (
                    PackageInstallerPreparedMode::Incremental {
                        package_name: session.params.appPackageName.clone(),
                        inherited_code_parent: inherited_code_parent.clone(),
                        inherited_directory_identity,
                    },
                    PackageInstallerStreamingStorageModeInputs::Incremental {
                        package_generation: package_snapshot.generation,
                        stage_directory,
                        inherited_code_parent,
                        per_uid_read_timeouts,
                    },
                )
            }
            kind => {
                return Err(PackageInstallerStorageError::InvalidInput(format!(
                    "unsupported DataLoader type {kind}"
                )))
            }
        };

        // Package/DeviceConfig and filesystem work above is deliberately lock-free. Revalidate
        // the exact session binding before publishing only the paths needed by later link calls.
        let mut mutable = lock_unpoisoned(&self.mutable);
        validate_package_installer_session(&mutable, session)?;
        mutable
            .package_installer_stages
            .get_mut(&session.session_id)
            .ok_or(PackageInstallerStorageError::UnknownStage {
                session_id: session.session_id,
            })?
            .prepared_mode = Some(prepared_mode);
        mutable.generation = mutable.generation.saturating_add(1);
        let storage_generation = mutable.generation;
        self.snapshots.publish(mutable.clone());

        Ok(PackageInstallerStreamingStorageInputs {
            storage_generation,
            session_id: session.session_id,
            user_id: session.user_id,
            added_files,
            removed_files,
            mode,
        })
    }

    pub fn require_user_storage_ready(
        &self,
        user_id: u32,
        require_ce: bool,
        require_fuse: bool,
    ) -> Result<PackageInstallerUserStorageReadiness, PackageInstallerStorageError> {
        let snapshot = self.snapshots.load();
        if !snapshot.readiness.users {
            return Err(PackageInstallerStorageError::DependencyNotReady(
                "UserManager/storage user recovery",
            ));
        }
        let user = snapshot
            .users
            .get(&user_id)
            .ok_or(PackageInstallerStorageError::IncompleteUserFacts { user_id })?;
        if require_ce && !user.ce_storage_prepared {
            return Err(PackageInstallerStorageError::DependencyNotReady(
                "credential-encrypted user storage",
            ));
        }
        if require_fuse && !snapshot.readiness.vold {
            return Err(PackageInstallerStorageError::DependencyNotReady(
                "vold/FUSE recovery",
            ));
        }
        if require_fuse && !user.fuse_mounted {
            return Err(PackageInstallerStorageError::DependencyNotReady(
                "emulated storage FUSE mount",
            ));
        }
        Ok(PackageInstallerUserStorageReadiness {
            storage_generation: snapshot.generation,
            user_id,
            ce_storage_prepared: user.ce_storage_prepared,
            fuse_mounted: user.fuse_mounted,
        })
    }

    fn inherited_code_parent(
        &self,
        session: &SessionInstallWork,
        package_snapshot: &PackageInstallerPackageSnapshot,
    ) -> Result<Option<String>, PackageInstallerStorageError> {
        let Some(package_name) = session.params.appPackageName.as_deref() else {
            if package_snapshot.installed_code_path.is_some() {
                return Err(PackageInstallerStorageError::InvalidInput(
                    "Package returned an installed code path for a new install".to_owned(),
                ));
            }
            return Ok(None);
        };
        if package_name.is_empty() {
            return Err(PackageInstallerStorageError::InvalidInput(
                "empty package name for Incremental inheritance".to_owned(),
            ));
        }
        let Some(code_path) = package_snapshot.installed_code_path.as_deref() else {
            return Ok(None);
        };
        validate_absolute_path(code_path, "installed package code path")?;
        let parent = Path::new(code_path).parent().ok_or_else(|| {
            PackageInstallerStorageError::InvalidInput(format!(
                "installed package code path {code_path} has no parent"
            ))
        })?;
        if parent == Path::new("/") {
            return Err(PackageInstallerStorageError::InvalidInput(
                "installed package code parent cannot be the filesystem root".to_owned(),
            ));
        }
        Ok(Some(parent.to_string_lossy().into_owned()))
    }

    fn package_snapshot(
        &self,
        session: &SessionInstallWork,
    ) -> Result<PackageInstallerPackageSnapshot, PackageInstallerStorageError> {
        let package_name = session.params.appPackageName.as_deref();
        if package_name == Some("") {
            return Err(PackageInstallerStorageError::InvalidInput(
                "empty package name for Incremental inheritance".to_owned(),
            ));
        }
        self.packages
            .streaming_storage_snapshot(session.user_id, package_name)
            .map_err(PackageInstallerStorageError::PackageSource)
    }

    fn write_stage_data(
        &self,
        session_id: i32,
        name: &str,
        offset_bytes: i64,
        length_bytes: i64,
        incoming_fd: i32,
    ) -> Result<(), PackageInstallerStorageError> {
        if offset_bytes < 0 || length_bytes < -1 || incoming_fd < 0 {
            return Err(PackageInstallerStorageError::InvalidInput(
                "invalid synchronous DataLoader write range or fd".to_owned(),
            ));
        }
        validate_ext_filename(name)?;
        let snapshot = self.snapshots.load();
        if !snapshot.readiness.package_installer_stages {
            return Err(PackageInstallerStorageError::DependencyNotReady(
                "PackageInstaller stage recovery",
            ));
        }
        let registered = snapshot
            .package_installer_stages
            .get(&session_id)
            .ok_or(PackageInstallerStorageError::UnknownStage { session_id })?;
        if registered.prepared_mode != Some(PackageInstallerPreparedMode::Regular) {
            return Err(PackageInstallerStorageError::DependencyNotReady(
                "regular DataLoader Storage preparation",
            ));
        }
        let (directory, (device, inode)) = match (&registered.stage, registered.directory_identity)
        {
            (StageLocation::Directory(path), Some(identity)) => (path, identity),
            _ => {
                return Err(PackageInstallerStorageError::InvalidInput(
                    "DataLoader cannot write an external-container stage".to_owned(),
                ))
            }
        };
        let directory = CString::new(directory.as_str()).map_err(|_| {
            PackageInstallerStorageError::InvalidInput("NUL in stage directory".to_owned())
        })?;
        let name = CString::new(name).map_err(|_| {
            PackageInstallerStorageError::InvalidInput("NUL in stage filename".to_owned())
        })?;
        let mode = if name.as_bytes() == APP_METADATA_FILE_NAME.as_bytes() {
            0o640
        } else {
            0o644
        };
        let mut target_fd = -1;
        let mut error = [0 as c_char; VOLD_ERROR_CAPACITY];
        let status = unsafe {
            native_storage_open_stage_file(
                directory.as_ptr(),
                device,
                inode,
                name.as_ptr(),
                mode,
                &mut target_fd,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status != 0 {
            return Err(PackageInstallerStorageError::Io(vold_error(status, &error)));
        }
        // SAFETY: the bridge returned a new owned descriptor on success.
        let target_fd = unsafe { OwnedFd::from_raw_fd(target_fd) };
        if length_bytes > 0 {
            let allocation_flags = if registered.install_flags & INSTALL_ALLOCATE_AGGRESSIVE != 0 {
                STORAGE_ALLOCATE_AGGRESSIVE
            } else {
                0
            };
            self.allocator
                .allocate_bytes(target_fd.as_raw_fd(), length_bytes, allocation_flags)
                .map_err(PackageInstallerStorageError::Allocation)?;
        }
        error.fill(0);
        let status = unsafe {
            native_storage_copy_stage_file(
                target_fd.as_raw_fd(),
                incoming_fd,
                offset_bytes,
                length_bytes,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(PackageInstallerStorageError::Io(vold_error(status, &error)))
        }
    }

    fn resolve_inherited_storage_link(
        &self,
        session_id: i32,
        relative_path: &str,
    ) -> Result<Option<PackageInstallerResolvedInheritedLink>, PackageInstallerStorageError> {
        validate_relative_path(relative_path, "Incremental inherited file")?;
        let snapshot = self.snapshots.load();
        if !snapshot.readiness.package_installer_stages {
            return Err(PackageInstallerStorageError::DependencyNotReady(
                "PackageInstaller stage recovery",
            ));
        }
        let stage = snapshot
            .package_installer_stages
            .get(&session_id)
            .ok_or(PackageInstallerStorageError::UnknownStage { session_id })?;
        let destination = match &stage.stage {
            StageLocation::Directory(path) => path,
            StageLocation::ExternalContainer(_) => {
                return Err(PackageInstallerStorageError::InvalidInput(
                    "Incremental link requires a directory-backed stage".to_owned(),
                ))
            }
        };
        let Some(PackageInstallerPreparedMode::Incremental {
            package_name: _,
            inherited_code_parent,
            inherited_directory_identity,
        }) = &stage.prepared_mode
        else {
            return Err(PackageInstallerStorageError::DependencyNotReady(
                "Incremental Storage preparation",
            ));
        };
        let Some(source) = inherited_code_parent else {
            return Ok(None);
        };
        let expected_identity = inherited_directory_identity.ok_or_else(|| {
            PackageInstallerStorageError::InvalidInput(
                "inherited code directory has no captured identity".to_owned(),
            )
        })?;
        validate_absolute_path(source, "Incremental inherited source base")?;
        validate_absolute_path(destination, "Incremental stage destination base")?;
        if probe_stage_directory(source)? != expected_identity {
            return Err(PackageInstallerStorageError::StalePath {
                description: "Incremental inherited source base",
            });
        }
        Ok(Some(PackageInstallerResolvedInheritedLink {
            relative_path: relative_path.to_owned(),
            from_base: source.clone(),
            to_base: destination.clone(),
        }))
    }
}

impl PackageInstallerStreamingStorage for PackageInstallerStorageAdapter {
    fn prepare_inputs(
        &self,
        session: &SessionInstallWork,
    ) -> Result<PackageInstallerStreamingStorageInputs, String> {
        self.prepare_storage_inputs(session)
            .map_err(|error| error.to_string())
    }

    fn write_data(
        &self,
        session_id: i32,
        name: &str,
        offset_bytes: i64,
        length_bytes: i64,
        fd: &binder::ParcelFileDescriptor,
    ) -> Result<(), String> {
        self.write_stage_data(session_id, name, offset_bytes, length_bytes, fd.as_raw_fd())
            .map_err(|error| error.to_string())
    }

    fn resolve_inherited_link(
        &self,
        session_id: i32,
        relative_path: &str,
    ) -> Result<Option<PackageInstallerResolvedInheritedLink>, String> {
        self.resolve_inherited_storage_link(session_id, relative_path)
            .map_err(|error| error.to_string())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageInstallerUserStorageReadiness {
    pub storage_generation: u64,
    pub user_id: u32,
    pub ce_storage_prepared: bool,
    pub fuse_mounted: bool,
}

fn package_installer_stage_facts(
    registration: &PackageInstallerStageRegistration,
) -> Result<PackageInstallerStageFacts, PackageInstallerStorageError> {
    if registration.session_id <= 0 || registration.user_id < 0 {
        return Err(PackageInstallerStorageError::InvalidInput(
            "invalid PackageInstaller session or user ID".to_owned(),
        ));
    }
    let directory_identity = match &registration.stage {
        StageLocation::Directory(path) => {
            validate_absolute_path(path, "PackageInstaller stage")?;
            Some(probe_stage_directory(path)?)
        }
        StageLocation::ExternalContainer(container_id) => {
            validate_ext_filename(container_id)?;
            None
        }
    };
    Ok(PackageInstallerStageFacts {
        user_id: registration.user_id,
        stage: registration.stage.clone(),
        install_flags: registration.install_flags,
        directory_identity,
        prepared_mode: None,
    })
}

fn validate_package_installer_session<'a>(
    snapshot: &'a ProcessStorageSnapshot,
    session: &SessionInstallWork,
) -> Result<&'a PackageInstallerStageFacts, PackageInstallerStorageError> {
    if !snapshot.readiness.package_installer_stages {
        return Err(PackageInstallerStorageError::DependencyNotReady(
            "PackageInstaller stage recovery",
        ));
    }
    let registered = snapshot
        .package_installer_stages
        .get(&session.session_id)
        .ok_or(PackageInstallerStorageError::UnknownStage {
            session_id: session.session_id,
        })?;
    if registered.user_id != session.user_id {
        return Err(PackageInstallerStorageError::InvalidInput(format!(
            "session {} stage belongs to user {}, not {}",
            session.session_id, registered.user_id, session.user_id
        )));
    }
    if session.stage.as_ref() != Some(&registered.stage) {
        return Err(PackageInstallerStorageError::StageMismatch {
            session_id: session.session_id,
        });
    }
    Ok(registered)
}

fn storage_installation_files(
    session: &SessionInstallWork,
) -> Result<(Vec<PackageInstallerStreamingStorageFile>, Vec<String>), PackageInstallerStorageError>
{
    let mut raw_names = BTreeSet::new();
    let mut output_names = BTreeSet::new();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    for file in &session.files {
        validate_ext_filename(&file.name)?;
        if !raw_names.insert((file.location, file.name.clone())) {
            return Err(PackageInstallerStorageError::InvalidInput(format!(
                "duplicate DataLoader file {}",
                file.name
            )));
        }
        if session.params.dataLoaderType == DATA_LOADER_STREAMING
            && file.location != INSTALLATION_LOCATION_DATA_APP
        {
            return Err(PackageInstallerStorageError::InvalidInput(format!(
                "regular streaming file {} is outside /data/app",
                file.name
            )));
        }
        if let Some(name) = file.name.strip_suffix(REMOVE_MARKER_EXTENSION) {
            validate_ext_filename(name)?;
            if !output_names.insert(name.to_owned()) {
                return Err(PackageInstallerStorageError::InvalidInput(format!(
                    "duplicate DataLoader output {name}"
                )));
            }
            removed.push(name.to_owned());
        } else {
            if file.location != INSTALLATION_LOCATION_DATA_APP {
                return Err(PackageInstallerStorageError::InvalidInput(format!(
                    "Incremental file {} is outside /data/app",
                    file.name
                )));
            }
            if file.lengthBytes < 0 {
                return Err(PackageInstallerStorageError::InvalidInput(format!(
                    "negative DataLoader file length for {}",
                    file.name
                )));
            }
            if !output_names.insert(file.name.clone()) {
                return Err(PackageInstallerStorageError::InvalidInput(format!(
                    "duplicate DataLoader output {}",
                    file.name
                )));
            }
            added.push(PackageInstallerStreamingStorageFile {
                name: file.name.clone(),
                length_bytes: file.lengthBytes,
                metadata: file.metadata.clone(),
                signature: file.signature.clone(),
            });
        }
    }
    Ok((added, removed))
}

fn validated_per_uid_read_timeouts(
    snapshot: &PackageInstallerPackageSnapshot,
) -> Result<Vec<IncrementalPerUidReadTimeout>, PackageInstallerStorageError> {
    for timeout in &snapshot.per_uid_read_timeouts {
        if timeout.uid < 0
            || timeout.min_time_us < 0
            || timeout.min_time_us > timeout.min_pending_time_us
            || timeout.min_pending_time_us > timeout.max_pending_time_us
        {
            return Err(PackageInstallerStorageError::InvalidInput(format!(
                "Package returned invalid Incremental timeout for UID {}",
                timeout.uid
            )));
        }
    }
    Ok(snapshot.per_uid_read_timeouts.clone())
}

fn validate_ext_filename(name: &str) -> Result<(), PackageInstallerStorageError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.len() > 255
        || name.as_bytes().contains(&b'/')
        || name.as_bytes().contains(&b'\\')
    {
        return Err(PackageInstallerStorageError::InvalidInput(format!(
            "invalid ext4 filename {name:?}"
        )));
    }
    if name.as_bytes().contains(&0) {
        return Err(PackageInstallerStorageError::InvalidInput(
            "NUL in ext4 filename".to_owned(),
        ));
    }
    Ok(())
}

fn validate_relative_path(
    path: &str,
    description: &str,
) -> Result<(), PackageInstallerStorageError> {
    if path.is_empty()
        || path.as_bytes().contains(&0)
        || path.contains("//")
        || path.ends_with('/')
        || Path::new(path).is_absolute()
    {
        return Err(PackageInstallerStorageError::InvalidInput(format!(
            "{description} is not a valid relative path"
        )));
    }
    for component in Path::new(path).components() {
        match component {
            Component::Normal(name) if name.as_bytes().len() <= 255 => {}
            _ => {
                return Err(PackageInstallerStorageError::InvalidInput(format!(
                    "{description} is not normalized"
                )))
            }
        }
    }
    Ok(())
}

fn validate_absolute_path(
    path: &str,
    description: &str,
) -> Result<(), PackageInstallerStorageError> {
    if path.as_bytes().contains(&0) || !Path::new(path).is_absolute() {
        return Err(PackageInstallerStorageError::InvalidInput(format!(
            "{description} is not a valid absolute path"
        )));
    }
    if path.contains("//") || path.ends_with('/') {
        return Err(PackageInstallerStorageError::InvalidInput(format!(
            "{description} is not normalized"
        )));
    }
    let mut saw_root = false;
    for component in Path::new(path).components() {
        match component {
            Component::RootDir if !saw_root => saw_root = true,
            Component::Normal(name) if saw_root && name.as_bytes().len() <= 255 => {}
            _ => {
                return Err(PackageInstallerStorageError::InvalidInput(format!(
                    "{description} is not normalized"
                )))
            }
        }
    }
    if !saw_root || path == "/" {
        return Err(PackageInstallerStorageError::InvalidInput(format!(
            "{description} cannot be the filesystem root"
        )));
    }
    Ok(())
}

fn probe_stage_directory(path: &str) -> Result<(u64, u64), PackageInstallerStorageError> {
    let path = CString::new(path).map_err(|_| {
        PackageInstallerStorageError::InvalidInput("NUL in stage directory".to_owned())
    })?;
    let mut device = 0;
    let mut inode = 0;
    let mut error = [0 as c_char; VOLD_ERROR_CAPACITY];
    let status = unsafe {
        native_storage_probe_stage_directory(
            path.as_ptr(),
            &mut device,
            &mut inode,
            error.as_mut_ptr(),
            error.len(),
        )
    };
    if status != 0 {
        Err(PackageInstallerStorageError::Io(vold_error(status, &error)))
    } else if inode == 0 {
        Err(PackageInstallerStorageError::InvalidInput(
            "stage directory has no stable inode".to_owned(),
        ))
    } else {
        Ok((device, inode))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StorageCheckpointStatus {
    pub supported: bool,
    pub needed: bool,
}

/// Lock-free Storage-side client of vold's mature checkpoint owner. Callers perform these methods
/// on their existing owner Handler after releasing PackageInstaller/Storage locks.
#[derive(Clone, Copy, Debug, Default)]
pub struct VoldCheckpointClient;

impl VoldCheckpointClient {
    pub fn ensure_ready(&self) -> Result<(), VoldProcessStorageError> {
        checkpoint_unit_call(|error, size| unsafe { native_storage_vold_ping(error, size) })
    }

    pub fn status(&self) -> Result<StorageCheckpointStatus, VoldProcessStorageError> {
        Ok(StorageCheckpointStatus {
            supported: self.supports()?,
            needed: self.needs()?,
        })
    }

    pub fn supports(&self) -> Result<bool, VoldProcessStorageError> {
        let mut error = [0 as c_char; VOLD_ERROR_CAPACITY];
        let mut supported = 0;
        let status = unsafe {
            native_storage_supports_checkpoint(&mut supported, error.as_mut_ptr(), error.len())
        };
        if status != 0 {
            return Err(vold_error(status, &error));
        }
        Ok(supported != 0)
    }

    /// This live call deliberately reaches vold even when `supports()` returned false, matching
    /// StagingManager recovery and preserving vold's first-query boot behavior.
    pub fn needs(&self) -> Result<bool, VoldProcessStorageError> {
        let mut error = [0 as c_char; VOLD_ERROR_CAPACITY];
        let mut needed = 0;
        let status = unsafe {
            native_storage_needs_checkpoint(&mut needed, error.as_mut_ptr(), error.len())
        };
        if status != 0 {
            return Err(vold_error(status, &error));
        }
        Ok(needed != 0)
    }

    pub fn start(&self, retries: i32) -> Result<(), VoldProcessStorageError> {
        checkpoint_unit_call(|error, size| unsafe {
            native_storage_start_checkpoint(retries, error, size)
        })
    }

    pub fn commit(&self) -> Result<(), VoldProcessStorageError> {
        checkpoint_unit_call(|error, size| unsafe { native_storage_commit_checkpoint(error, size) })
    }

    pub fn abort(&self, message: &str, retry: bool) -> Result<(), VoldProcessStorageError> {
        let message = CString::new(message).map_err(|_| VoldProcessStorageError {
            status: -22,
            message: "checkpoint abort message contains an embedded NUL".to_owned(),
        })?;
        if message.as_bytes().is_empty() {
            return Err(VoldProcessStorageError {
                status: -22,
                message: "checkpoint abort message is empty".to_owned(),
            });
        }
        checkpoint_unit_call(|error, size| unsafe {
            native_storage_abort_checkpoint(message.as_ptr(), i32::from(retry), error, size)
        })
    }
}

fn checkpoint_unit_call(
    call: impl FnOnce(*mut c_char, usize) -> i32,
) -> Result<(), VoldProcessStorageError> {
    let mut error = [0 as c_char; VOLD_ERROR_CAPACITY];
    let status = call(error.as_mut_ptr(), error.len());
    if status == 0 {
        Ok(())
    } else {
        Err(vold_error(status, &error))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageInstallerStorageError {
    DependencyNotReady(&'static str),
    InvalidInput(String),
    UnknownStage { session_id: i32 },
    StageMismatch { session_id: i32 },
    StalePath { description: &'static str },
    IncompleteUserFacts { user_id: u32 },
    PackageSource(String),
    Allocation(String),
    Io(VoldProcessStorageError),
}

impl fmt::Display for PackageInstallerStorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DependencyNotReady(owner) => write!(formatter, "{owner} is not ready"),
            Self::InvalidInput(message) => formatter.write_str(message),
            Self::UnknownStage { session_id } => {
                write!(
                    formatter,
                    "unknown PackageInstaller stage for session {session_id}"
                )
            }
            Self::StageMismatch { session_id } => write!(
                formatter,
                "PackageInstaller stage mismatch for session {session_id}"
            ),
            Self::StalePath { description } => {
                write!(formatter, "{description} was replaced after validation")
            }
            Self::IncompleteUserFacts { user_id } => {
                write!(formatter, "storage facts for user {user_id} are incomplete")
            }
            Self::PackageSource(message) => {
                write!(
                    formatter,
                    "Package/DeviceConfig facts unavailable: {message}"
                )
            }
            Self::Allocation(message) => write!(formatter, "stage allocation failed: {message}"),
            Self::Io(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for PackageInstallerStorageError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessIsolationRequest {
    pub start_uid: u32,
    pub package_uid: u32,
    pub user_id: u32,
    pub package_name: String,
    pub sdk_sandbox_client_package: Option<String>,
    pub isolated: bool,
    pub sdk_sandbox: bool,
    pub app_data_directory_isolation_enabled: bool,
    pub mount_external: i32,
    /// True for WebView/app-zygote children, whose parent already owns the namespace setup.
    pub preisolated_parent: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppDataInfo {
    pub package_name: String,
    pub volume_uuid: Option<String>,
    pub ce_data_inode: u64,
    pub uid: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StorageAppDir {
    pub package_name: String,
    pub app_uid: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessIsolationProfile {
    pub generation: u64,
    pub package_data: Vec<AppDataInfo>,
    pub allowlisted_data: Vec<AppDataInfo>,
    pub bind_mount_app_data_dirs: bool,
    pub bind_mount_app_storage_dirs: bool,
    pub bind_mount_pending: bool,
    /// Passed to vold `ensureAppDirsCreated` after process creation, never while holding AMS lock.
    pub prepare_storage_dirs: Vec<StorageAppDir>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageRecoveryAction {
    /// Ask AMS for its pending PID/package map outside both owners' locks, then invoke vold
    /// `remountAppStorageDirs` for the Package-owned shared-UID membership of each entry.
    RemountPendingProcesses { user_id: u32 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppOpStorageAction {
    /// Mirrors StorageManagerInternal's `killUid` request. Integration preserves the original
    /// AppOps reason string and performs the AMS call outside owner locks.
    KillUid { uid: u32, op: StorageAppOp },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingProcessStorageMount {
    pub uid: u32,
    pub pid: i32,
    /// PackageManager's current shared-UID membership for the process package.
    pub packages: Vec<String>,
}

/// Narrow client for the existing vold authority. Every method performs Binder work and therefore
/// must run after releasing AMS and StorageManager locks, on StorageManager's existing worker.
#[derive(Clone, Copy, Debug, Default)]
pub struct VoldProcessStorageClient;

impl VoldProcessStorageClient {
    pub fn prepare_storage_dirs(
        &self,
        user_id: u32,
        directories: &[StorageAppDir],
    ) -> Result<(), VoldProcessStorageError> {
        for directory in directories {
            let package_name = CString::new(directory.package_name.as_str()).map_err(|_| {
                VoldProcessStorageError {
                    status: -22,
                    message: format!(
                        "package {} contains an embedded NUL",
                        directory.package_name
                    ),
                }
            })?;
            let mut error = [0 as c_char; VOLD_ERROR_CAPACITY];
            // SAFETY: pointers remain valid for the synchronous C++/Binder call; the error buffer
            // is writable for its declared length and the bridge always NUL terminates it.
            let status = unsafe {
                native_storage_ensure_app_dirs_created(
                    user_id,
                    package_name.as_ptr(),
                    directory.app_uid,
                    error.as_mut_ptr(),
                    error.len(),
                )
            };
            if status != 0 {
                return Err(vold_error(status, &error));
            }
        }
        Ok(())
    }

    pub fn remount_pending_process(
        &self,
        process: &PendingProcessStorageMount,
    ) -> Result<(), VoldProcessStorageError> {
        let package_names: Result<Vec<_>, _> = process
            .packages
            .iter()
            .map(|package| CString::new(package.as_str()))
            .collect();
        let package_names = package_names.map_err(|_| VoldProcessStorageError {
            status: -22,
            message: "storage remount package contains an embedded NUL".to_owned(),
        })?;
        let package_pointers: Vec<_> = package_names
            .iter()
            .map(|package| package.as_ptr())
            .collect();
        let mut error = [0 as c_char; VOLD_ERROR_CAPACITY];
        // SAFETY: the CString vector and pointer array outlive the synchronous C++/Binder call;
        // the error buffer is writable and the bridge validates PID and package count.
        let status = unsafe {
            native_storage_remount_app_storage_dirs(
                process.uid,
                process.pid,
                package_pointers.as_ptr(),
                package_pointers.len(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(vold_error(status, &error))
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VoldProcessStorageError {
    pub status: i32,
    pub message: String,
}

impl fmt::Display for VoldProcessStorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "vold process-storage failure {}: {}",
            self.status, self.message
        )
    }
}

impl std::error::Error for VoldProcessStorageError {}

fn vold_error(status: i32, error: &[c_char]) -> VoldProcessStorageError {
    // SAFETY: the fixed buffer is zero-initialized and the bridge uses snprintf when writing it.
    let message = unsafe { CStr::from_ptr(error.as_ptr()) }
        .to_string_lossy()
        .into_owned();
    VoldProcessStorageError { status, message }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProcessStorageError {
    DependencyNotReady(&'static str),
    InvalidInput(String),
    IncompletePackageFacts { uid: u32, package_name: String },
    UnknownPackage { user_id: u32, package_name: String },
    CeDataInodeUnavailable { user_id: u32, package_name: String },
    AppDataPathReceiptUnavailable { user_id: u32, package_name: String },
    VolumeUnavailable(Option<String>),
    PathVerification(String),
    IncompleteUserFacts { user_id: u32 },
    StalePackageGeneration { expected: u64, actual: u64 },
    StaleGeneration { expected: u64, actual: u64 },
    GenerationExhausted,
}

impl fmt::Display for ProcessStorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DependencyNotReady(owner) => write!(formatter, "{owner} facts are not ready"),
            Self::InvalidInput(message) => formatter.write_str(message),
            Self::IncompletePackageFacts { uid, package_name } => write!(
                formatter,
                "PackageManager facts for {package_name}/{uid} are incomplete"
            ),
            Self::UnknownPackage {
                user_id,
                package_name,
            } => write!(
                formatter,
                "unknown package {package_name} for user {user_id}"
            ),
            Self::CeDataInodeUnavailable {
                user_id,
                package_name,
            } => write!(
                formatter,
                "CE data inode for {package_name} user {user_id} is unavailable"
            ),
            Self::AppDataPathReceiptUnavailable {
                user_id,
                package_name,
            } => write!(
                formatter,
                "verified app-data paths for {package_name} user {user_id} are unavailable"
            ),
            Self::VolumeUnavailable(volume_uuid) => write!(
                formatter,
                "private volume {:?} is unavailable for application app data",
                volume_uuid
            ),
            Self::PathVerification(message) => formatter.write_str(message),
            Self::IncompleteUserFacts { user_id } => {
                write!(formatter, "storage facts for user {user_id} are incomplete")
            }
            Self::StalePackageGeneration { expected, actual } => write!(
                formatter,
                "PackageManager generation {expected} does not match Storage's attached generation {actual}"
            ),
            Self::StaleGeneration { expected, actual } => write!(
                formatter,
                "Storage generation changed from {expected} to {actual}"
            ),
            Self::GenerationExhausted => formatter.write_str("Storage generation is exhausted"),
        }
    }
}

impl std::error::Error for ProcessStorageError {}

#[cfg(test)]
mod package_install_user_storage_tests {
    use super::*;
    use crate::native_user_package_install_user_facts::{
        PackageInstallUserFactsGeneration, PackageInstallUserLifecycleFact,
    };

    fn combined_snapshot(
        storage_generation: u64,
        lifecycle: Vec<PackageInstallUserLifecycleFact>,
    ) -> PackageInstallUserFactsSnapshot {
        let storage_user_ids = lifecycle.iter().map(|fact| fact.user_id).collect();
        PackageInstallUserFactsSnapshot {
            generation: PackageInstallUserFactsGeneration {
                user_generation: 17,
                storage_generation,
            },
            valid_user_ids: vec![0, 10],
            user_ids_including_pre_created: vec![0, 10],
            storage_user_ids,
            target_user_ids: vec![0],
            users: Vec::new(),
            lifecycle,
        }
    }

    #[test]
    fn storage_adapter_is_single_generation_and_stopping_unlocked_is_legal() {
        let (owner, snapshot) = ProcessStorageOwner::new(ProcessStorageConfig::default());
        owner.replace_known_users([0, 10]);
        owner.replace_unlocked_users(BTreeSet::from([0])).unwrap();
        owner.mark_ce_storage_prepared(0);

        let storage = snapshot
            .package_install_user_storage_facts_adapter()
            .package_install_user_storage_facts(&[0, 10])
            .unwrap();
        assert_eq!(
            storage.users,
            vec![
                PackageInstallStorageUserFacts {
                    user_id: 0,
                    key_unlocked: true,
                    ce_storage_prepared: true,
                },
                PackageInstallStorageUserFacts {
                    user_id: 10,
                    key_unlocked: false,
                    ce_storage_prepared: false,
                },
            ]
        );

        owner
            .replace_install_user_facts(&combined_snapshot(
                storage.generation,
                vec![
                    PackageInstallUserLifecycleFact {
                        user_id: 0,
                        running: false,
                        unlocking_or_unlocked: true,
                        key_unlocked: true,
                        ce_storage_prepared: true,
                    },
                    PackageInstallUserLifecycleFact {
                        user_id: 10,
                        running: false,
                        unlocking_or_unlocked: false,
                        key_unlocked: false,
                        ce_storage_prepared: false,
                    },
                ],
            ))
            .unwrap();
        let facts = snapshot.app_data_facts();
        let stopping = facts.users.get(&0).unwrap();
        assert!(!stopping.running);
        assert!(stopping.unlocking_or_unlocked);
        assert!(stopping.key_unlocked);
        owner.on_vold_disconnected();
        let after_death = snapshot
            .package_install_user_storage_facts_adapter()
            .package_install_user_storage_facts(&[0, 10])
            .unwrap();
        assert_ne!(after_death.generation, storage.generation);
        assert!(after_death.users[0].key_unlocked);
        // Original mCeStoragePreparedUsers is not cleared by a vold disconnect.
        assert!(after_death.users[0].ce_storage_prepared);
        assert!(!after_death.users[1].key_unlocked);
    }

    #[test]
    fn unknown_user_and_cross_generation_return_edges_fail_closed() {
        let (owner, snapshot) = ProcessStorageOwner::new(ProcessStorageConfig::default());
        owner.replace_known_users([0]);
        owner.replace_unlocked_users(BTreeSet::from([0])).unwrap();
        let adapter = snapshot.package_install_user_storage_facts_adapter();
        assert!(matches!(
            adapter.package_install_user_storage_facts(&[1]),
            Err(ProcessStorageError::IncompleteUserFacts { user_id: 1 })
        ));

        let storage = adapter.package_install_user_storage_facts(&[0]).unwrap();
        owner.mark_ce_storage_prepared(0);
        let stale = combined_snapshot(
            storage.generation,
            vec![PackageInstallUserLifecycleFact {
                user_id: 0,
                running: true,
                unlocking_or_unlocked: true,
                key_unlocked: true,
                ce_storage_prepared: false,
            }],
        );
        assert!(matches!(
            owner.replace_install_user_facts(&stale),
            Err(ProcessStorageError::StaleGeneration { .. })
        ));
    }
}

#[cfg(test)]
mod application_bind_storage_tests {
    use super::*;

    const PACKAGE_UID: u32 = 1_010_042;
    const PACKAGE_GENERATION: u64 = 17;

    fn metadata(inode: u64) -> ApplicationBindAppDataPathMetadata {
        ApplicationBindAppDataPathMetadata {
            device: 7,
            inode,
            uid: PACKAGE_UID,
            gid: PACKAGE_UID,
            mode: 0o700,
            selinux_label: "u:object_r:app_data_file:s0:c1,c2".to_owned(),
        }
    }

    fn receipt(resolution_storage_generation: u64) -> VerifiedApplicationBindAppDataPathReceipt {
        VerifiedApplicationBindAppDataPathReceipt {
            volume_uuid: None,
            package_name: "com.example".to_owned(),
            user_id: 10,
            package_uid: PACKAGE_UID,
            ce_data_inode: 101,
            credential_protected_data_dir: "/owner/ce/10/com.example".to_owned(),
            device_protected_data_dir: "/owner/de/10/com.example".to_owned(),
            credential_protected_metadata: Some(metadata(101)),
            device_protected_metadata: metadata(102),
            verification_nonce: 1,
            resolution_storage_generation,
            storage_generation: 0,
        }
    }

    fn request() -> ApplicationBindStorageRequest {
        ApplicationBindStorageRequest {
            package_generation: PACKAGE_GENERATION,
            package_name: "com.example".to_owned(),
            user_id: 10,
            process_uid: PACKAGE_UID,
            package_uid: PACKAGE_UID,
            volume_uuid: None,
            default_to_device_protected_storage: false,
            app_data_allowed: true,
        }
    }

    fn package_facts(ce_data_inode: u64) -> Vec<UidProcessStorageFacts> {
        vec![UidProcessStorageFacts {
            uid: PACKAGE_UID,
            packages: BTreeMap::from([(
                "com.example".to_owned(),
                PackageProcessStorageFacts {
                    package_name: "com.example".to_owned(),
                    uid: PACKAGE_UID,
                    installed: true,
                    instant_app: false,
                    signed_with_platform_key: false,
                    no_app_data_storage: false,
                    volume_uuid: None,
                    ce_data_inode,
                },
            )]),
        }]
    }

    fn ready_owner() -> (ProcessStorageOwner, ProcessStorageSnapshotAdapter) {
        let (owner, adapter) = ProcessStorageOwner::new(ProcessStorageConfig::default());
        owner
            .replace_package_facts(PACKAGE_GENERATION, package_facts(101))
            .unwrap();
        owner.replace_known_users([10]);
        owner.replace_unlocked_users(BTreeSet::from([10])).unwrap();
        owner
            .replace_mounted_writable_private_volumes([None])
            .unwrap();
        owner.mark_de_storage_prepared(10);
        owner.mark_ce_storage_prepared(10);
        // markCeStoragePrepared adds only the original user set. Per-volume data preparation
        // is a separate actual effect, supplied explicitly by this existing bind fixture.
        owner.complete_user_data_preparer_batch(StorageUserDataPreparerBatchCompletion {
            operation: StorageUserDataPreparerBatchOperation::Prepare {
                user_id: 10, requested_storage_flags: STORAGE_FLAG_CE,
            },
            status: StorageUserDataPreparerBatchStatus::Complete,
            volumes: vec![StorageUserVolumeBatchResult {
                user_id: 10, volume_uuid: None,
                de: StorageUserStorageFlagOutcome::Unchanged,
                ce: StorageUserStorageFlagOutcome::Prepared,
            }],
        }).unwrap();
        owner
            .replace_application_bind_private_volume_facts(vec![
                ApplicationBindPrivateVolumeFacts {
                    volume_uuid: None,
                    device: 7,
                },
            ])
            .unwrap();
        owner.mutate(|snapshot| {
            snapshot.application_data_volume_paths.insert(
                None,
                VerifiedApplicationDataVolumePaths {
                    data_root: "/owner".to_owned(),
                    credential_protected_root: "/owner/ce".to_owned(),
                    device_protected_root: "/owner/de".to_owned(),
                    device: 7,
                },
            );
        });
        (owner, adapter)
    }

    #[test]
    fn verified_receipt_projects_paths_and_generation() {
        let (owner, adapter) = ready_owner();
        let generation = owner
            .publish_application_bind_app_data_receipt(receipt(adapter.generation()))
            .unwrap();
        let snapshot = adapter
            .application_bind_storage_snapshot(&request())
            .unwrap();
        assert_eq!(snapshot.package_generation, PACKAGE_GENERATION);
        assert_eq!(snapshot.storage_generation, generation);
        assert_eq!(snapshot.data_dir, "/owner/ce/10/com.example");
        assert!(snapshot.app_data_paths_verified);
        assert!(snapshot.credential_encrypted_storage_unlocked);
        assert!(snapshot.credential_protected_data_prepared);
        assert!(snapshot.device_protected_data_prepared);
        assert!(adapter.is_application_bind_storage_current(generation));
    }

    #[test]
    fn environment_owner_builds_user_package_paths_without_consumer_path_input() {
        assert_eq!(
            resolved_package_data_path("/owner/ce", 10, "com.example").unwrap(),
            "/owner/ce/10/com.example"
        );
        assert!(resolved_package_data_path("/owner/ce", 10, "../escape").is_err());
        assert!(resolved_package_data_path("/owner/ce/..", 10, "com.example").is_err());
    }

    #[test]
    fn key_and_clear_transitions_make_old_generation_stale() {
        let (owner, adapter) = ready_owner();
        let generation = owner
            .publish_application_bind_app_data_receipt(receipt(adapter.generation()))
            .unwrap();
        owner.replace_unlocked_users(BTreeSet::new()).unwrap();
        assert!(!adapter.is_application_bind_storage_current(generation));
        let locked = adapter
            .application_bind_storage_snapshot(&request())
            .unwrap();
        assert!(!locked.credential_encrypted_storage_unlocked);

        owner.invalidate_application_bind_app_data(10, "com.example");
        assert!(matches!(
            adapter.application_bind_storage_snapshot(&request()),
            Err(ProcessStorageError::AppDataPathReceiptUnavailable { .. })
        ));
    }

    #[test]
    fn locked_ce_structural_receipt_requires_live_metadata_after_unlock() {
        let (owner, adapter) = ready_owner();
        owner.replace_unlocked_users(BTreeSet::new()).unwrap();
        owner.invalidate_user_storage_preparation(10, false, true);
        owner
            .replace_package_facts(PACKAGE_GENERATION + 1, package_facts(0))
            .unwrap();
        let mut locked_receipt = receipt(adapter.generation());
        locked_receipt.credential_protected_metadata = None;
        locked_receipt.ce_data_inode = 0;
        owner
            .publish_application_bind_app_data_receipt(locked_receipt)
            .unwrap();
        let locked = adapter
            .application_bind_storage_snapshot(&ApplicationBindStorageRequest {
                package_generation: PACKAGE_GENERATION + 1,
                ..request()
            })
            .unwrap();
        assert!(locked.app_data_paths_verified);
        assert!(!locked.credential_encrypted_storage_unlocked);
        assert!(!locked.credential_protected_data_prepared);
        assert!(locked.device_protected_data_prepared);

        owner.replace_unlocked_users(BTreeSet::from([10])).unwrap();
        owner.mark_ce_storage_prepared(10);
        owner.complete_user_data_preparer_batch(StorageUserDataPreparerBatchCompletion {
            operation: StorageUserDataPreparerBatchOperation::Prepare {
                user_id: 10, requested_storage_flags: STORAGE_FLAG_CE,
            },
            status: StorageUserDataPreparerBatchStatus::Complete,
            volumes: vec![StorageUserVolumeBatchResult {
                user_id: 10, volume_uuid: None,
                de: StorageUserStorageFlagOutcome::Unchanged,
                ce: StorageUserStorageFlagOutcome::Prepared,
            }],
        }).unwrap();
        assert!(matches!(
            adapter.application_bind_storage_snapshot(&ApplicationBindStorageRequest {
                package_generation: PACKAGE_GENERATION + 1,
                ..request()
            }),
            Err(ProcessStorageError::AppDataPathReceiptUnavailable { .. })
        ));
    }

    #[test]
    fn package_inode_generation_change_invalidates_verified_receipt() {
        let (owner, adapter) = ready_owner();
        owner
            .publish_application_bind_app_data_receipt(receipt(adapter.generation()))
            .unwrap();
        owner
            .replace_package_facts(PACKAGE_GENERATION + 1, package_facts(303))
            .unwrap();
        assert!(matches!(
            adapter.application_bind_storage_snapshot(&ApplicationBindStorageRequest {
                package_generation: PACKAGE_GENERATION + 1,
                ..request()
            }),
            Err(ProcessStorageError::AppDataPathReceiptUnavailable { .. })
        ));
    }

    #[test]
    fn isolated_and_sdk_sandbox_bind_never_project_ordinary_app_data() {
        let (_owner, adapter) = ready_owner();
        for process_uid in [1_099_001, 1_020_042] {
            let snapshot = adapter
                .application_bind_storage_snapshot(&ApplicationBindStorageRequest {
                    process_uid,
                    app_data_allowed: false,
                    ..request()
                })
                .unwrap();
            assert_eq!(snapshot.package_generation, PACKAGE_GENERATION);
            assert!(!snapshot.app_data_allowed);
            assert!(!snapshot.app_data_paths_verified);
            assert!(snapshot.data_dir.is_empty());
            assert!(snapshot.credential_protected_data_dir.is_empty());
            assert!(snapshot.device_protected_data_dir.is_empty());
        }
    }

    #[test]
    fn replayed_or_wrong_uid_receipt_is_rejected() {
        let (owner, adapter) = ready_owner();
        let mut wrong = receipt(adapter.generation());
        wrong.package_uid += 1;
        assert!(matches!(
            owner.publish_application_bind_app_data_receipt(wrong),
            Err(ProcessStorageError::PathVerification(_))
        ));

        let verified = receipt(adapter.generation());
        owner
            .publish_application_bind_app_data_receipt(verified.clone())
            .unwrap();
        let mut replay = verified;
        replay.storage_generation = 1;
        assert!(matches!(
            owner.publish_application_bind_app_data_receipt(replay),
            Err(ProcessStorageError::PathVerification(_))
        ));

        let mut wrong_volume = receipt(adapter.generation());
        wrong_volume.device_protected_metadata.device = 8;
        assert!(matches!(
            owner.publish_application_bind_app_data_receipt(wrong_volume),
            Err(ProcessStorageError::PathVerification(_))
        ));
    }
}
