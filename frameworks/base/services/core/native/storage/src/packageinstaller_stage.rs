/*
 * Copyright (C) 2026 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

//! Storage-owned PackageInstaller directory stages and API-34 FileBridge writers.
//!
//! Production composition exports this authority as the sole Storage implementation of the
//! stage-related `PackageInstallerEffects` methods.  It retains no PackageInstaller session
//! graph: integration supplies only the real allocation and Incremental owner endpoints.

use super::{
    native_storage_copy_stage_file, native_storage_open_stage_file, ProcessStorageSnapshotAdapter,
};
use binder::ParcelFileDescriptor;
use crate::native_package_installer::{
    NativeInstallSessionParams, OpenedStageWrite, PackageInstallerInheritedFileSource,
    PackageInstallerInheritedMaterialization, PackageInstallerMaterializedInheritedFile,
    PackageInstallerStorage, PackageInstallerValidationFile,
    PackageInstallerValidationFileIdentity, PackageInstallerValidationStorageError,
    StageDirectoryIdentity, StageLease, StageLeaseReceipt, StageLeaseRequest, StageLocation,
    StageWriteControl, StageWriteRequest, StageWriteFailure, INSTALL_APEX,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, c_void, CStr, CString};
use std::fmt;
use std::fs::{self, File};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use native_framework::native_handler_runtime;

const STORAGE_ERROR_CAPACITY: usize = 512;
const STAGE_PATH_CAPACITY: usize = 4096;
const CHECKSUM_SHA256_SIZE: usize = 32;
const CHECKSUM_SALT_CAPACITY: usize = 32;
const CHECKSUM_INCFS_SIGNATURE_CAPACITY: usize = 8096;
const EINVAL: i32 = 22;
const EIO: i32 = 5;
const ENOENT: i32 = 2;
const EEXIST: i32 = 17;
const ESTALE: i32 = 116;

#[repr(C)]
struct NativeStorageStageDirectoryIdentity {
    device: u64,
    inode: u64,
    canonical_path: [c_char; STAGE_PATH_CAPACITY],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct NativeStorageChecksumFileIdentity {
    device: u64,
    inode: u64,
    size: u64,
}

#[repr(C)]
struct NativeStorageChecksumFileBundle {
    apk_fd: i32,
    digests_fd: i32,
    signature_fd: i32,
    apk_identity: NativeStorageChecksumFileIdentity,
    digests_identity: NativeStorageChecksumFileIdentity,
    signature_identity: NativeStorageChecksumFileIdentity,
}

#[repr(C)]
struct NativeStorageChecksumMerkleFact {
    kind: i32,
    file_size: u64,
    salt_size: u32,
    incfs_signature_size: u32,
    digest: [u8; CHECKSUM_SHA256_SIZE],
    salt: [u8; CHECKSUM_SALT_CAPACITY],
    incfs_signature: [u8; CHECKSUM_INCFS_SIGNATURE_CAPACITY],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct NativeStorageValidationFileIdentity {
    device: u64,
    inode: u64,
    size: u64,
}

#[repr(C)]
struct NativeSelinuxStageContext {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Default)]
struct NativeSelinuxStageContextResult {
    final_status: i32,
    initial_restorecon_status: i32,
    initial_restorecon_errno: i32,
    retry_attempted: i32,
    retry_status: i32,
    retry_errno: i32,
    identity_status: i32,
}

#[repr(C)]
struct NativeStorageStageFileBridge {
    _private: [u8; 0],
}

type NativeStorageStageWriterAuthorizeCallback =
    extern "C" fn(*mut c_void, *mut c_char, usize) -> i32;
type NativeStorageStageWriterAllocateCallback =
    extern "C" fn(*mut c_void, i32, i64, *mut c_char, usize, *mut *mut c_void) -> i32;
type NativeStorageStageWriterClosedCallback = extern "C" fn(*mut c_void, i32, *const c_char);
type NativeStorageStageNameCallback =
    extern "C" fn(*mut c_void, *const c_char, *mut c_char, usize) -> i32;
type NativeStorageValidationFileCallback = extern "C" fn(
    *mut c_void,
    *const c_char,
    i32,
    *const NativeStorageValidationFileIdentity,
    *mut c_char,
    usize,
) -> i32;

extern "C" {
    fn native_storage_verify_package_installer_stage_root(
        stage_root: *const c_char,
        device: *mut u64,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_prepare_package_installer_stage_directory(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        identity: *mut NativeStorageStageDirectoryIdentity,
        created: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_verify_package_installer_stage_directory(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        identity: *mut NativeStorageStageDirectoryIdentity,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_open_verified_package_installer_stage_directory(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_device: u64,
        expected_inode: u64,
        identity: *mut NativeStorageStageDirectoryIdentity,
        directory_fd: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_rollback_package_installer_stage_directory(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_device: u64,
        expected_inode: u64,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_remove_package_installer_stage_directory(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_device: u64,
        expected_inode: u64,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_list_package_installer_stage(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_stage_device: u64,
        expected_stage_inode: u64,
        callback: NativeStorageStageNameCallback,
        callback_context: *mut c_void,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_open_package_installer_stage_read(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_stage_device: u64,
        expected_stage_inode: u64,
        name: *const c_char,
        fd: *mut i32,
        device: *mut u64,
        inode: *mut u64,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_create_package_installer_remove_marker(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_stage_device: u64,
        expected_stage_inode: u64,
        marker_name: *const c_char,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_remove_package_installer_stage_path(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_stage_device: u64,
        expected_stage_inode: u64,
        name: *const c_char,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_link_package_installer_stage_file(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_stage_device: u64,
        expected_stage_inode: u64,
        source_path: *const c_char,
        destination_path: *mut c_char,
        destination_path_size: usize,
        destination_fd: *mut i32,
        device: *mut u64,
        inode: *mut u64,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_probe_package_installer_checksum_target(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_stage_device: u64,
        expected_stage_inode: u64,
        apk_name: *const c_char,
        apk_identity: *mut NativeStorageChecksumFileIdentity,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_open_package_installer_checksum_bundle(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_stage_device: u64,
        expected_stage_inode: u64,
        apk_name: *const c_char,
        expected_apk_device: u64,
        expected_apk_inode: u64,
        bundle: *mut NativeStorageChecksumFileBundle,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_recheck_package_installer_checksum_fully_loaded(
        apk_fd: i32,
        expected_device: u64,
        expected_inode: u64,
        load_state: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_get_package_installer_checksum_merkle_fact(
        apk_fd: i32,
        expected_device: u64,
        expected_inode: u64,
        fact: *mut NativeStorageChecksumMerkleFact,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_remove_exact_package_installer_checksum_companion(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_stage_device: u64,
        expected_stage_inode: u64,
        companion_name: *const c_char,
        expected_device: u64,
        expected_inode: u64,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_enumerate_package_installer_validation_files(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_stage_device: u64,
        expected_stage_inode: u64,
        callback: NativeStorageValidationFileCallback,
        callback_context: *mut c_void,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_revalidate_package_installer_validation_file(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_stage_device: u64,
        expected_stage_inode: u64,
        name: *const c_char,
        expected_device: u64,
        expected_inode: u64,
        expected_size: u64,
        identity: *mut NativeStorageValidationFileIdentity,
        fd: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_write_package_installer_validation_sidecar(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_stage_device: u64,
        expected_stage_inode: u64,
        name: *const c_char,
        bytes: *const u8,
        byte_count: usize,
        identity: *mut NativeStorageValidationFileIdentity,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_rename_package_installer_validation_file(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_stage_device: u64,
        expected_stage_inode: u64,
        source_name: *const c_char,
        expected_device: u64,
        expected_inode: u64,
        expected_size: u64,
        target_name: *const c_char,
        identity: *mut NativeStorageValidationFileIdentity,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_open_package_installer_inherited_source(
        canonical_path: *const c_char,
        identity: *mut NativeStorageValidationFileIdentity,
        fd: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_materialize_package_installer_inherited_file(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_stage_device: u64,
        expected_stage_inode: u64,
        source_fd: i32,
        expected_source_device: u64,
        expected_source_inode: u64,
        expected_source_size: u64,
        target_relative: *const c_char,
        materialization: i32,
        identity: *mut NativeStorageValidationFileIdentity,
        target_fd: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_open_package_installer_file_bridge(
        stage_root: *const c_char,
        leaf_name: *const c_char,
        expected_device: u64,
        expected_inode: u64,
        name: *const c_char,
        mode: u32,
        offset_bytes: i64,
        length_bytes: i64,
        authorize: NativeStorageStageWriterAuthorizeCallback,
        allocate: NativeStorageStageWriterAllocateCallback,
        closed: NativeStorageStageWriterClosedCallback,
        callback_context: *mut c_void,
        bridge: *mut *mut NativeStorageStageFileBridge,
        client_fd: *mut i32,
        original_failure: *mut *mut c_void,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_activate_package_installer_file_bridge(
        bridge: *mut NativeStorageStageFileBridge,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_fsync_package_installer_file_bridge(
        bridge: *mut NativeStorageStageFileBridge,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_close_package_installer_file_bridge(
        bridge: *mut NativeStorageStageFileBridge,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_revoke_package_installer_file_bridge(
        bridge: *mut NativeStorageStageFileBridge,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_destroy_package_installer_file_bridge(
        bridge: *mut NativeStorageStageFileBridge,
    );
    fn native_selinux_stage_context_create(context: *mut *mut NativeSelinuxStageContext) -> i32;
    fn native_selinux_stage_context_destroy(context: *mut NativeSelinuxStageContext);
    fn native_selinux_restorecon_stage_directory(
        context: *mut NativeSelinuxStageContext,
        canonical_path: *const c_char,
        object_fd: i32,
        expected_device: u64,
        expected_inode: u64,
        result: *mut NativeSelinuxStageContextResult,
    ) -> i32;
    fn native_selinux_restorecon_hardlinked_stage_file(
        context: *mut NativeSelinuxStageContext,
        canonical_path: *const c_char,
        object_fd: i32,
        expected_device: u64,
        expected_inode: u64,
        result: *mut NativeSelinuxStageContextResult,
    ) -> i32;
}

/// One canonical, mounted Storage root that may contain PackageInstaller directory stages.
///
/// The topology is supplied by the existing Storage/vold volume owner.  It has no fallback root:
/// constructing the authority without every live private-volume root is an integration error.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct PackageInstallerStageRoot {
    pub volume_uuid: Option<String>,
    pub kind: PackageInstallerStageRootKind,
    pub canonical_path: String,
}

/// API-34 keeps ordinary install stages and staged/APEX sessions under distinct Environment
/// roots on every private volume.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PackageInstallerStageRootKind {
    App,
    AppStaging,
}

/// Immutable volume placement presented by the real Storage owner at composition time.
#[derive(Clone, Debug)]
pub struct PackageInstallerStageTopology {
    roots: Vec<PackageInstallerStageRoot>,
}

impl PackageInstallerStageTopology {
    pub fn new(mut roots: Vec<PackageInstallerStageRoot>) -> Result<Self, String> {
        if roots.is_empty() {
            return Err("PackageInstaller stage topology has no Storage roots".to_owned());
        }
        for root in &roots {
            validate_volume_uuid(root.volume_uuid.as_deref())?;
            if !canonical_absolute_path(&root.canonical_path)
                || root.canonical_path == "/"
                || root.canonical_path.ends_with('/')
            {
                return Err(format!(
                    "PackageInstaller stage root is not a canonical non-root path: {:?}",
                    root.canonical_path
                ));
            }
        }
        roots.sort();
        for pair in roots.windows(2) {
            if pair[0] == pair[1] {
                return Err(format!(
                    "duplicate PackageInstaller stage root for volume {:?}: {}",
                    pair[0].volume_uuid, pair[0].canonical_path
                ));
            }
            if pair[0].volume_uuid == pair[1].volume_uuid
                && (path_contains(&pair[0].canonical_path, &pair[1].canonical_path)
                    || path_contains(&pair[1].canonical_path, &pair[0].canonical_path))
            {
                return Err(format!(
                    "overlapping PackageInstaller stage roots for volume {:?}: {} and {}",
                    pair[0].volume_uuid, pair[0].canonical_path, pair[1].canonical_path
                ));
            }
        }
        let mut kinds_by_volume =
            BTreeMap::<Option<String>, BTreeSet<PackageInstallerStageRootKind>>::new();
        for root in &roots {
            if !kinds_by_volume
                .entry(root.volume_uuid.clone())
                .or_default()
                .insert(root.kind)
            {
                return Err(format!(
                    "duplicate PackageInstaller {:?} root for volume {:?}",
                    root.kind, root.volume_uuid
                ));
            }
        }
        for (volume_uuid, kinds) in kinds_by_volume {
            if kinds.len() != 2
                || !kinds.contains(&PackageInstallerStageRootKind::App)
                || !kinds.contains(&PackageInstallerStageRootKind::AppStaging)
            {
                return Err(format!(
                    "PackageInstaller volume {volume_uuid:?} does not expose both app and app-staging roots"
                ));
            }
        }
        Ok(Self { roots })
    }

    fn resolve_stage_location(
        &self,
        session_id: i32,
        params: &NativeInstallSessionParams,
    ) -> Result<StageLocation, String> {
        if session_id <= 0 {
            return Err("invalid PackageInstaller stage session ID".to_owned());
        }
        validate_volume_uuid(params.volumeUuid.as_deref())?;
        let kind = if params.staged || params.installFlags & INSTALL_APEX != 0 {
            PackageInstallerStageRootKind::AppStaging
        } else {
            PackageInstallerStageRootKind::App
        };
        let root = self
            .roots
            .iter()
            .find(|root| root.volume_uuid == params.volumeUuid && root.kind == kind)
            .ok_or_else(|| {
                format!(
                    "PackageInstaller {:?} root is unavailable for volume {:?}",
                    kind, params.volumeUuid
                )
            })?;
        let leaf = match kind {
            PackageInstallerStageRootKind::App => format!("vmdl{session_id}.tmp"),
            PackageInstallerStageRootKind::AppStaging => format!("session_{session_id}"),
        };
        Ok(StageLocation::Directory(format!(
            "{}/{}",
            root.canonical_path, leaf
        )))
    }

    fn slot_for_request(&self, request: &StageLeaseRequest) -> Result<StageSlot, String> {
        validate_stage_request(request)?;
        let StageLocation::Directory(path) = &request.stage else {
            return Err(format!(
                "legacy external stage CID has no Storage lease for session {}",
                request.session_id
            ));
        };
        let leaf = stage_leaf_for_session(path, request.session_id)?;
        let root = self
            .roots
            .iter()
            .find(|root| {
                root.volume_uuid == request.volume_uuid
                    && Path::new(path)
                        .parent()
                        .map(|parent| parent == Path::new(&root.canonical_path))
                        .unwrap_or(false)
            })
            .cloned()
            .ok_or_else(|| {
                format!(
                    "PackageInstaller stage for session {} is outside the mounted Storage topology",
                    request.session_id
                )
            })?;
        Ok(StageSlot { root, leaf })
    }

    fn roots_for_volume(&self, volume_uuid: Option<&str>) -> Vec<PackageInstallerStageRoot> {
        self.roots
            .iter()
            .filter(|root| root.volume_uuid.as_deref() == volume_uuid)
            .cloned()
            .collect()
    }
}

/// Live Storage-owned source for PackageInstaller's current private-volume stage roots.
///
/// Each operation takes one immutable Storage projection. Implementations must not retain a
/// mounted-volume copy or manufacture an internal-only fallback while adopted storage is live.
pub trait PackageInstallerStageTopologySource: Send + Sync {
    fn topology(&self) -> Result<PackageInstallerStageTopology, String>;
}

#[derive(Clone)]
struct FixedPackageInstallerStageTopologySource {
    topology: PackageInstallerStageTopology,
}

impl PackageInstallerStageTopologySource for FixedPackageInstallerStageTopologySource {
    fn topology(&self) -> Result<PackageInstallerStageTopology, String> {
        Ok(self.topology.clone())
    }
}

/// Production stage-root source backed by StorageManager's one live VolumeInfo reduction.
pub struct NativePackageInstallerStageTopologySource {
    storage: ProcessStorageSnapshotAdapter,
}

impl NativePackageInstallerStageTopologySource {
    /// Retains only the unique Storage snapshot adapter; no roots are copied at construction.
    pub fn new(storage: ProcessStorageSnapshotAdapter) -> Self {
        Self { storage }
    }
}

impl PackageInstallerStageTopologySource for NativePackageInstallerStageTopologySource {
    fn topology(&self) -> Result<PackageInstallerStageTopology, String> {
        let projection = self
            .storage
            .mounted_writable_private_volume_projection()
            .map_err(|error| {
                format!("PackageInstaller stage volume projection unavailable: {error}")
            })?;
        let mut roots = Vec::with_capacity(projection.mounts().len().saturating_mul(2));
        for mount in projection.mounts() {
            roots.push(PackageInstallerStageRoot {
                volume_uuid: mount.volume_uuid.clone(),
                kind: PackageInstallerStageRootKind::App,
                canonical_path: format!("{}/app", mount.data_root),
            });
            roots.push(PackageInstallerStageRoot {
                volume_uuid: mount.volume_uuid.clone(),
                kind: PackageInstallerStageRootKind::AppStaging,
                canonical_path: format!("{}/app-staging", mount.data_root),
            });
        }
        let topology = PackageInstallerStageTopology::new(roots)?;
        if !self
            .storage
            .mounted_writable_private_volume_projection_is_current(&projection)
            .map_err(|error| {
                format!("PackageInstaller stage volume currentness check failed: {error}")
            })?
        {
            return Err(
                "PackageInstaller stage volume projection changed during root resolution"
                    .to_owned(),
            );
        }
        Ok(topology)
    }
}

/// Exact inode identity for one read-only checksum input. No canonical path crosses this
/// capability boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageInstallerChecksumFileIdentity {
    device: u64,
    inode: u64,
    size: u64,
}

impl PackageInstallerChecksumFileIdentity {
    pub fn device(&self) -> u64 {
        self.device
    }

    pub fn inode(&self) -> u64 {
        self.inode
    }

    pub fn size(&self) -> u64 {
        self.size
    }
}

/// Synchronous existence receipt minted from one live stage lease. Package may retain this
/// opaque token across its existing PackageManagerBg handoff; reopening rejects a replacement.
#[derive(Clone)]
pub struct PackageInstallerChecksumTarget {
    lease: StageLease,
    apk_name: String,
    identity: PackageInstallerChecksumFileIdentity,
}

impl fmt::Debug for PackageInstallerChecksumTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PackageInstallerChecksumTarget")
            .field("session_id", &self.lease.request.session_id)
            .field("lease_generation", &self.lease.lease_generation)
            .field("storage_generation", &self.lease.storage_generation)
            .field("apk_name", &self.apk_name)
            .field("identity", &self.identity)
            .finish()
    }
}

impl PackageInstallerChecksumTarget {
    pub fn apk_name(&self) -> &str {
        &self.apk_name
    }

    pub fn identity(&self) -> PackageInstallerChecksumFileIdentity {
        self.identity
    }
}

/// One exact, read-only descriptor from a checksum bundle.
pub struct PackageInstallerChecksumFile {
    identity: PackageInstallerChecksumFileIdentity,
    fd: OwnedFd,
}

impl PackageInstallerChecksumFile {
    pub fn identity(&self) -> PackageInstallerChecksumFileIdentity {
        self.identity
    }

    pub fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

/// APK plus the optional installer-provided companions opened from the same verified stage
/// directory. The target is rebound to the synchronous receipt's exact inode.
pub struct PackageInstallerChecksumFdBundle {
    target: PackageInstallerChecksumTarget,
    apk: PackageInstallerChecksumFile,
    digests: Option<PackageInstallerChecksumFile>,
    signature: Option<PackageInstallerChecksumFile>,
}

impl PackageInstallerChecksumFdBundle {
    pub fn target(&self) -> &PackageInstallerChecksumTarget {
        &self.target
    }

    pub fn apk(&self) -> &PackageInstallerChecksumFile {
        &self.apk
    }

    pub fn digests(&self) -> Option<&PackageInstallerChecksumFile> {
        self.digests.as_ref()
    }

    pub fn signature(&self) -> Option<&PackageInstallerChecksumFile> {
        self.signature.as_ref()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageInstallerChecksumLoadState {
    NotIncremental,
    IncrementalFullyLoaded,
    IncrementalMissingBlocks,
}

/// Kernel-enforced WHOLE_MERKLE_ROOT_4K material for the exact APK fd.
///
/// fs-verity already returns the final SHA-256 descriptor digest. IncFS returns the enforced raw
/// root and complete v4 signature; Package/apkverify must authenticate that signature before it
/// turns the root, salt, and file size into the public checksum. Storage intentionally does not
/// duplicate APK signature parsing or trust policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageInstallerChecksumMerkleFact {
    FsVeritySha256([u8; CHECKSUM_SHA256_SIZE]),
    IncFsV4Sha2564k {
        raw_root_hash: [u8; CHECKSUM_SHA256_SIZE],
        salt: Vec<u8>,
        file_size: u64,
        v4_signature: Vec<u8>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageInstallerChecksumCleanupStatus {
    Removed,
    AlreadyAbsent,
    IdentityChanged,
    Failed(PackageInstallerChecksumStorageError),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallerChecksumCleanupReport {
    pub digests: Option<PackageInstallerChecksumCleanupStatus>,
    pub signature: Option<PackageInstallerChecksumCleanupStatus>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageInstallerChecksumStorageError {
    InvalidName,
    TargetNotFound,
    StaleCapability,
    AuthorityUnavailable(String),
    Filesystem { status: i32, message: String },
}

impl fmt::Display for PackageInstallerChecksumStorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => formatter.write_str("invalid PackageInstaller checksum APK name"),
            Self::TargetNotFound => {
                formatter.write_str("PackageInstaller checksum APK does not exist")
            }
            Self::StaleCapability => {
                formatter.write_str("PackageInstaller checksum stage capability is stale")
            }
            Self::AuthorityUnavailable(message) => formatter.write_str(message),
            Self::Filesystem { status, message } => {
                write!(formatter, "{message} (status {status})")
            }
        }
    }
}

impl std::error::Error for PackageInstallerChecksumStorageError {}

/// Storage's narrow live capability consumed by PackageManager's API-34 checksum owner.
/// Package owns checksum policy and its PackageManagerBg sequencing; Storage owns every stage
/// descriptor, inode recheck, IncFS load-state query, and invalid-companion removal below.
pub trait PackageInstallerChecksumStorage: Send + Sync {
    fn verify_checksum_target(
        &self,
        lease: &StageLease,
        apk_name: &str,
    ) -> Result<PackageInstallerChecksumTarget, PackageInstallerChecksumStorageError>;

    fn open_checksum_fd_bundle(
        &self,
        target: &PackageInstallerChecksumTarget,
    ) -> Result<PackageInstallerChecksumFdBundle, PackageInstallerChecksumStorageError>;

    fn recheck_checksum_fully_loaded(
        &self,
        bundle: &PackageInstallerChecksumFdBundle,
    ) -> Result<PackageInstallerChecksumLoadState, PackageInstallerChecksumStorageError>;

    fn checksum_enforced_merkle_fact(
        &self,
        bundle: &PackageInstallerChecksumFdBundle,
    ) -> Result<Option<PackageInstallerChecksumMerkleFact>, PackageInstallerChecksumStorageError>;

    fn remove_invalid_checksum_companions(
        &self,
        bundle: &PackageInstallerChecksumFdBundle,
    ) -> PackageInstallerChecksumCleanupReport;
}

struct ValidationEnumerationContext {
    lease: StageLease,
    files: Vec<PackageInstallerValidationFile>,
    failure: Option<PackageInstallerValidationStorageError>,
}

#[derive(Default)]
struct StageNameEnumerationContext {
    names: Vec<String>,
    invalid: bool,
}

/// Mandatory SELinux authority seam.
///
/// Storage retains ownership of `directory_fd`; the fd is a stable, verified directory
/// capability borrowed only for this synchronous call.  The SELinux implementation must preserve
/// API-34's non-recursive `restorecon` followed, on failure, by the
/// `fileSelabelLookup`/`setFileContext` retry.  It must report a replacement as `ESTALE`, never
/// relabel a newly discovered path, and must not provide a permissive default.
pub trait PackageInstallerStageSelinux: Send + Sync {
    fn restorecon_stage_directory(
        &self,
        canonical_path: &str,
        directory_fd: BorrowedFd<'_>,
        expected_device: u64,
        expected_inode: u64,
    ) -> Result<(), String>;

    fn restorecon_hardlinked_stage_file(
        &self,
        canonical_path: &str,
        file_fd: BorrowedFd<'_>,
        expected_device: u64,
        expected_inode: u64,
    ) -> Result<(), String>;
}

/// Production client of SELinux's device-only stage-context authority.
///
/// The C++ context holds only the lazily opened SELinux file-context handle.  It owns no Storage
/// lease, PackageInstaller session, path cache, worker, or Binder state.
pub struct NativePackageInstallerStageSelinux {
    context: *mut NativeSelinuxStageContext,
}

// The C++ endpoint serializes lazy file-context publication atomically and its ABI permits
// concurrent restorecon calls. Rust guarantees `Drop` runs only after all borrows of this object
// have returned, satisfying the endpoint's destroy-after-calls requirement.
unsafe impl Send for NativePackageInstallerStageSelinux {}
unsafe impl Sync for NativePackageInstallerStageSelinux {}

impl NativePackageInstallerStageSelinux {
    pub fn new() -> Result<Self, String> {
        let mut context: *mut NativeSelinuxStageContext = ptr::null_mut();
        let status = unsafe { native_selinux_stage_context_create(&mut context) };
        if status != 0 || context.is_null() {
            if !context.is_null() {
                unsafe { native_selinux_stage_context_destroy(context) };
            }
            return Err(format!(
                "create PackageInstaller SELinux stage context failed (status {status})"
            ));
        }
        Ok(Self { context })
    }
}

impl Drop for NativePackageInstallerStageSelinux {
    fn drop(&mut self) {
        if !self.context.is_null() {
            unsafe { native_selinux_stage_context_destroy(self.context) };
            self.context = ptr::null_mut();
        }
    }
}

impl PackageInstallerStageSelinux for NativePackageInstallerStageSelinux {
    fn restorecon_stage_directory(
        &self,
        canonical_path: &str,
        directory_fd: BorrowedFd<'_>,
        expected_device: u64,
        expected_inode: u64,
    ) -> Result<(), String> {
        if self.context.is_null() || expected_device == 0 || expected_inode == 0 {
            return Err("invalid PackageInstaller SELinux stage capability".to_owned());
        }
        let canonical_path = c_string(canonical_path, "PackageInstaller SELinux stage path")?;
        let mut result = NativeSelinuxStageContextResult::default();
        let status = unsafe {
            native_selinux_restorecon_stage_directory(
                self.context,
                canonical_path.as_ptr(),
                directory_fd.as_raw_fd(),
                expected_device,
                expected_inode,
                &mut result,
            )
        };
        if status == 0 && result.final_status == 0 && result.identity_status == 0 {
            return Ok(());
        }
        let effective_status = if status != 0 {
            status
        } else if result.final_status != 0 {
            result.final_status
        } else {
            result.identity_status
        };
        let stale = [status, result.final_status, result.identity_status].contains(&-ESTALE);
        let kind = if stale {
            "PackageInstaller stage SELinux identity became stale"
        } else {
            "PackageInstaller stage SELinux restorecon failed"
        };
        Err(format!(
            "{kind} (status {effective_status}; final={}; initial={} errno={}; retry={} status={} errno={}; identity={})",
            result.final_status,
            result.initial_restorecon_status,
            result.initial_restorecon_errno,
            result.retry_attempted,
            result.retry_status,
            result.retry_errno,
            result.identity_status,
        ))
    }

    fn restorecon_hardlinked_stage_file(
        &self,
        canonical_path: &str,
        file_fd: BorrowedFd<'_>,
        expected_device: u64,
        expected_inode: u64,
    ) -> Result<(), String> {
        if self.context.is_null() || expected_device == 0 || expected_inode == 0 {
            return Err("invalid PackageInstaller SELinux hard-link capability".to_owned());
        }
        let canonical_path = c_string(canonical_path, "PackageInstaller hard-link path")?;
        let mut result = NativeSelinuxStageContextResult::default();
        let status = unsafe {
            native_selinux_restorecon_hardlinked_stage_file(
                self.context,
                canonical_path.as_ptr(),
                file_fd.as_raw_fd(),
                expected_device,
                expected_inode,
                &mut result,
            )
        };
        if status == 0 && result.final_status == 0 && result.identity_status == 0 {
            return Ok(());
        }
        let effective_status = if status != 0 {
            status
        } else if result.final_status != 0 {
            result.final_status
        } else {
            result.identity_status
        };
        let stale = [status, result.final_status, result.identity_status].contains(&-ESTALE);
        let kind = if stale {
            "PackageInstaller hard-link SELinux identity became stale"
        } else {
            "PackageInstaller hard-link SELinux restorecon failed"
        };
        Err(format!(
            "{kind} (status {effective_status}; final={}; initial={} errno={}; identity={})",
            result.final_status,
            result.initial_restorecon_status,
            result.initial_restorecon_errno,
            result.identity_status,
        ))
    }
}

/// Mandatory StorageManager allocation-policy seam.  It receives the real target fd while the
/// FileBridge has not been published, matching `StorageManager.allocateBytes` ordering.
pub trait PackageInstallerStageAllocator: Send + Sync {
    fn allocate_bytes(
        &self,
        target_fd: i32,
        length_bytes: i64,
        request: &StageWriteRequest,
    ) -> Result<(), native_handler_runtime::CallbackFailure>;
}

/// Mandatory Incremental owner seam.  It checks the real Incremental handle and invokes the
/// existing `IncrementalManager.rmPackageDir` edge before installd removes a stage.
pub trait PackageInstallerStageIncremental: Send + Sync {
    fn cleanup_stage_before_remove(&self, canonical_path: &str);
}

/// Storage's sole authority for PackageInstaller directory-stage capabilities.
#[derive(Clone)]
pub struct PackageInstallerStageAuthority {
    inner: Arc<PackageInstallerStageAuthorityInner>,
}

struct PackageInstallerStageAuthorityInner {
    topology: Arc<dyn PackageInstallerStageTopologySource>,
    selinux: Arc<dyn PackageInstallerStageSelinux>,
    allocator: Arc<dyn PackageInstallerStageAllocator>,
    incremental: Arc<dyn PackageInstallerStageIncremental>,
    registry: Mutex<StageRegistry>,
    changed: Condvar,
}

struct StageRegistry {
    next_storage_generation: u64,
    entries: BTreeMap<i32, StageEntry>,
    creating: BTreeMap<i32, InFlightStage>,
    reconciling_volumes: BTreeSet<Option<String>>,
}

#[derive(Clone)]
struct InFlightStage {
    request: StageLeaseRequest,
    slot: StageSlot,
    storage_generation: u64,
    action: EnsureAction,
    expected_identity: Option<StageDirectoryIdentity>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum EnsureAction {
    Create,
    RebindReleased,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct StageSlot {
    root: PackageInstallerStageRoot,
    leaf: String,
}

struct StageEntry {
    request: StageLeaseRequest,
    slot: StageSlot,
    storage_generation: u64,
    identity: StageDirectoryIdentity,
    state: StageEntryState,
}

enum StageEntryState {
    Pending {
        created: bool,
        transitioning: bool,
    },
    Active {
        lease_generation: u64,
        transitioning: bool,
        writers: BTreeMap<u64, WriterSlot>,
    },
    Released,
}

enum WriterSlot {
    Opening,
    Open(Arc<FileBridgeWriteControl>),
}

struct PreparedStage {
    identity: StageDirectoryIdentity,
    created: bool,
}

/// Shared with the native callback before the bridge is activated.  The native side owns the
/// boxed context only after a successful open and returns it exactly once from `closed`.
struct WriterCallbackContext {
    authority: Weak<PackageInstallerStageAuthorityInner>,
    allocator: Arc<dyn PackageInstallerStageAllocator>,
    request: StageWriteRequest,
    control: Arc<FileBridgeWriteControl>,
    deliver_closed: Arc<AtomicBool>,
    on_closed: Mutex<Option<Box<dyn FnOnce(Result<(), String>) + Send>>>,
}

struct FileBridgeWriteControl {
    authority: Weak<PackageInstallerStageAuthorityInner>,
    lease: StageLease,
    writer_generation: u64,
    bridge: Mutex<BridgeControlState>,
}

struct BridgeControlState {
    bridge: Option<usize>,
    active_calls: u32,
    callback_completed: bool,
    completion: Option<Result<(), String>>,
}

impl PackageInstallerStageAuthority {
    /// Test or explicitly injected composition. Production callers use
    /// [`Self::new_production`] so stage relabeling always reaches the one SELinux authority.
    pub fn new(
        topology: PackageInstallerStageTopology,
        selinux: Arc<dyn PackageInstallerStageSelinux>,
        allocator: Arc<dyn PackageInstallerStageAllocator>,
        incremental: Arc<dyn PackageInstallerStageIncremental>,
    ) -> Self {
        Self {
            inner: Arc::new(PackageInstallerStageAuthorityInner {
                topology: Arc::new(FixedPackageInstallerStageTopologySource { topology }),
                selinux,
                allocator,
                incremental,
                registry: Mutex::new(StageRegistry {
                    next_storage_generation: 1,
                    entries: BTreeMap::new(),
                    creating: BTreeMap::new(),
                    reconciling_volumes: BTreeSet::new(),
                }),
                changed: Condvar::new(),
            }),
        }
    }

    /// Constructs Storage's production PackageInstaller stage authority.
    ///
    /// Allocation policy and Incremental cleanup remain their existing owners and are mandatory
    /// inputs. SELinux is always the real stable-fd stage-context client; there is no path-only
    /// or permissive fallback.
    pub fn new_production(
        topology: PackageInstallerStageTopology,
        allocator: Arc<dyn PackageInstallerStageAllocator>,
        incremental: Arc<dyn PackageInstallerStageIncremental>,
    ) -> Result<Self, String> {
        let selinux = Arc::new(NativePackageInstallerStageSelinux::new()?);
        Ok(Self::new(topology, selinux, allocator, incremental))
    }

    /// Constructs Storage's production authority over its live mounted-volume projection.
    /// Every stage operation re-reads that projection and therefore observes adopted-volume
    /// mount, unmount, and replacement without an Integration-owned topology cache.
    pub fn new_live_production(
        storage: ProcessStorageSnapshotAdapter,
        allocator: Arc<dyn PackageInstallerStageAllocator>,
        incremental: Arc<dyn PackageInstallerStageIncremental>,
    ) -> Result<Self, String> {
        let selinux = Arc::new(NativePackageInstallerStageSelinux::new()?);
        Ok(Self {
            inner: Arc::new(PackageInstallerStageAuthorityInner {
                topology: Arc::new(NativePackageInstallerStageTopologySource::new(storage)),
                selinux,
                allocator,
                incremental,
                registry: Mutex::new(StageRegistry {
                    next_storage_generation: 1,
                    entries: BTreeMap::new(),
                    creating: BTreeMap::new(),
                    reconciling_volumes: BTreeSet::new(),
                }),
                changed: Condvar::new(),
            }),
        })
    }

    /// Creates a new AOSP stage directory or rebinds a released capability to the same verified
    /// directory.  Existing unclaimed paths fail exactly as `prepareStageDir` does.
    pub fn ensure_stage(&self, request: &StageLeaseRequest) -> Result<StageLeaseReceipt, String> {
        let topology = self.inner.topology.topology()?;
        let slot = topology.slot_for_request(request)?;
        let volume = request.volume_uuid.clone();
        let in_flight = loop {
            let mut registry = lock_registry(&self.inner)?;
            while registry.reconciling_volumes.contains(&volume) {
                registry = wait_registry(&self.inner, registry)?;
            }
            if let Some(creating) = registry.creating.get(&request.session_id) {
                if creating.request != *request {
                    return Err(format!(
                        "PackageInstaller stage creation for session {} changed identity",
                        request.session_id
                    ));
                }
                registry = wait_registry(&self.inner, registry)?;
                drop(registry);
                continue;
            }
            let (action, expected_identity) = match registry.entries.get(&request.session_id) {
                None => (EnsureAction::Create, None),
                Some(entry)
                    if entry.request == *request
                        && entry.slot == slot
                        && matches!(
                            &entry.state,
                            StageEntryState::Pending {
                                transitioning: false,
                                ..
                            }
                        ) =>
                {
                    return receipt_from_entry(entry)
                }
                Some(entry) if matches!(&entry.state, StageEntryState::Released) => {
                    if entry.slot.root.volume_uuid != request.volume_uuid || entry.slot != slot {
                        return Err(format!(
                            "released PackageInstaller stage {} changed location",
                            request.session_id
                        ));
                    }
                    (EnsureAction::RebindReleased, Some(entry.identity.clone()))
                }
                Some(_) => {
                    return Err(format!(
                        "PackageInstaller stage {} already has a live or transitioning capability",
                        request.session_id
                    ))
                }
            };
            let storage_generation = allocate_storage_generation(&mut registry)?;
            let in_flight = InFlightStage {
                request: request.clone(),
                slot: slot.clone(),
                storage_generation,
                action,
                expected_identity,
            };
            registry
                .creating
                .insert(request.session_id, in_flight.clone());
            break in_flight;
        };

        let prepared = match in_flight.action {
            EnsureAction::Create => self.prepare_new_stage(&in_flight),
            EnsureAction::RebindReleased => self.verify_released_stage(&in_flight),
        };

        let mut registry = lock_registry(&self.inner)?;
        let removed = registry.creating.remove(&request.session_id);
        self.inner.changed.notify_all();
        let reservation_error = match removed {
            None => Some(format!(
                "PackageInstaller stage {} lost its Storage creation reservation",
                request.session_id
            )),
            Some(reservation)
                if reservation.request != *request
                    || reservation.storage_generation != in_flight.storage_generation =>
            {
                Some(format!(
                    "PackageInstaller stage {} creation reservation was replaced",
                    request.session_id
                ))
            }
            Some(_) => None,
        };
        if let Some(reservation_error) = reservation_error {
            drop(registry);
            if let Ok(prepared) = &prepared {
                if prepared.created {
                    return match rollback_stage_directory(&slot, &prepared.identity) {
                        Ok(()) => Err(reservation_error),
                        Err(rollback_error) => Err(format!(
                            "{reservation_error}; exact rollback also failed: {rollback_error}"
                        )),
                    };
                }
            }
            return Err(reservation_error);
        }
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(error) => return Err(error),
        };
        let entry = StageEntry {
            request: request.clone(),
            slot: slot.clone(),
            storage_generation: in_flight.storage_generation,
            identity: prepared.identity.clone(),
            state: StageEntryState::Pending {
                created: prepared.created,
                transitioning: false,
            },
        };
        let replace_allowed = matches!(in_flight.action, EnsureAction::RebindReleased)
            && matches!(
                registry
                    .entries
                    .get(&request.session_id)
                    .map(|entry| &entry.state),
                Some(StageEntryState::Released)
            );
        if registry.entries.contains_key(&request.session_id) && !replace_allowed {
            drop(registry);
            if prepared.created {
                return match rollback_stage_directory(&slot, &prepared.identity) {
                    Ok(()) => Err(format!(
                        "PackageInstaller stage {} appeared during Storage preparation",
                        request.session_id
                    )),
                    Err(rollback_error) => Err(format!(
                        "PackageInstaller stage {} appeared during Storage preparation; exact rollback also failed: {rollback_error}",
                        request.session_id
                    )),
                };
            }
            return Err(format!(
                "PackageInstaller stage {} appeared during Storage preparation",
                request.session_id
            ));
        }
        registry.entries.insert(request.session_id, entry);
        self.inner.changed.notify_all();
        Ok(StageLeaseReceipt {
            request: request.clone(),
            storage_generation: in_flight.storage_generation,
            directory_identity: prepared.identity,
            created: prepared.created,
        })
    }

    /// Rolls back only a receipt whose directory was created by this exact receipt.  Recovery
    /// receipts deliberately retain their pre-existing directory when Package rejects them.
    pub fn discard_stage_receipt(&self, receipt: StageLeaseReceipt) -> Result<(), String> {
        let topology = self.inner.topology.topology()?;
        let slot = topology.slot_for_request(&receipt.request)?;
        validate_receipt(&receipt, &slot)?;
        let mut registry = lock_registry(&self.inner)?;
        let entry = registry
            .entries
            .get_mut(&receipt.request.session_id)
            .ok_or_else(|| stale_stage_error(receipt.request.session_id, "receipt"))?;
        validate_entry_receipt(entry, &receipt)?;
        let created = match &mut entry.state {
            StageEntryState::Pending {
                created,
                transitioning,
            } if !*transitioning => {
                *transitioning = true;
                *created
            }
            _ => return Err(stale_stage_error(receipt.request.session_id, "receipt")),
        };
        drop(registry);

        if !created {
            let mut registry = lock_registry(&self.inner)?;
            let entry = registry
                .entries
                .get_mut(&receipt.request.session_id)
                .ok_or_else(|| stale_stage_error(receipt.request.session_id, "receipt"))?;
            validate_entry_receipt(entry, &receipt)?;
            if !matches!(
                &entry.state,
                StageEntryState::Pending {
                    transitioning: true,
                    ..
                }
            ) {
                return Err(stale_stage_error(receipt.request.session_id, "receipt"));
            }
            // A restored or transferred receipt did not create this exact directory. Never
            // delete it during Package-side receipt rejection; leave a released capability that
            // can only be reminted after Storage re-verifies its identity.
            entry.state = StageEntryState::Released;
            self.inner.changed.notify_all();
            return Ok(());
        }

        if created {
            if let Err(error) = rollback_stage_directory(&slot, &receipt.directory_identity) {
                self.restore_pending_receipt(&receipt)?;
                return Err(error);
            }
        }

        let mut registry = lock_registry(&self.inner)?;
        let entry = registry
            .entries
            .get(&receipt.request.session_id)
            .ok_or_else(|| stale_stage_error(receipt.request.session_id, "receipt"))?;
        validate_entry_receipt(entry, &receipt)?;
        if !matches!(
            &entry.state,
            StageEntryState::Pending {
                transitioning: true,
                ..
            }
        ) {
            return Err(stale_stage_error(receipt.request.session_id, "receipt"));
        }
        registry.entries.remove(&receipt.request.session_id);
        self.inner.changed.notify_all();
        Ok(())
    }

    /// Opens the actual API-34 FileBridge transport selected by Package/host for this product.
    /// The product property branch itself remains Package/host authority; this method never
    /// pretends to implement the `fw.revocable_fd=true` AppFuse path. `on_closed` is Package's
    /// existing Handler handoff, not a new Storage executor.
    pub fn open_file_bridge_write(
        &self,
        request: StageWriteRequest,
        on_closed: Box<dyn FnOnce(Result<(), String>) + Send>,
    ) -> Result<OpenedStageWrite, StageWriteFailure> {
        validate_write_request(&request)?;
        let slot = self.reserve_writer(&request)?;
        let root = match c_string(&slot.root.canonical_path, "PackageInstaller stage root") {
            Ok(root) => root,
            Err(error) => {
                self.finish_writer(&request.lease, request.writer_generation);
                return Err(error.into());
            }
        };
        let leaf = match c_string(&slot.leaf, "PackageInstaller stage leaf") {
            Ok(leaf) => leaf,
            Err(error) => {
                self.finish_writer(&request.lease, request.writer_generation);
                return Err(error.into());
            }
        };
        let name = match c_string(&request.name, "PackageInstaller stage file name") {
            Ok(name) => name,
            Err(error) => {
                self.finish_writer(&request.lease, request.writer_generation);
                return Err(error.into());
            }
        };
        let control = Arc::new(FileBridgeWriteControl {
            authority: Arc::downgrade(&self.inner),
            lease: request.lease.clone(),
            writer_generation: request.writer_generation,
            bridge: Mutex::new(BridgeControlState {
                bridge: None,
                active_calls: 0,
                callback_completed: false,
                completion: None,
            }),
        });
        let deliver_closed = Arc::new(AtomicBool::new(false));
        let callback_context = Box::new(WriterCallbackContext {
            authority: Arc::downgrade(&self.inner),
            allocator: self.inner.allocator.clone(),
            request: request.clone(),
            control: control.clone(),
            deliver_closed: deliver_closed.clone(),
            on_closed: Mutex::new(Some(on_closed)),
        });
        let callback_context = Box::into_raw(callback_context).cast::<c_void>();
        let mut bridge = ptr::null_mut();
        let mut client_fd = -1;
        let mut original_failure = ptr::null_mut();
        let result = call_status(|error| unsafe {
            native_storage_open_package_installer_file_bridge(
                root.as_ptr(),
                leaf.as_ptr(),
                request.lease.directory_identity.device,
                request.lease.directory_identity.inode,
                name.as_ptr(),
                request.mode,
                request.offset_bytes,
                request.length_bytes,
                stage_writer_authorize_callback,
                stage_writer_allocate_callback,
                stage_writer_closed_callback,
                callback_context,
                &mut bridge,
                &mut client_fd,
                &mut original_failure,
                error.as_mut_ptr(),
                error.len(),
            )
        });
        if let Err(error) = result {
            // The C++ API transfers the callback context only when it succeeds and owns a bridge.
            unsafe {
                drop(Box::from_raw(
                    callback_context.cast::<WriterCallbackContext>(),
                ));
            }
            self.finish_writer(&request.lease, request.writer_generation);
            return Err(if original_failure.is_null() { error.into() } else {
                StageWriteFailure::Original(unsafe {
                    native_handler_runtime::CallbackFailure::from_owned_handle(original_failure)
                })
            }.into());
        }
        if bridge.is_null() || client_fd < 0 {
            if client_fd >= 0 {
                unsafe {
                    // A malformed native success must not strand the client endpoint.
                    drop(File::from_raw_fd(client_fd));
                }
            }
            if !bridge.is_null() {
                // A native bridge owns the callback context. Revoke before it can make any
                // command, then let its exact-once callback reclaim that context.
                let _ = call_bridge_status(bridge, |error| unsafe {
                    native_storage_revoke_package_installer_file_bridge(
                        bridge,
                        error.as_mut_ptr(),
                        error.len(),
                    )
                });
                unsafe {
                    native_storage_destroy_package_installer_file_bridge(bridge);
                }
            } else {
                unsafe {
                    drop(Box::from_raw(
                        callback_context.cast::<WriterCallbackContext>(),
                    ));
                }
                self.finish_writer(&request.lease, request.writer_generation);
            }
            return Err("PackageInstaller FileBridge returned no client descriptor".to_owned().into());
        }
        control.set_bridge(bridge as usize);
        let client_fd = unsafe {
            // C++ transfers sole ownership of this socket endpoint on success.
            ParcelFileDescriptor::new(File::from_raw_fd(client_fd))
        };
        // Keep the registry slot in Opening until the worker is live. A terminal transition
        // waits for Opening rather than racing a raw bridge pointer to destruction.
        if let Err(error) = control.activate() {
            let _ = control.revoke();
            return Err(error.into());
        }
        if let Err(error) = self.publish_writer(
            &request.lease,
            request.writer_generation,
            &control,
            &deliver_closed,
        ) {
            let _ = control.revoke();
            return Err(error.into());
        }
        Ok(OpenedStageWrite { client_fd, control })
    }

    /// Performs API-34's synchronous reverse-mode stage copy while publishing the operation as a
    /// live writer in the same registry used by FileBridge and terminal cleanup.
    pub fn stage_file(
        &self,
        request: StageWriteRequest,
        source: &ParcelFileDescriptor,
        sensitive: bool,
    ) -> Result<(), StageWriteFailure> {
        validate_write_request(&request)?;
        if sensitive != (request.mode == 0o640) {
            return Err("PackageInstaller sensitive stage mode disagrees with request".to_owned().into());
        }
        self.reserve_writer(&request)?;
        let result = (|| -> Result<(), StageWriteFailure> {
            let path = c_string(
                &request.lease.directory_identity.canonical_path,
                "PackageInstaller stage directory",
            )?;
            let name = c_string(&request.name, "PackageInstaller stage file name")?;
            let mut target_fd = -1;
            call_status(|error| unsafe {
                native_storage_open_stage_file(
                    path.as_ptr(),
                    request.lease.directory_identity.device,
                    request.lease.directory_identity.inode,
                    name.as_ptr(),
                    request.mode,
                    &mut target_fd,
                    error.as_mut_ptr(),
                    error.len(),
                )
            })?;
            if target_fd < 0 {
                return Err("PackageInstaller stage copy returned no target fd".to_owned().into());
            }
            let target_fd = unsafe { OwnedFd::from_raw_fd(target_fd) };
            if request.length_bytes > 0 {
                self.inner.allocator.allocate_bytes(
                    target_fd.as_raw_fd(),
                    request.length_bytes,
                    &request,
                )?;
            }
            call_status(|error| unsafe {
                native_storage_copy_stage_file(
                    target_fd.as_raw_fd(),
                    source.as_raw_fd(),
                    request.offset_bytes,
                    request.length_bytes,
                    error.as_mut_ptr(),
                    error.len(),
                )
            }).map_err(Into::into)
        })();
        self.finish_writer(&request.lease, request.writer_generation);
        result
    }

    /// Returns the current top-level stage entries in the underlying directory iteration order.
    pub fn list_stage(&self, lease: &StageLease) -> Result<Vec<String>, String> {
        let slot = self.slot_for_live_lease(lease)?;
        let root = c_string(&slot.root.canonical_path, "PackageInstaller stage root")?;
        let leaf = c_string(&slot.leaf, "PackageInstaller stage leaf")?;
        let mut context = StageNameEnumerationContext::default();
        call_status(|error| unsafe {
            native_storage_list_package_installer_stage(
                root.as_ptr(),
                leaf.as_ptr(),
                lease.directory_identity.device,
                lease.directory_identity.inode,
                stage_name_callback,
                (&mut context as *mut StageNameEnumerationContext).cast(),
                error.as_mut_ptr(),
                error.len(),
            )
        })?;
        if context.invalid {
            return Err("PackageInstaller stage returned an invalid entry name".to_owned());
        }
        self.slot_for_active_lease(lease)?;
        Ok(context.names)
    }

    /// Opens one regular top-level stage file read-only against the live directory capability.
    pub fn open_read(
        &self,
        lease: &StageLease,
        name: &str,
    ) -> Result<ParcelFileDescriptor, String> {
        if !valid_stage_file_name(name) || name.as_bytes().contains(&b'\\') {
            return Err("invalid PackageInstaller stage read name".to_owned());
        }
        let slot = self.slot_for_live_lease(lease)?;
        let root = c_string(&slot.root.canonical_path, "PackageInstaller stage root")?;
        let leaf = c_string(&slot.leaf, "PackageInstaller stage leaf")?;
        let name = c_string(name, "PackageInstaller stage read name")?;
        let mut fd = -1;
        let mut device = 0;
        let mut inode = 0;
        call_status(|error| unsafe {
            native_storage_open_package_installer_stage_read(
                root.as_ptr(),
                leaf.as_ptr(),
                lease.directory_identity.device,
                lease.directory_identity.inode,
                name.as_ptr(),
                &mut fd,
                &mut device,
                &mut inode,
                error.as_mut_ptr(),
                error.len(),
            )
        })?;
        if fd < 0 || device == 0 || inode == 0 {
            if fd >= 0 {
                unsafe { drop(File::from_raw_fd(fd)) };
            }
            return Err("PackageInstaller stage read returned an invalid file identity".to_owned());
        }
        self.slot_for_active_lease(lease)?;
        Ok(unsafe { ParcelFileDescriptor::new(File::from_raw_fd(fd)) })
    }

    /// Creates or reuses one API-34 zero-mode split-removal marker.
    pub fn create_remove_marker(
        &self,
        lease: &StageLease,
        marker_name: &str,
    ) -> Result<(), String> {
        if !valid_stage_file_name(marker_name) || marker_name.as_bytes().contains(&b'\\') {
            return Err("invalid PackageInstaller remove marker name".to_owned());
        }
        let slot = self.slot_for_live_lease(lease)?;
        let root = c_string(&slot.root.canonical_path, "PackageInstaller stage root")?;
        let leaf = c_string(&slot.leaf, "PackageInstaller stage leaf")?;
        let marker = c_string(marker_name, "PackageInstaller remove marker")?;
        call_status(|error| unsafe {
            native_storage_create_package_installer_remove_marker(
                root.as_ptr(),
                leaf.as_ptr(),
                lease.directory_identity.device,
                lease.directory_identity.inode,
                marker.as_ptr(),
                error.as_mut_ptr(),
                error.len(),
            )
        })?;
        self.slot_for_active_lease(lease).map(|_| ())
    }

    /// Removes one top-level stage entry; an already absent entry matches `File.delete()`'s
    /// ignored false result at the PackageInstaller call sites.
    pub fn remove_path(&self, lease: &StageLease, name: &str) -> Result<(), String> {
        if !valid_stage_file_name(name) || name.as_bytes().contains(&b'\\') {
            return Err("invalid PackageInstaller stage removal name".to_owned());
        }
        let slot = self.slot_for_live_lease(lease)?;
        remove_exact_stage_path(&slot, lease, name)?;
        self.slot_for_active_lease(lease).map(|_| ())
    }

    /// Hard-links the caller-selected system path into the stage, then performs the exact
    /// non-recursive SELinux restorecon. A relabel or currentness failure removes the new link.
    pub fn stage_via_hard_link(&self, lease: &StageLease, target: &str) -> Result<(), String> {
        let slot = self.slot_for_live_lease(lease)?;
        let target_name = Path::new(target)
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| valid_stage_file_name(name) && !name.as_bytes().contains(&b'\\'))
            .ok_or_else(|| "PackageInstaller hard-link source has no valid basename".to_owned())?
            .to_owned();
        let root = c_string(&slot.root.canonical_path, "PackageInstaller stage root")?;
        let leaf = c_string(&slot.leaf, "PackageInstaller stage leaf")?;
        let target = c_string(target, "PackageInstaller hard-link source")?;
        let mut destination_path = [0; STAGE_PATH_CAPACITY];
        let mut destination_fd = -1;
        let mut device = 0;
        let mut inode = 0;
        call_status(|error| unsafe {
            native_storage_link_package_installer_stage_file(
                root.as_ptr(),
                leaf.as_ptr(),
                lease.directory_identity.device,
                lease.directory_identity.inode,
                target.as_ptr(),
                destination_path.as_mut_ptr(),
                destination_path.len(),
                &mut destination_fd,
                &mut device,
                &mut inode,
                error.as_mut_ptr(),
                error.len(),
            )
        })?;
        if destination_fd < 0 || device == 0 || inode == 0 {
            if destination_fd >= 0 {
                unsafe { drop(OwnedFd::from_raw_fd(destination_fd)) };
            }
            let error = "PackageInstaller hard link returned an invalid file identity".to_owned();
            return match remove_exact_stage_path(&slot, lease, &target_name) {
                Ok(()) => Err(error),
                Err(cleanup) => Err(format!(
                    "{error}; removing rejected hard link also failed: {cleanup}"
                )),
            };
        }
        let destination_fd = unsafe { OwnedFd::from_raw_fd(destination_fd) };
        let destination_bytes = destination_path
            .iter()
            .map(|byte| *byte as u8)
            .collect::<Vec<_>>();
        let destination = destination_bytes
            .iter()
            .position(|byte| *byte == 0)
            .ok_or_else(|| "PackageInstaller hard-link path was not terminated".to_owned())
            .and_then(|end| {
                CStr::from_bytes_with_nul(&destination_bytes[..=end])
                    .map_err(|_| "PackageInstaller hard-link path was not terminated".to_owned())
            })
            .and_then(|path| {
                path.to_str()
                    .map(str::to_owned)
                    .map_err(|_| "PackageInstaller hard-link path was not UTF-8".to_owned())
            });
        let destination = match destination {
            Ok(destination) => destination,
            Err(error) => {
                return match remove_exact_stage_path(&slot, lease, &target_name) {
                    Ok(()) => Err(error),
                    Err(cleanup) => Err(format!(
                        "{error}; removing rejected hard link also failed: {cleanup}"
                    )),
                };
            }
        };
        let restore = self.inner.selinux.restorecon_hardlinked_stage_file(
            &destination,
            destination_fd.as_fd(),
            device,
            inode,
        );
        let current = self.slot_for_active_lease(lease).map(|_| ());
        if let Err(error) = restore.and(current) {
            if let Err(cleanup) = remove_exact_stage_path(&slot, lease, &target_name) {
                return Err(format!(
                    "{error}; removing rejected hard link also failed: {cleanup}"
                ));
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn enumerate_validation_files(
        &self,
        lease: &StageLease,
    ) -> Result<Vec<PackageInstallerValidationFile>, PackageInstallerValidationStorageError> {
        let mut registry = lock_registry(&self.inner)
            .map_err(PackageInstallerValidationStorageError::AuthorityUnavailable)?;
        let entry = registry
            .entries
            .get_mut(&lease.request.session_id)
            .ok_or(PackageInstallerValidationStorageError::StaleCapability)?;
        activate_lease(entry, lease)
            .map_err(|_| PackageInstallerValidationStorageError::StaleCapability)?;
        if active_transitioning(entry)
            .map_err(|_| PackageInstallerValidationStorageError::StaleCapability)?
        {
            return Err(PackageInstallerValidationStorageError::StaleCapability);
        }
        let slot = entry.slot.clone();
        let root = validation_c_string(&slot.root.canonical_path)?;
        let leaf = validation_c_string(&slot.leaf)?;
        let mut context = ValidationEnumerationContext {
            lease: lease.clone(),
            files: Vec::new(),
            failure: None,
        };
        let mut error = [0; STORAGE_ERROR_CAPACITY];
        let status = unsafe {
            native_storage_enumerate_package_installer_validation_files(
                root.as_ptr(),
                leaf.as_ptr(),
                lease.directory_identity.device,
                lease.directory_identity.inode,
                validation_file_callback,
                (&mut context as *mut ValidationEnumerationContext).cast(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if let Some(failure) = context.failure {
            return Err(failure);
        }
        validation_native_result(status, &error)?;
        let entry = registry
            .entries
            .get(&lease.request.session_id)
            .ok_or(PackageInstallerValidationStorageError::StaleCapability)?;
        validate_active_lease(entry, lease)
            .map_err(|_| PackageInstallerValidationStorageError::StaleCapability)?;
        Ok(context.files)
    }

    pub fn revalidate_validation_file(
        &self,
        file: &mut PackageInstallerValidationFile,
    ) -> Result<(), PackageInstallerValidationStorageError> {
        validate_validation_name(file.name())?;
        let registry = lock_registry(&self.inner)
            .map_err(PackageInstallerValidationStorageError::AuthorityUnavailable)?;
        let entry = registry
            .entries
            .get(&file.lease().request.session_id)
            .ok_or(PackageInstallerValidationStorageError::StaleCapability)?;
        validate_active_lease(entry, file.lease())
            .map_err(|_| PackageInstallerValidationStorageError::StaleCapability)?;
        if active_transitioning(entry)
            .map_err(|_| PackageInstallerValidationStorageError::StaleCapability)?
        {
            return Err(PackageInstallerValidationStorageError::StaleCapability);
        }
        let slot = entry.slot.clone();
        let (identity, descriptor) =
            revalidate_validation_file_native(&slot, file.lease(), file.name(), file.identity())?;
        let name = file.name().to_owned();
        *file =
            PackageInstallerValidationFile::new(file.lease().clone(), name, identity, descriptor)
                .map_err(PackageInstallerValidationStorageError::AuthorityUnavailable)?;
        Ok(())
    }

    pub fn rename_validation_file(
        &self,
        file: &mut PackageInstallerValidationFile,
        target_name: &str,
    ) -> Result<(), PackageInstallerValidationStorageError> {
        validate_validation_name(file.name())?;
        validate_validation_name(target_name)?;
        let registry = lock_registry(&self.inner)
            .map_err(PackageInstallerValidationStorageError::AuthorityUnavailable)?;
        let entry = registry
            .entries
            .get(&file.lease().request.session_id)
            .ok_or(PackageInstallerValidationStorageError::StaleCapability)?;
        validate_active_lease(entry, file.lease())
            .map_err(|_| PackageInstallerValidationStorageError::StaleCapability)?;
        if active_transitioning(entry)
            .map_err(|_| PackageInstallerValidationStorageError::StaleCapability)?
        {
            return Err(PackageInstallerValidationStorageError::StaleCapability);
        }
        let slot = entry.slot.clone();
        let root = validation_c_string(&slot.root.canonical_path)?;
        let leaf = validation_c_string(&slot.leaf)?;
        let source = validation_c_string(file.name())?;
        let target = validation_c_string(target_name)?;
        let previous_identity = file.identity();
        let mut native = NativeStorageValidationFileIdentity::default();
        let mut error = [0; STORAGE_ERROR_CAPACITY];
        let status = unsafe {
            native_storage_rename_package_installer_validation_file(
                root.as_ptr(),
                leaf.as_ptr(),
                file.lease().directory_identity.device,
                file.lease().directory_identity.inode,
                source.as_ptr(),
                previous_identity.device(),
                previous_identity.inode(),
                previous_identity.size(),
                target.as_ptr(),
                &mut native,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        validation_native_result(status, &error)?;
        let identity = validation_identity(native)?;
        if identity != previous_identity {
            return Err(PackageInstallerValidationStorageError::StaleCapability);
        }
        file.replace_name_and_identity(target_name.to_owned(), identity)
            .map_err(PackageInstallerValidationStorageError::AuthorityUnavailable)
    }

    pub fn write_validation_sidecar(
        &self,
        lease: &StageLease,
        name: &str,
        bytes: &[u8],
    ) -> Result<PackageInstallerValidationFile, PackageInstallerValidationStorageError> {
        validate_validation_name(name)?;
        let registry = lock_registry(&self.inner)
            .map_err(PackageInstallerValidationStorageError::AuthorityUnavailable)?;
        let entry = registry
            .entries
            .get(&lease.request.session_id)
            .ok_or(PackageInstallerValidationStorageError::StaleCapability)?;
        validate_active_lease(entry, lease)
            .map_err(|_| PackageInstallerValidationStorageError::StaleCapability)?;
        if active_transitioning(entry)
            .map_err(|_| PackageInstallerValidationStorageError::StaleCapability)?
        {
            return Err(PackageInstallerValidationStorageError::StaleCapability);
        }
        let slot = entry.slot.clone();
        let root = validation_c_string(&slot.root.canonical_path)?;
        let leaf = validation_c_string(&slot.leaf)?;
        let name_c = validation_c_string(name)?;
        let mut native = NativeStorageValidationFileIdentity::default();
        let mut error = [0; STORAGE_ERROR_CAPACITY];
        let status = unsafe {
            native_storage_write_package_installer_validation_sidecar(
                root.as_ptr(),
                leaf.as_ptr(),
                lease.directory_identity.device,
                lease.directory_identity.inode,
                name_c.as_ptr(),
                bytes.as_ptr(),
                bytes.len(),
                &mut native,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status == 1 {
            return Err(PackageInstallerValidationStorageError::IncrementalOwnerRequired);
        }
        validation_native_result(status, &error)?;
        let identity = validation_identity(native)?;
        let (rechecked, descriptor) =
            revalidate_validation_file_native(&slot, lease, name, identity)?;
        if rechecked != identity {
            return Err(PackageInstallerValidationStorageError::StaleCapability);
        }
        PackageInstallerValidationFile::new(lease.clone(), name.to_owned(), identity, descriptor)
            .map_err(PackageInstallerValidationStorageError::AuthorityUnavailable)
    }

    pub fn open_inherited_validation_source(
        &self,
        canonical_path: &str,
    ) -> Result<PackageInstallerInheritedFileSource, PackageInstallerValidationStorageError> {
        if !canonical_absolute_path(canonical_path) || canonical_path == "/" {
            return Err(PackageInstallerValidationStorageError::InvalidName);
        }
        let path = validation_c_string(canonical_path)?;
        let mut native = NativeStorageValidationFileIdentity::default();
        let mut fd = -1;
        let mut error = [0; STORAGE_ERROR_CAPACITY];
        let status = unsafe {
            native_storage_open_package_installer_inherited_source(
                path.as_ptr(),
                &mut native,
                &mut fd,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if let Err(result) = validation_native_result(status, &error) {
            if fd >= 0 {
                unsafe { drop(OwnedFd::from_raw_fd(fd)) };
            }
            return Err(result);
        }
        if fd < 0 {
            return Err(PackageInstallerValidationStorageError::Filesystem {
                status: -EIO,
                message: "inherited-file source returned no descriptor".to_owned(),
            });
        }
        let descriptor = unsafe { ParcelFileDescriptor::new(File::from_raw_fd(fd)) };
        let identity = validation_identity(native)?;
        Ok(PackageInstallerInheritedFileSource::new(
            identity, descriptor,
        ))
    }

    pub fn materialize_inherited_validation_file(
        &self,
        lease: &StageLease,
        source: &PackageInstallerInheritedFileSource,
        target_relative: &str,
        materialization: PackageInstallerInheritedMaterialization,
    ) -> Result<PackageInstallerMaterializedInheritedFile, PackageInstallerValidationStorageError>
    {
        validate_validation_relative_path(target_relative)?;
        let registry = lock_registry(&self.inner)
            .map_err(PackageInstallerValidationStorageError::AuthorityUnavailable)?;
        let entry = registry
            .entries
            .get(&lease.request.session_id)
            .ok_or(PackageInstallerValidationStorageError::StaleCapability)?;
        validate_active_lease(entry, lease)
            .map_err(|_| PackageInstallerValidationStorageError::StaleCapability)?;
        if active_transitioning(entry)
            .map_err(|_| PackageInstallerValidationStorageError::StaleCapability)?
        {
            return Err(PackageInstallerValidationStorageError::StaleCapability);
        }
        let slot = entry.slot.clone();
        let root = validation_c_string(&slot.root.canonical_path)?;
        let leaf = validation_c_string(&slot.leaf)?;
        let target = validation_c_string(target_relative)?;
        let mode = match materialization {
            PackageInstallerInheritedMaterialization::ExactLink => 1,
            PackageInstallerInheritedMaterialization::AtomicCopy => 2,
        };
        let mut native = NativeStorageValidationFileIdentity::default();
        let mut target_fd = -1;
        let mut error = [0; STORAGE_ERROR_CAPACITY];
        let status = unsafe {
            native_storage_materialize_package_installer_inherited_file(
                root.as_ptr(),
                leaf.as_ptr(),
                lease.directory_identity.device,
                lease.directory_identity.inode,
                source.descriptor().as_raw_fd(),
                source.identity().device(),
                source.identity().inode(),
                source.identity().size(),
                target.as_ptr(),
                mode,
                &mut native,
                &mut target_fd,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status == 1 {
            return Err(PackageInstallerValidationStorageError::IncrementalOwnerRequired);
        }
        if let Err(result) = validation_native_result(status, &error) {
            if target_fd >= 0 {
                unsafe { drop(OwnedFd::from_raw_fd(target_fd)) };
            }
            return Err(result);
        }
        if target_fd < 0 {
            return Err(PackageInstallerValidationStorageError::Filesystem {
                status: -EIO,
                message: "inherited-file materialization returned no descriptor".to_owned(),
            });
        }
        let target_descriptor = unsafe { ParcelFileDescriptor::new(File::from_raw_fd(target_fd)) };
        let identity = validation_identity(native)?;
        if identity.size() != source.identity().size()
            || (materialization == PackageInstallerInheritedMaterialization::ExactLink
                && identity != source.identity())
        {
            return Err(PackageInstallerValidationStorageError::StaleCapability);
        }
        PackageInstallerMaterializedInheritedFile::new(
            target_relative.to_owned(),
            identity,
            target_descriptor,
        )
        .map_err(PackageInstallerValidationStorageError::AuthorityUnavailable)
    }

    /// Performs API-34's synchronous target-existence edge without handing Package a path. The
    /// returned receipt binds the later background reopen to this exact lease and APK inode.
    pub fn verify_checksum_target(
        &self,
        lease: &StageLease,
        apk_name: &str,
    ) -> Result<PackageInstallerChecksumTarget, PackageInstallerChecksumStorageError> {
        validate_checksum_apk_name(apk_name)?;
        let slot = self.checksum_slot_for_lease(lease, true)?;
        let root = checksum_c_string(&slot.root.canonical_path)?;
        let leaf = checksum_c_string(&slot.leaf)?;
        let name = checksum_c_string(apk_name)?;
        let mut identity = NativeStorageChecksumFileIdentity::default();
        let mut error = [0; STORAGE_ERROR_CAPACITY];
        let status = unsafe {
            native_storage_probe_package_installer_checksum_target(
                root.as_ptr(),
                leaf.as_ptr(),
                lease.directory_identity.device,
                lease.directory_identity.inode,
                name.as_ptr(),
                &mut identity,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        checksum_native_result(status, &error, true)?;
        // A terminal transition may have begun while the filesystem operation ran. Do not mint
        // a receipt unless the same live generation is still authoritative afterwards.
        self.checksum_slot_for_lease(lease, false)?;
        Ok(PackageInstallerChecksumTarget {
            lease: lease.clone(),
            apk_name: apk_name.to_owned(),
            identity: checksum_identity(identity)?,
        })
    }

    /// Opens the exact target receipt and optional `.digests`/`.digests.signature` companions
    /// beneath one verified directory fd. Every descriptor is read-only and O_NOFOLLOW.
    pub fn open_checksum_fd_bundle(
        &self,
        target: &PackageInstallerChecksumTarget,
    ) -> Result<PackageInstallerChecksumFdBundle, PackageInstallerChecksumStorageError> {
        validate_checksum_apk_name(&target.apk_name)?;
        validate_checksum_identity(target.identity)?;
        let slot = self.checksum_slot_for_lease(&target.lease, false)?;
        let root = checksum_c_string(&slot.root.canonical_path)?;
        let leaf = checksum_c_string(&slot.leaf)?;
        let name = checksum_c_string(&target.apk_name)?;
        let mut native = NativeStorageChecksumFileBundle {
            apk_fd: -1,
            digests_fd: -1,
            signature_fd: -1,
            apk_identity: NativeStorageChecksumFileIdentity::default(),
            digests_identity: NativeStorageChecksumFileIdentity::default(),
            signature_identity: NativeStorageChecksumFileIdentity::default(),
        };
        let mut error = [0; STORAGE_ERROR_CAPACITY];
        let status = unsafe {
            native_storage_open_package_installer_checksum_bundle(
                root.as_ptr(),
                leaf.as_ptr(),
                target.lease.directory_identity.device,
                target.lease.directory_identity.inode,
                name.as_ptr(),
                target.identity.device,
                target.identity.inode,
                &mut native,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        checksum_native_result(status, &error, false)?;

        // Take ownership of every returned fd before validating the native success shape so a
        // malformed bridge response cannot leak a later companion descriptor.
        let apk_fd = owned_checksum_fd(native.apk_fd);
        let digests_fd = owned_checksum_fd(native.digests_fd);
        let signature_fd = owned_checksum_fd(native.signature_fd);
        let apk = checksum_file(apk_fd, native.apk_identity, true)?
            .ok_or_else(|| checksum_protocol_error("checksum bundle omitted its APK descriptor"))?;
        if apk.identity != target.identity {
            return Err(PackageInstallerChecksumStorageError::StaleCapability);
        }
        let digests = checksum_file(digests_fd, native.digests_identity, false)?;
        let signature = checksum_file(signature_fd, native.signature_identity, false)?;
        if signature.is_some() && digests.is_none() {
            return Err(checksum_protocol_error(
                "checksum bundle returned a signature without digests",
            ));
        }
        self.checksum_slot_for_lease(&target.lease, false)?;
        Ok(PackageInstallerChecksumFdBundle {
            target: target.clone(),
            apk,
            digests,
            signature,
        })
    }

    /// Rechecks IncFS availability on the exact open APK, preserving the API-34 retry decision
    /// without a path lookup. Non-IncFS files are explicitly distinguished from fully loaded
    /// IncFS files for diagnostics and conformance tests.
    pub fn recheck_checksum_fully_loaded(
        &self,
        bundle: &PackageInstallerChecksumFdBundle,
    ) -> Result<PackageInstallerChecksumLoadState, PackageInstallerChecksumStorageError> {
        self.checksum_slot_for_lease(&bundle.target.lease, false)?;
        let mut state = -1;
        let mut error = [0; STORAGE_ERROR_CAPACITY];
        let status = unsafe {
            native_storage_recheck_package_installer_checksum_fully_loaded(
                bundle.apk.fd.as_raw_fd(),
                bundle.apk.identity.device,
                bundle.apk.identity.inode,
                &mut state,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        checksum_native_result(status, &error, false)?;
        self.checksum_slot_for_lease(&bundle.target.lease, false)?;
        match state {
            0 => Ok(PackageInstallerChecksumLoadState::NotIncremental),
            1 => Ok(PackageInstallerChecksumLoadState::IncrementalFullyLoaded),
            2 => Ok(PackageInstallerChecksumLoadState::IncrementalMissingBlocks),
            _ => Err(checksum_protocol_error(
                "checksum load-state bridge returned an unknown state",
            )),
        }
    }

    /// Returns only a digest already enforced for this exact fd. IncFS v4 signature trust remains
    /// Package/apkverify authority and therefore accompanies, rather than being interpreted as,
    /// installer identity here.
    pub fn checksum_enforced_merkle_fact(
        &self,
        bundle: &PackageInstallerChecksumFdBundle,
    ) -> Result<Option<PackageInstallerChecksumMerkleFact>, PackageInstallerChecksumStorageError>
    {
        self.checksum_slot_for_lease(&bundle.target.lease, false)?;
        let mut native = NativeStorageChecksumMerkleFact {
            kind: 0,
            file_size: 0,
            salt_size: 0,
            incfs_signature_size: 0,
            digest: [0; CHECKSUM_SHA256_SIZE],
            salt: [0; CHECKSUM_SALT_CAPACITY],
            incfs_signature: [0; CHECKSUM_INCFS_SIGNATURE_CAPACITY],
        };
        let mut error = [0; STORAGE_ERROR_CAPACITY];
        let status = unsafe {
            native_storage_get_package_installer_checksum_merkle_fact(
                bundle.apk.fd.as_raw_fd(),
                bundle.apk.identity.device,
                bundle.apk.identity.inode,
                &mut native,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        checksum_native_result(status, &error, false)?;
        self.checksum_slot_for_lease(&bundle.target.lease, false)?;
        match native.kind {
            0 => Ok(None),
            1 if native.salt_size == 0 && native.incfs_signature_size == 0 => Ok(Some(
                PackageInstallerChecksumMerkleFact::FsVeritySha256(native.digest),
            )),
            2 if (native.salt_size as usize) <= native.salt.len()
                && (native.incfs_signature_size as usize) <= native.incfs_signature.len()
                && native.incfs_signature_size != 0
                && native.file_size == bundle.apk.identity.size =>
            {
                Ok(Some(PackageInstallerChecksumMerkleFact::IncFsV4Sha2564k {
                    raw_root_hash: native.digest,
                    salt: native.salt[..native.salt_size as usize].to_vec(),
                    file_size: native.file_size,
                    v4_signature: native.incfs_signature[..native.incfs_signature_size as usize]
                        .to_vec(),
                }))
            }
            _ => Err(checksum_protocol_error(
                "checksum Merkle bridge returned an invalid fact",
            )),
        }
    }

    /// Best-effort API-34 invalid-companion cleanup. Only companion identities returned in this
    /// bundle are candidates; a missing or replaced name is preserved and reported. Holding the
    /// existing registry lock serializes this exact-name check/unlink with Storage-mediated stage
    /// writers and terminal transitions without adding state or a worker.
    pub fn remove_invalid_checksum_companions(
        &self,
        bundle: &PackageInstallerChecksumFdBundle,
    ) -> PackageInstallerChecksumCleanupReport {
        let digests_name = bundle
            .target
            .apk_name
            .strip_suffix(".apk")
            .map(|base| format!("{base}.digests"));
        let signature_name = digests_name
            .as_ref()
            .map(|digests| format!("{digests}.signature"));
        let mut report = PackageInstallerChecksumCleanupReport {
            digests: None,
            signature: None,
        };
        let mut registry = match lock_registry(&self.inner) {
            Ok(registry) => registry,
            Err(error) => {
                let failure = PackageInstallerChecksumCleanupStatus::Failed(
                    PackageInstallerChecksumStorageError::AuthorityUnavailable(error),
                );
                report.digests = bundle.digests.as_ref().map(|_| failure.clone());
                report.signature = bundle.signature.as_ref().map(|_| failure);
                return report;
            }
        };
        let entry = match registry
            .entries
            .get_mut(&bundle.target.lease.request.session_id)
        {
            Some(entry) => entry,
            None => {
                let failure = PackageInstallerChecksumCleanupStatus::Failed(
                    PackageInstallerChecksumStorageError::StaleCapability,
                );
                report.digests = bundle.digests.as_ref().map(|_| failure.clone());
                report.signature = bundle.signature.as_ref().map(|_| failure);
                return report;
            }
        };
        if validate_active_lease(entry, &bundle.target.lease).is_err()
            || active_transitioning(entry).unwrap_or(true)
        {
            let failure = PackageInstallerChecksumCleanupStatus::Failed(
                PackageInstallerChecksumStorageError::StaleCapability,
            );
            report.digests = bundle.digests.as_ref().map(|_| failure.clone());
            report.signature = bundle.signature.as_ref().map(|_| failure);
            return report;
        }
        let slot = entry.slot.clone();
        let root = checksum_c_string(&slot.root.canonical_path);
        let leaf = checksum_c_string(&slot.leaf);
        let (root, leaf) = match (root, leaf) {
            (Ok(root), Ok(leaf)) => (root, leaf),
            (Err(error), _) | (_, Err(error)) => {
                let failure = PackageInstallerChecksumCleanupStatus::Failed(error);
                report.digests = bundle.digests.as_ref().map(|_| failure.clone());
                report.signature = bundle.signature.as_ref().map(|_| failure);
                return report;
            }
        };
        if let (Some(file), Some(name)) = (&bundle.digests, digests_name.as_deref()) {
            report.digests = Some(remove_exact_checksum_companion(
                &root,
                &leaf,
                &bundle.target.lease,
                name,
                file.identity,
            ));
        }
        if let (Some(file), Some(name)) = (&bundle.signature, signature_name.as_deref()) {
            report.signature = Some(remove_exact_checksum_companion(
                &root,
                &leaf,
                &bundle.target.lease,
                name,
                file.identity,
            ));
        }
        drop(registry);
        report
    }

    /// Retires a capability while preserving the directory for a transfer.  A later
    /// `ensure_stage` must issue a fresh receipt; no old writer or lease remains usable.
    pub fn release_stage_lease(&self, lease: StageLease) -> Result<(), String> {
        let controls = self.begin_transition(&lease)?;
        if let Err(error) = revoke_controls(&controls) {
            self.restore_active_transition(&lease)?;
            return Err(error);
        }
        self.wait_transition_drained(&lease)?;
        let mut registry = lock_registry(&self.inner)?;
        let entry = registry
            .entries
            .get_mut(&lease.request.session_id)
            .ok_or_else(|| stale_stage_error(lease.request.session_id, "release"))?;
        validate_active_lease(entry, &lease)?;
        if !active_transitioning(entry)? {
            return Err(stale_stage_error(lease.request.session_id, "release"));
        }
        entry.state = StageEntryState::Released;
        self.inner.changed.notify_all();
        Ok(())
    }

    /// Performs terminal removal only after FileBridge writers have been revoked and the
    /// mandatory Incremental seam has released any matching handle.  C++ rechecks the directory
    /// identity immediately before forwarding deletion to installd.
    pub fn remove_stage(&self, session_id: i32, lease: StageLease) -> Result<(), String> {
        if session_id != lease.request.session_id {
            return Err(
                "PackageInstaller stage removal session does not match its lease".to_owned(),
            );
        }
        let controls = self.begin_transition(&lease)?;
        if let Err(error) = revoke_controls(&controls) {
            self.restore_active_transition(&lease)?;
            return Err(error);
        }
        self.wait_transition_drained(&lease)?;
        let slot = self.slot_for_active_lease(&lease)?;
        verify_stage_directory(&slot, &lease.directory_identity)?;
        self.inner
            .incremental
            .cleanup_stage_before_remove(&lease.directory_identity.canonical_path);
        if let Err(error) = remove_stage_directory(&slot, &lease.directory_identity) {
            self.restore_active_transition(&lease)?;
            return Err(error);
        }
        let mut registry = lock_registry(&self.inner)?;
        let entry = registry
            .entries
            .get(&session_id)
            .ok_or_else(|| stale_stage_error(session_id, "remove"))?;
        validate_active_lease(entry, &lease)?;
        if !active_transitioning(entry)? {
            return Err(stale_stage_error(session_id, "remove"));
        }
        registry.entries.remove(&session_id);
        self.inner.changed.notify_all();
        Ok(())
    }

    /// Reclaims obsolete and orphan PackageInstaller stages for one low-storage volume.
    ///
    /// PackageInstaller supplies only the exact younger session identities to retain. This
    /// Storage authority serializes the volume against stage creation and terminal operations,
    /// revokes writers for every other live entry, revalidates each inode, invokes the mature
    /// Incremental cleanup edge, and removes both registered and discovered orphan directories.
    pub fn free_stage_dirs(
        &self,
        volume_uuid: Option<&str>,
        retained: Vec<StageLeaseRequest>,
    ) -> Result<(), String> {
        validate_volume_uuid(volume_uuid)?;
        let volume = volume_uuid.map(str::to_owned);
        let topology = self.inner.topology.topology()?;
        let roots = topology.roots_for_volume(volume_uuid);
        if roots.is_empty() {
            return Err(format!(
                "no mounted PackageInstaller stage roots for volume {:?}",
                volume_uuid
            ));
        }

        let mut retained_requests = BTreeMap::new();
        let mut retained_names = BTreeSet::new();
        for request in retained {
            if request.volume_uuid.as_deref() != volume_uuid {
                return Err(format!(
                    "PackageInstaller low-storage retention mixed volume {:?} into {:?}",
                    request.volume_uuid, volume_uuid
                ));
            }
            let slot = topology.slot_for_request(&request)?;
            if retained_requests
                .insert(request.session_id, request.clone())
                .is_some()
            {
                return Err(format!(
                    "duplicate retained PackageInstaller stage session {}",
                    request.session_id
                ));
            }
            if !retained_names.insert((slot.root.canonical_path, slot.leaf)) {
                return Err(format!(
                    "duplicate retained PackageInstaller stage path for session {}",
                    request.session_id
                ));
            }
        }

        let (removing_ids, controls) = {
            let mut registry = lock_registry(&self.inner)?;
            if !registry.reconciling_volumes.insert(volume.clone()) {
                return Err(format!(
                    "PackageInstaller stage volume {:?} is already transitioning",
                    volume_uuid
                ));
            }
            loop {
                if registry
                    .creating
                    .values()
                    .any(|creating| creating.request.volume_uuid == volume)
                {
                    registry = wait_registry(&self.inner, registry)?;
                    continue;
                }
                let mut blocked = false;
                let mut retained_identity_mismatch = None;
                for entry in registry
                    .entries
                    .values()
                    .filter(|entry| entry.request.volume_uuid == volume)
                {
                    if let Some(retained) = retained_requests.get(&entry.request.session_id) {
                        if retained != &entry.request {
                            retained_identity_mismatch = Some(entry.request.session_id);
                            break;
                        }
                        continue;
                    }
                    match &entry.state {
                        StageEntryState::Pending { transitioning, .. } => {
                            blocked |= *transitioning;
                        }
                        StageEntryState::Active {
                            transitioning,
                            writers,
                            ..
                        } => {
                            blocked |= *transitioning
                                || writers
                                    .values()
                                    .any(|writer| matches!(writer, WriterSlot::Opening));
                        }
                        StageEntryState::Released => {}
                    }
                }
                if let Some(session_id) = retained_identity_mismatch {
                    registry.reconciling_volumes.remove(&volume);
                    self.inner.changed.notify_all();
                    return Err(format!(
                        "retained PackageInstaller stage {session_id} changed identity"
                    ));
                }
                if blocked {
                    registry = wait_registry(&self.inner, registry)?;
                    continue;
                }
                break;
            }

            let mut removing_ids = Vec::new();
            let mut controls = Vec::new();
            for entry in registry
                .entries
                .values_mut()
                .filter(|entry| entry.request.volume_uuid == volume)
            {
                if retained_requests.contains_key(&entry.request.session_id) {
                    continue;
                }
                removing_ids.push(entry.request.session_id);
                match &mut entry.state {
                    StageEntryState::Pending { transitioning, .. } => *transitioning = true,
                    StageEntryState::Active {
                        transitioning,
                        writers,
                        ..
                    } => {
                        *transitioning = true;
                        controls.extend(writers.values().filter_map(|writer| match writer {
                            WriterSlot::Open(control) => Some(control.clone()),
                            WriterSlot::Opening => None,
                        }));
                    }
                    StageEntryState::Released => {}
                }
            }
            (removing_ids, controls)
        };

        let result = (|| {
            revoke_controls(&controls)?;
            let targets = {
                let mut registry = lock_registry(&self.inner)?;
                while removing_ids.iter().any(|session_id| {
                    registry.entries.get(session_id).map_or(false, |entry| {
                        matches!(&entry.state, StageEntryState::Active { writers, .. } if !writers.is_empty())
                    })
                }) {
                    registry = wait_registry(&self.inner, registry)?;
                }
                removing_ids
                    .iter()
                    .filter_map(|session_id| {
                        registry
                            .entries
                            .get(session_id)
                            .map(|entry| (*session_id, entry.slot.clone(), entry.identity.clone()))
                    })
                    .collect::<Vec<_>>()
            };

            let mut first_error = None;
            let mut removed_ids = Vec::new();
            let mut failed_names = BTreeSet::new();
            for (session_id, slot, identity) in targets {
                let removal = (|| {
                    verify_stage_directory(&slot, &identity)?;
                    self.inner
                        .incremental
                        .cleanup_stage_before_remove(&identity.canonical_path);
                    remove_stage_directory(&slot, &identity)
                })();
                match removal {
                    Ok(()) => removed_ids.push(session_id),
                    Err(error) => {
                        failed_names.insert((slot.root.canonical_path, slot.leaf));
                        if first_error.is_none() {
                            first_error = Some(error);
                        }
                    }
                }
            }
            if !removed_ids.is_empty() {
                let mut registry = lock_registry(&self.inner)?;
                for session_id in removed_ids {
                    registry.entries.remove(&session_id);
                }
                self.inner.changed.notify_all();
            }

            for root in &roots {
                if let Err(error) = verify_stage_root(root) {
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                    continue;
                }
                let directory = match fs::read_dir(&root.canonical_path) {
                    Ok(directory) => directory,
                    Err(error) => {
                        if first_error.is_none() {
                            first_error = Some(format!(
                                "enumerate PackageInstaller stage root {} failed: {error}",
                                root.canonical_path
                            ));
                        }
                        continue;
                    }
                };
                for candidate in directory {
                    let candidate = match candidate {
                        Ok(candidate) => candidate,
                        Err(error) => {
                            if first_error.is_none() {
                                first_error = Some(format!(
                                    "enumerate PackageInstaller stage root {} failed: {error}",
                                    root.canonical_path
                                ));
                            }
                            continue;
                        }
                    };
                    let Some(leaf) = candidate.file_name().to_str().map(str::to_owned) else {
                        continue;
                    };
                    if !is_reconcilable_directory_leaf(&leaf)
                        || retained_names.contains(&(root.canonical_path.clone(), leaf.clone()))
                        || failed_names.contains(&(root.canonical_path.clone(), leaf.clone()))
                    {
                        continue;
                    }
                    let slot = StageSlot {
                        root: root.clone(),
                        leaf,
                    };
                    let removal = (|| {
                        let identity = discover_stage_directory(&slot)?;
                        self.inner
                            .incremental
                            .cleanup_stage_before_remove(&identity.canonical_path);
                        remove_stage_directory(&slot, &identity)
                    })();
                    if let Err(error) = removal {
                        if first_error.is_none() {
                            first_error = Some(error);
                        }
                    }
                }
            }
            first_error.map_or(Ok(()), Err)
        })();

        let mut registry = lock_registry(&self.inner)?;
        for session_id in removing_ids {
            let Some(entry) = registry.entries.get_mut(&session_id) else {
                continue;
            };
            match &mut entry.state {
                StageEntryState::Pending { transitioning, .. }
                | StageEntryState::Active { transitioning, .. } => *transitioning = false,
                StageEntryState::Released => {}
            }
        }
        registry.reconciling_volumes.remove(&volume);
        self.inner.changed.notify_all();
        result
    }

    /// Invalidates every capability for one volume generation.  Storage calls this on an
    /// unmount/replacement before making a new topology observable; it revokes writers before
    /// discarding the registry so stale close/terminal calls cannot affect a new mount.
    pub fn invalidate_volume(&self, volume_uuid: Option<&str>) -> Result<(), String> {
        validate_volume_uuid(volume_uuid)?;
        let volume = volume_uuid.map(str::to_owned);
        let controls = {
            let mut registry = lock_registry(&self.inner)?;
            // Unmount/replacement wins over recovery.  Wait for an in-flight reconciliation to
            // release its root barrier, then invalidate every capability it may have reminted.
            while registry.reconciling_volumes.contains(&volume) {
                registry = wait_registry(&self.inner, registry)?;
            }
            registry.reconciling_volumes.insert(volume.clone());
            loop {
                if registry
                    .creating
                    .values()
                    .any(|creating| creating.request.volume_uuid == volume)
                {
                    registry = wait_registry(&self.inner, registry)?;
                    continue;
                }
                let mut controls = Vec::new();
                let mut has_opening_writer = false;
                for entry in registry.entries.values_mut() {
                    if entry.request.volume_uuid != volume {
                        continue;
                    }
                    if let StageEntryState::Active {
                        transitioning,
                        writers,
                        ..
                    } = &mut entry.state
                    {
                        *transitioning = true;
                        for writer in writers.values() {
                            match writer {
                                WriterSlot::Opening => has_opening_writer = true,
                                WriterSlot::Open(control) => controls.push(control.clone()),
                            }
                        }
                    }
                }
                if has_opening_writer {
                    registry = wait_registry(&self.inner, registry)?;
                    continue;
                }
                break controls;
            }
        };
        let revoke_result = revoke_controls(&controls);
        let mut registry = lock_registry(&self.inner)?;
        while registry.entries.values().any(|entry| {
            entry.request.volume_uuid == volume
                && matches!(
                    &entry.state,
                    StageEntryState::Active { writers, .. } if !writers.is_empty()
                )
        }) {
            registry = wait_registry(&self.inner, registry)?;
        }
        registry
            .entries
            .retain(|_, entry| entry.request.volume_uuid != volume);
        registry.reconciling_volumes.remove(&volume);
        self.inner.changed.notify_all();
        revoke_result
    }

    /// Storage-owned boot/private-volume reconciliation.  Package supplies only claimed session
    /// identities; Storage enumerates its roots and removes unclaimed candidates itself.
    pub fn reconcile_stages(
        &self,
        volume_uuid: Option<&str>,
        claimed: Vec<StageLeaseRequest>,
    ) -> Result<Vec<StageLeaseReceipt>, String> {
        validate_volume_uuid(volume_uuid)?;
        let volume = volume_uuid.map(str::to_owned);
        let topology = self.inner.topology.topology()?;
        let roots = topology.roots_for_volume(volume_uuid);
        if roots.is_empty() {
            return Err(format!(
                "no mounted PackageInstaller stage roots for volume {:?}",
                volume_uuid
            ));
        }
        let mut claimed_slots = BTreeMap::new();
        let mut claimed_names = BTreeSet::new();
        for request in &claimed {
            if request.volume_uuid.as_deref() != volume_uuid {
                return Err(format!(
                    "PackageInstaller reconciliation mixed volume {:?} into {:?}",
                    request.volume_uuid, volume_uuid
                ));
            }
            let slot = topology.slot_for_request(request)?;
            if claimed_slots
                .insert(request.session_id, (request.clone(), slot.clone()))
                .is_some()
            {
                return Err(format!(
                    "duplicate claimed PackageInstaller stage session {}",
                    request.session_id
                ));
            }
            if !claimed_names.insert((slot.root.canonical_path.clone(), slot.leaf.clone())) {
                return Err(format!(
                    "duplicate claimed PackageInstaller stage path for session {}",
                    request.session_id
                ));
            }
        }

        {
            let mut registry = lock_registry(&self.inner)?;
            if !registry.reconciling_volumes.insert(volume.clone()) {
                return Err(format!(
                    "PackageInstaller stage volume {:?} is already reconciling",
                    volume_uuid
                ));
            }
            if registry
                .creating
                .values()
                .any(|creating| creating.request.volume_uuid == volume)
                || registry
                    .entries
                    .values()
                    .any(|entry| entry.request.volume_uuid == volume)
            {
                registry.reconciling_volumes.remove(&volume);
                self.inner.changed.notify_all();
                return Err(format!(
                    "PackageInstaller reconciliation for volume {:?} requires quiescent writers",
                    volume_uuid
                ));
            }
        }

        let result = self.reconcile_volume_roots(&roots, &claimed_slots, &claimed_names);
        let mut registry = lock_registry(&self.inner)?;
        registry.reconciling_volumes.remove(&volume);
        self.inner.changed.notify_all();
        result
    }
}

impl PackageInstallerStorage for PackageInstallerStageAuthority {
    fn ensure_ready(&self) -> Result<(), String> {
        let topology = self.inner.topology.topology()?;
        for root in &topology.roots {
            verify_stage_root(root)?;
        }
        Ok(())
    }

    fn resolve_stage_location(
        &self,
        session_id: i32,
        params: &NativeInstallSessionParams,
    ) -> Result<Option<StageLocation>, String> {
        self.inner
            .topology
            .topology()?
            .resolve_stage_location(session_id, params)
            .map(Some)
    }

    fn resolved_base_code_path(
        &self,
        session_id: i32,
        stage: Option<&StageLocation>,
    ) -> Result<Option<String>, String> {
        let Some(stage) = stage else { return Ok(None) };
        let StageLocation::Directory(stage_path) = stage else {
            return Err(format!(
                "legacy external stage CID has no resolved base path for session {session_id}"
            ));
        };
        let (request, slot, identity, storage_generation) = {
            let registry = lock_registry(&self.inner)?;
            let Some(entry) = registry.entries.get(&session_id) else {
                return Ok(None);
            };
            if &entry.request.stage != stage {
                return Err(stale_stage_error(session_id, "resolved base path"));
            }
            match &entry.state {
                StageEntryState::Pending {
                    transitioning: false,
                    ..
                }
                | StageEntryState::Active {
                    transitioning: false,
                    ..
                } => {}
                StageEntryState::Pending {
                    transitioning: true,
                    ..
                }
                | StageEntryState::Active {
                    transitioning: true,
                    ..
                }
                | StageEntryState::Released => {
                    return Err(stale_stage_error(session_id, "resolved base path"));
                }
            }
            (
                entry.request.clone(),
                entry.slot.clone(),
                entry.identity.clone(),
                entry.storage_generation,
            )
        };
        if self.inner.topology.topology()?.slot_for_request(&request)? != slot {
            return Err(stale_stage_error(session_id, "mounted volume topology"));
        }
        let root = c_string(&slot.root.canonical_path, "PackageInstaller stage root")?;
        let leaf = c_string(&slot.leaf, "PackageInstaller stage leaf")?;
        let mut context = StageNameEnumerationContext::default();
        call_status(|error| unsafe {
            native_storage_list_package_installer_stage(
                root.as_ptr(),
                leaf.as_ptr(),
                identity.device,
                identity.inode,
                stage_name_callback,
                (&mut context as *mut StageNameEnumerationContext).cast(),
                error.as_mut_ptr(),
                error.len(),
            )
        })?;
        if context.invalid {
            return Err("PackageInstaller stage returned an invalid entry name".to_owned());
        }
        {
            let registry = lock_registry(&self.inner)?;
            let entry = registry
                .entries
                .get(&session_id)
                .ok_or_else(|| stale_stage_error(session_id, "resolved base path"))?;
            if entry.storage_generation != storage_generation
                || entry.identity != identity
                || &entry.request.stage != stage
                || active_transitioning(entry)?
                || matches!(entry.state, StageEntryState::Released)
            {
                return Err(stale_stage_error(session_id, "resolved base path"));
            }
        }
        Ok(context
            .names
            .into_iter()
            .find(|name| name.ends_with(".apk"))
            .map(|name| format!("{stage_path}/{name}")))
    }

    fn ensure_stage(&self, request: &StageLeaseRequest) -> Result<StageLeaseReceipt, String> {
        PackageInstallerStageAuthority::ensure_stage(self, request)
    }

    fn discard_stage_receipt(&self, receipt: StageLeaseReceipt) -> Result<(), String> {
        PackageInstallerStageAuthority::discard_stage_receipt(self, receipt)
    }

    fn open_write(
        &self,
        request: StageWriteRequest,
        on_closed: Box<dyn FnOnce(Result<(), String>) + Send>,
    ) -> Result<OpenedStageWrite, StageWriteFailure> {
        self.open_file_bridge_write(request, on_closed)
    }

    fn stage_file(
        &self,
        request: StageWriteRequest,
        source: &ParcelFileDescriptor,
        sensitive: bool,
    ) -> Result<(), StageWriteFailure> {
        PackageInstallerStageAuthority::stage_file(self, request, source, sensitive)
    }

    fn stage_via_hard_link(&self, stage: &StageLease, target: &str) -> Result<(), String> {
        PackageInstallerStageAuthority::stage_via_hard_link(self, stage, target)
    }

    fn open_read(&self, stage: &StageLease, name: &str) -> Result<ParcelFileDescriptor, String> {
        PackageInstallerStageAuthority::open_read(self, stage, name)
    }

    fn list_stage(&self, stage: &StageLease) -> Result<Vec<String>, String> {
        PackageInstallerStageAuthority::list_stage(self, stage)
    }

    fn create_remove_marker(&self, stage: &StageLease, marker_name: &str) -> Result<(), String> {
        PackageInstallerStageAuthority::create_remove_marker(self, stage, marker_name)
    }

    fn remove_path(&self, stage: &StageLease, name: &str) -> Result<(), String> {
        PackageInstallerStageAuthority::remove_path(self, stage, name)
    }

    fn enumerate_validation_files(
        &self,
        stage: &StageLease,
    ) -> Result<Vec<PackageInstallerValidationFile>, PackageInstallerValidationStorageError> {
        PackageInstallerStageAuthority::enumerate_validation_files(self, stage)
    }

    fn revalidate_validation_file(
        &self,
        file: &mut PackageInstallerValidationFile,
    ) -> Result<(), PackageInstallerValidationStorageError> {
        PackageInstallerStageAuthority::revalidate_validation_file(self, file)
    }

    fn rename_validation_file(
        &self,
        file: &mut PackageInstallerValidationFile,
        target_name: &str,
    ) -> Result<(), PackageInstallerValidationStorageError> {
        PackageInstallerStageAuthority::rename_validation_file(self, file, target_name)
    }

    fn write_validation_sidecar(
        &self,
        stage: &StageLease,
        name: &str,
        bytes: &[u8],
    ) -> Result<PackageInstallerValidationFile, PackageInstallerValidationStorageError> {
        PackageInstallerStageAuthority::write_validation_sidecar(self, stage, name, bytes)
    }

    fn open_inherited_validation_source(
        &self,
        canonical_path: &str,
    ) -> Result<PackageInstallerInheritedFileSource, PackageInstallerValidationStorageError> {
        PackageInstallerStageAuthority::open_inherited_validation_source(self, canonical_path)
    }

    fn materialize_inherited_validation_file(
        &self,
        stage: &StageLease,
        source: &PackageInstallerInheritedFileSource,
        target_relative: &str,
        materialization: PackageInstallerInheritedMaterialization,
    ) -> Result<PackageInstallerMaterializedInheritedFile, PackageInstallerValidationStorageError>
    {
        PackageInstallerStageAuthority::materialize_inherited_validation_file(
            self,
            stage,
            source,
            target_relative,
            materialization,
        )
    }

    fn reconcile_stages(
        &self,
        volume_uuid: Option<&str>,
        claimed: Vec<StageLeaseRequest>,
    ) -> Result<Vec<StageLeaseReceipt>, String> {
        PackageInstallerStageAuthority::reconcile_stages(self, volume_uuid, claimed)
    }

    fn free_stage_dirs(
        &self,
        volume_uuid: Option<&str>,
        retained: Vec<StageLeaseRequest>,
    ) -> Result<(), String> {
        PackageInstallerStageAuthority::free_stage_dirs(self, volume_uuid, retained)
    }

    fn release_stage_lease(&self, lease: StageLease) -> Result<(), String> {
        PackageInstallerStageAuthority::release_stage_lease(self, lease)
    }

    fn remove_stage(&self, session_id: i32, stage: StageLease) -> Result<(), String> {
        PackageInstallerStageAuthority::remove_stage(self, session_id, stage)
    }
}

impl PackageInstallerChecksumStorage for PackageInstallerStageAuthority {
    fn verify_checksum_target(
        &self,
        lease: &StageLease,
        apk_name: &str,
    ) -> Result<PackageInstallerChecksumTarget, PackageInstallerChecksumStorageError> {
        PackageInstallerStageAuthority::verify_checksum_target(self, lease, apk_name)
    }

    fn open_checksum_fd_bundle(
        &self,
        target: &PackageInstallerChecksumTarget,
    ) -> Result<PackageInstallerChecksumFdBundle, PackageInstallerChecksumStorageError> {
        PackageInstallerStageAuthority::open_checksum_fd_bundle(self, target)
    }

    fn recheck_checksum_fully_loaded(
        &self,
        bundle: &PackageInstallerChecksumFdBundle,
    ) -> Result<PackageInstallerChecksumLoadState, PackageInstallerChecksumStorageError> {
        PackageInstallerStageAuthority::recheck_checksum_fully_loaded(self, bundle)
    }

    fn checksum_enforced_merkle_fact(
        &self,
        bundle: &PackageInstallerChecksumFdBundle,
    ) -> Result<Option<PackageInstallerChecksumMerkleFact>, PackageInstallerChecksumStorageError>
    {
        PackageInstallerStageAuthority::checksum_enforced_merkle_fact(self, bundle)
    }

    fn remove_invalid_checksum_companions(
        &self,
        bundle: &PackageInstallerChecksumFdBundle,
    ) -> PackageInstallerChecksumCleanupReport {
        PackageInstallerStageAuthority::remove_invalid_checksum_companions(self, bundle)
    }
}

impl WriterCallbackContext {
    fn authorize(&self) -> Result<(), String> {
        let inner = self.authority.upgrade().ok_or_else(|| {
            stale_stage_error(
                self.request.lease.request.session_id,
                "FileBridge callback authority",
            )
        })?;
        authorize_live_writer(&inner, &self.request.lease, self.request.writer_generation)
    }

    fn allocate(&self, target_fd: i32, length_bytes: i64) -> Result<(), StageWriteFailure> {
        if target_fd < 0 || length_bytes <= 0 {
            return Err("invalid PackageInstaller FileBridge allocation callback".to_owned().into());
        }
        self.authorize()?;
        self.allocator
            .allocate_bytes(target_fd, length_bytes, &self.request)
            .map_err(StageWriteFailure::Original)
    }

    fn complete(self, result: Result<(), String>) {
        self.control.bridge_finished(result.clone());
        if let Some(inner) = self.authority.upgrade() {
            finish_writer_inner(&inner, &self.request.lease, self.request.writer_generation);
        }
        let callback = {
            let mut callback = match self.on_closed.lock() {
                Ok(callback) => callback,
                Err(poisoned) => poisoned.into_inner(),
            };
            callback.take()
        };
        if self.deliver_closed.swap(false, Ordering::AcqRel) {
            if let Some(callback) = callback {
                callback(result);
            }
        }
    }
}

extern "C" fn stage_writer_authorize_callback(
    callback_context: *mut c_void,
    error: *mut c_char,
    error_size: usize,
) -> i32 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if callback_context.is_null() {
            unsafe {
                write_callback_error(
                    error,
                    error_size,
                    "missing PackageInstaller FileBridge context",
                )
            };
            return -EINVAL;
        }
        let context = unsafe { &*(callback_context as *const WriterCallbackContext) };
        callback_result_status(context.authorize(), error, error_size, ESTALE)
    }))
    .unwrap_or_else(|_| {
        unsafe {
            write_callback_error(
                error,
                error_size,
                "PackageInstaller FileBridge callback panicked",
            )
        };
        -EIO
    })
}

extern "C" fn stage_writer_allocate_callback(
    callback_context: *mut c_void,
    target_fd: i32,
    length_bytes: i64,
    error: *mut c_char,
    error_size: usize,
    original_failure: *mut *mut c_void,
) -> i32 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if callback_context.is_null() {
            unsafe {
                write_callback_error(
                    error,
                    error_size,
                    "missing PackageInstaller FileBridge context",
                )
            };
            return -EINVAL;
        }
        let context = unsafe { &*(callback_context as *const WriterCallbackContext) };
        match context.allocate(target_fd, length_bytes) {
            Ok(()) => 0,
            Err(StageWriteFailure::Diagnostic(failure)) =>
                callback_result_status(Err(failure), error, error_size, EIO),
            Err(StageWriteFailure::Original(failure)) => {
                // Only this synchronous allocation callback can issue a failure;
                // C++ forwards it once to open_file_bridge_write before any worker.
                unsafe { *original_failure = failure.into_owned_handle(); }
                -EIO
            }
        }
    }))
    .unwrap_or_else(|_| {
        unsafe {
            write_callback_error(
                error,
                error_size,
                "PackageInstaller allocation callback panicked",
            )
        };
        -EIO
    })
}

extern "C" fn stage_writer_closed_callback(
    callback_context: *mut c_void,
    status: i32,
    error: *const c_char,
) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if callback_context.is_null() {
            return;
        }
        let context = unsafe { Box::from_raw(callback_context as *mut WriterCallbackContext) };
        let result = if status == 0 {
            Ok(())
        } else {
            let native_error = if error.is_null() {
                String::new()
            } else {
                unsafe { CStr::from_ptr(error) }
                    .to_str()
                    .unwrap_or("native FileBridge error was not UTF-8")
                    .to_owned()
            };
            Err(if native_error.is_empty() {
                format!("PackageInstaller FileBridge closed with native status {status}")
            } else {
                native_error
            })
        };
        context.complete(result);
    }));
}

extern "C" fn validation_file_callback(
    callback_context: *mut c_void,
    name: *const c_char,
    fd: i32,
    identity: *const NativeStorageValidationFileIdentity,
    _error: *mut c_char,
    _error_size: usize,
) -> i32 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if callback_context.is_null() || name.is_null() || identity.is_null() || fd < 0 {
            return -EINVAL;
        }
        let context = unsafe { &mut *callback_context.cast::<ValidationEnumerationContext>() };
        let name = match unsafe { CStr::from_ptr(name) }.to_str() {
            Ok(name) => name,
            Err(_) => {
                context.failure = Some(PackageInstallerValidationStorageError::InvalidName);
                return -EINVAL;
            }
        };
        if let Err(error) = validate_validation_name(name) {
            context.failure = Some(error);
            return -EINVAL;
        }
        let identity = match validation_identity(unsafe { *identity }) {
            Ok(identity) => identity,
            Err(error) => {
                context.failure = Some(error);
                return -EINVAL;
            }
        };
        let descriptor = unsafe { ParcelFileDescriptor::new(File::from_raw_fd(fd)) };
        let file = match PackageInstallerValidationFile::new(
            context.lease.clone(),
            name.to_owned(),
            identity,
            descriptor,
        ) {
            Ok(file) => file,
            Err(error) => {
                context.failure =
                    Some(PackageInstallerValidationStorageError::AuthorityUnavailable(error));
                return -EINVAL;
            }
        };
        context.files.push(file);
        0
    }))
    .unwrap_or(-EIO)
}

extern "C" fn stage_name_callback(
    callback_context: *mut c_void,
    name: *const c_char,
    _error: *mut c_char,
    _error_size: usize,
) -> i32 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if callback_context.is_null() || name.is_null() {
            return -EINVAL;
        }
        let context = unsafe { &mut *callback_context.cast::<StageNameEnumerationContext>() };
        let name = match unsafe { CStr::from_ptr(name) }.to_str() {
            Ok(name) if valid_stage_file_name(name) && !name.as_bytes().contains(&b'\\') => name,
            _ => {
                context.invalid = true;
                return -EINVAL;
            }
        };
        context.names.push(name.to_owned());
        0
    }))
    .unwrap_or(-EIO)
}

fn validate_validation_name(name: &str) -> Result<(), PackageInstallerValidationStorageError> {
    if !valid_stage_file_name(name) || name.as_bytes().contains(&b'\\') {
        return Err(PackageInstallerValidationStorageError::InvalidName);
    }
    Ok(())
}

fn validate_validation_relative_path(
    path: &str,
) -> Result<(), PackageInstallerValidationStorageError> {
    if path.is_empty()
        || path.starts_with('/')
        || path.ends_with('/')
        || path.as_bytes().contains(&b'\\')
        || path.split('/').any(|component| {
            component.is_empty()
                || component == "."
                || component == ".."
                || component.len() > 255
                || component.as_bytes().contains(&0)
        })
    {
        return Err(PackageInstallerValidationStorageError::InvalidName);
    }
    Ok(())
}

fn validation_c_string(value: &str) -> Result<CString, PackageInstallerValidationStorageError> {
    CString::new(value).map_err(|_| PackageInstallerValidationStorageError::InvalidName)
}

fn validation_native_result(
    status: i32,
    error: &[c_char; STORAGE_ERROR_CAPACITY],
) -> Result<(), PackageInstallerValidationStorageError> {
    match status {
        0 => Ok(()),
        status if status == -ESTALE => Err(PackageInstallerValidationStorageError::StaleCapability),
        status if status == -ENOENT => Err(PackageInstallerValidationStorageError::NotFound),
        status if status == -EEXIST => {
            Err(PackageInstallerValidationStorageError::DestinationExists)
        }
        status => Err(PackageInstallerValidationStorageError::Filesystem {
            status,
            message: native_status_error(status, error),
        }),
    }
}

fn validation_identity(
    native: NativeStorageValidationFileIdentity,
) -> Result<PackageInstallerValidationFileIdentity, PackageInstallerValidationStorageError> {
    if native.device == 0 || native.inode == 0 {
        return Err(PackageInstallerValidationStorageError::Filesystem {
            status: -EIO,
            message: "validation file has no stable device/inode identity".to_owned(),
        });
    }
    PackageInstallerValidationFileIdentity::new(native.device, native.inode, native.size)
        .map_err(PackageInstallerValidationStorageError::AuthorityUnavailable)
}

fn revalidate_validation_file_native(
    slot: &StageSlot,
    lease: &StageLease,
    name: &str,
    expected: PackageInstallerValidationFileIdentity,
) -> Result<
    (PackageInstallerValidationFileIdentity, ParcelFileDescriptor),
    PackageInstallerValidationStorageError,
> {
    let root = validation_c_string(&slot.root.canonical_path)?;
    let leaf = validation_c_string(&slot.leaf)?;
    let name = validation_c_string(name)?;
    let mut native = NativeStorageValidationFileIdentity::default();
    let mut fd = -1;
    let mut error = [0; STORAGE_ERROR_CAPACITY];
    let status = unsafe {
        native_storage_revalidate_package_installer_validation_file(
            root.as_ptr(),
            leaf.as_ptr(),
            lease.directory_identity.device,
            lease.directory_identity.inode,
            name.as_ptr(),
            expected.device(),
            expected.inode(),
            expected.size(),
            &mut native,
            &mut fd,
            error.as_mut_ptr(),
            error.len(),
        )
    };
    if let Err(result) = validation_native_result(status, &error) {
        if fd >= 0 {
            unsafe { drop(OwnedFd::from_raw_fd(fd)) };
        }
        return Err(result);
    }
    if fd < 0 {
        return Err(PackageInstallerValidationStorageError::Filesystem {
            status: -EIO,
            message: "validation recheck returned no read-only descriptor".to_owned(),
        });
    }
    let identity = validation_identity(native)?;
    let descriptor = unsafe { ParcelFileDescriptor::new(File::from_raw_fd(fd)) };
    Ok((identity, descriptor))
}

fn validate_checksum_apk_name(name: &str) -> Result<(), PackageInstallerChecksumStorageError> {
    if !valid_stage_file_name(name) || name.as_bytes().contains(&b'\\') || !name.ends_with(".apk") {
        return Err(PackageInstallerChecksumStorageError::InvalidName);
    }
    Ok(())
}

fn checksum_c_string(value: &str) -> Result<CString, PackageInstallerChecksumStorageError> {
    CString::new(value).map_err(|_| PackageInstallerChecksumStorageError::Filesystem {
        status: -EINVAL,
        message: "PackageInstaller checksum capability contains an embedded NUL".to_owned(),
    })
}

fn checksum_native_result(
    status: i32,
    error: &[c_char; STORAGE_ERROR_CAPACITY],
    target_probe: bool,
) -> Result<(), PackageInstallerChecksumStorageError> {
    if status == 0 {
        return Ok(());
    }
    if target_probe && status == -ENOENT {
        return Err(PackageInstallerChecksumStorageError::TargetNotFound);
    }
    if status == -ESTALE {
        return Err(PackageInstallerChecksumStorageError::StaleCapability);
    }
    Err(PackageInstallerChecksumStorageError::Filesystem {
        status,
        message: native_status_error(status, error),
    })
}

fn checksum_protocol_error(message: &str) -> PackageInstallerChecksumStorageError {
    PackageInstallerChecksumStorageError::Filesystem {
        status: -EIO,
        message: message.to_owned(),
    }
}

fn checksum_identity(
    native: NativeStorageChecksumFileIdentity,
) -> Result<PackageInstallerChecksumFileIdentity, PackageInstallerChecksumStorageError> {
    let identity = PackageInstallerChecksumFileIdentity {
        device: native.device,
        inode: native.inode,
        size: native.size,
    };
    validate_checksum_identity(identity)?;
    Ok(identity)
}

fn validate_checksum_identity(
    identity: PackageInstallerChecksumFileIdentity,
) -> Result<(), PackageInstallerChecksumStorageError> {
    if identity.device == 0 || identity.inode == 0 {
        return Err(checksum_protocol_error(
            "checksum file has no stable device/inode identity",
        ));
    }
    Ok(())
}

fn owned_checksum_fd(fd: i32) -> Option<OwnedFd> {
    (fd >= 0).then(|| unsafe {
        // The native bundle transfers sole ownership of every non-negative descriptor.
        OwnedFd::from_raw_fd(fd)
    })
}

fn checksum_file(
    fd: Option<OwnedFd>,
    native: NativeStorageChecksumFileIdentity,
    required: bool,
) -> Result<Option<PackageInstallerChecksumFile>, PackageInstallerChecksumStorageError> {
    let Some(fd) = fd else {
        if required || native.device != 0 || native.inode != 0 || native.size != 0 {
            return Err(checksum_protocol_error(
                "checksum bundle descriptor/identity presence disagrees",
            ));
        }
        return Ok(None);
    };
    let identity = checksum_identity(native)?;
    Ok(Some(PackageInstallerChecksumFile { identity, fd }))
}

fn remove_exact_checksum_companion(
    root: &CString,
    leaf: &CString,
    lease: &StageLease,
    name: &str,
    identity: PackageInstallerChecksumFileIdentity,
) -> PackageInstallerChecksumCleanupStatus {
    let name = match checksum_c_string(name) {
        Ok(name) => name,
        Err(error) => return PackageInstallerChecksumCleanupStatus::Failed(error),
    };
    let mut error = [0; STORAGE_ERROR_CAPACITY];
    let status = unsafe {
        native_storage_remove_exact_package_installer_checksum_companion(
            root.as_ptr(),
            leaf.as_ptr(),
            lease.directory_identity.device,
            lease.directory_identity.inode,
            name.as_ptr(),
            identity.device,
            identity.inode,
            error.as_mut_ptr(),
            error.len(),
        )
    };
    match status {
        0 => PackageInstallerChecksumCleanupStatus::Removed,
        1 => PackageInstallerChecksumCleanupStatus::AlreadyAbsent,
        2 => PackageInstallerChecksumCleanupStatus::IdentityChanged,
        _ => PackageInstallerChecksumCleanupStatus::Failed(
            checksum_native_result(status, &error, false)
                .err()
                .unwrap_or_else(|| checksum_protocol_error("checksum cleanup failed")),
        ),
    }
}

fn callback_result_status(
    result: Result<(), String>,
    error: *mut c_char,
    error_size: usize,
    failure_status: i32,
) -> i32 {
    match result {
        Ok(()) => 0,
        Err(message) => {
            unsafe { write_callback_error(error, error_size, &message) };
            -failure_status
        }
    }
}

unsafe fn write_callback_error(error: *mut c_char, error_size: usize, message: &str) {
    if error.is_null() || error_size == 0 {
        return;
    }
    let size = message.len().min(error_size.saturating_sub(1));
    ptr::copy_nonoverlapping(message.as_ptr(), error.cast::<u8>(), size);
    *error.add(size) = 0;
}

fn c_string(value: &str, subject: &str) -> Result<CString, String> {
    CString::new(value).map_err(|_| format!("{subject} contains an embedded NUL"))
}

fn remove_exact_stage_path(slot: &StageSlot, lease: &StageLease, name: &str) -> Result<(), String> {
    let root = c_string(&slot.root.canonical_path, "PackageInstaller stage root")?;
    let leaf = c_string(&slot.leaf, "PackageInstaller stage leaf")?;
    let name = c_string(name, "PackageInstaller stage removal name")?;
    call_status(|error| unsafe {
        native_storage_remove_package_installer_stage_path(
            root.as_ptr(),
            leaf.as_ptr(),
            lease.directory_identity.device,
            lease.directory_identity.inode,
            name.as_ptr(),
            error.as_mut_ptr(),
            error.len(),
        )
    })
}

fn call_status(
    call: impl FnOnce(&mut [c_char; STORAGE_ERROR_CAPACITY]) -> i32,
) -> Result<(), String> {
    let mut error = [0; STORAGE_ERROR_CAPACITY];
    let status = call(&mut error);
    if status == 0 {
        return Ok(());
    }
    Err(native_status_error(status, &error))
}

fn call_bridge_status(
    bridge: *mut NativeStorageStageFileBridge,
    call: impl FnOnce(&mut [c_char; STORAGE_ERROR_CAPACITY]) -> i32,
) -> Result<(), String> {
    if bridge.is_null() {
        return Err("PackageInstaller FileBridge handle is absent".to_owned());
    }
    call_status(call)
}

fn native_status_error(status: i32, error: &[c_char; STORAGE_ERROR_CAPACITY]) -> String {
    let bytes = error.iter().map(|byte| *byte as u8).collect::<Vec<_>>();
    let message = bytes
        .iter()
        .position(|byte| *byte == 0)
        .and_then(|end| std::str::from_utf8(&bytes[..end]).ok())
        .filter(|message| !message.is_empty());
    message
        .map(str::to_owned)
        .unwrap_or_else(|| format!("native PackageInstaller stage operation failed ({status})"))
}

fn identity_from_native(
    identity: &NativeStorageStageDirectoryIdentity,
) -> Result<StageDirectoryIdentity, String> {
    if identity.device == 0 || identity.inode == 0 {
        return Err("native PackageInstaller stage identity is incomplete".to_owned());
    }
    let bytes = identity
        .canonical_path
        .iter()
        .map(|byte| *byte as u8)
        .collect::<Vec<_>>();
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .ok_or_else(|| "native PackageInstaller stage path is unterminated".to_owned())?;
    let canonical_path = std::str::from_utf8(&bytes[..end])
        .map_err(|_| "native PackageInstaller stage path is not UTF-8".to_owned())?
        .to_owned();
    if !canonical_absolute_path(&canonical_path) {
        return Err("native PackageInstaller stage path is not canonical".to_owned());
    }
    Ok(StageDirectoryIdentity {
        canonical_path,
        device: identity.device,
        inode: identity.inode,
    })
}

fn expected_slot_path(slot: &StageSlot) -> String {
    format!("{}/{}", slot.root.canonical_path, slot.leaf)
}

fn prepare_stage_directory(slot: &StageSlot) -> Result<(StageDirectoryIdentity, bool), String> {
    let root = c_string(&slot.root.canonical_path, "PackageInstaller stage root")?;
    let leaf = c_string(&slot.leaf, "PackageInstaller stage leaf")?;
    let mut identity = NativeStorageStageDirectoryIdentity {
        device: 0,
        inode: 0,
        canonical_path: [0; STAGE_PATH_CAPACITY],
    };
    let mut created = 0;
    call_status(|error| unsafe {
        native_storage_prepare_package_installer_stage_directory(
            root.as_ptr(),
            leaf.as_ptr(),
            &mut identity,
            &mut created,
            error.as_mut_ptr(),
            error.len(),
        )
    })?;
    if created != 1 {
        return Err(
            "native PackageInstaller stage prepare returned an invalid creation flag".to_owned(),
        );
    }
    let identity = identity_from_native(&identity)?;
    if identity.canonical_path != expected_slot_path(slot) {
        return Err("native PackageInstaller stage escaped its configured root".to_owned());
    }
    Ok((identity, true))
}

fn discover_stage_directory(slot: &StageSlot) -> Result<StageDirectoryIdentity, String> {
    let root = c_string(&slot.root.canonical_path, "PackageInstaller stage root")?;
    let leaf = c_string(&slot.leaf, "PackageInstaller stage leaf")?;
    let mut identity = NativeStorageStageDirectoryIdentity {
        device: 0,
        inode: 0,
        canonical_path: [0; STAGE_PATH_CAPACITY],
    };
    call_status(|error| unsafe {
        native_storage_verify_package_installer_stage_directory(
            root.as_ptr(),
            leaf.as_ptr(),
            &mut identity,
            error.as_mut_ptr(),
            error.len(),
        )
    })?;
    let identity = identity_from_native(&identity)?;
    if identity.canonical_path != expected_slot_path(slot) {
        return Err("native PackageInstaller stage escaped its configured root".to_owned());
    }
    Ok(identity)
}

fn verify_stage_directory(
    slot: &StageSlot,
    expected: &StageDirectoryIdentity,
) -> Result<StageDirectoryIdentity, String> {
    let identity = discover_stage_directory(slot)?;
    if &identity != expected {
        return Err(stale_stage_error(0, "directory device/inode verification"));
    }
    Ok(identity)
}

/// Opens the exact directory capability for a synchronous SELinux operation. The returned fd is
/// owned by this Storage stack frame and is borrowed to SELinux only until `restorecon` returns.
fn open_stage_directory_for_selinux(
    slot: &StageSlot,
    expected: &StageDirectoryIdentity,
) -> Result<(StageDirectoryIdentity, OwnedFd), String> {
    if expected.device == 0 || expected.inode == 0 {
        return Err("PackageInstaller stage has no stable SELinux identity".to_owned());
    }
    let root = c_string(&slot.root.canonical_path, "PackageInstaller stage root")?;
    let leaf = c_string(&slot.leaf, "PackageInstaller stage leaf")?;
    let mut identity = NativeStorageStageDirectoryIdentity {
        device: 0,
        inode: 0,
        canonical_path: [0; STAGE_PATH_CAPACITY],
    };
    let mut directory_fd = -1;
    let mut error = [0; STORAGE_ERROR_CAPACITY];
    let status = unsafe {
        native_storage_open_verified_package_installer_stage_directory(
            root.as_ptr(),
            leaf.as_ptr(),
            expected.device,
            expected.inode,
            &mut identity,
            &mut directory_fd,
            error.as_mut_ptr(),
            error.len(),
        )
    };
    if status != 0 {
        if directory_fd >= 0 {
            unsafe {
                drop(OwnedFd::from_raw_fd(directory_fd));
            }
        }
        if status == -ESTALE {
            return Err(
                "PackageInstaller stable SELinux stage directory was replaced (ESTALE)".to_owned(),
            );
        }
        return Err(native_status_error(status, &error));
    }
    if directory_fd < 0 {
        return Err(
            "native PackageInstaller stage operation returned no stable directory fd".to_owned(),
        );
    }
    let directory_fd = unsafe { OwnedFd::from_raw_fd(directory_fd) };
    let identity = identity_from_native(&identity)?;
    if identity.canonical_path != expected_slot_path(slot) {
        return Err("native PackageInstaller stage escaped its configured root".to_owned());
    }
    if &identity != expected {
        return Err(stale_stage_error(
            0,
            "SELinux directory device/inode verification",
        ));
    }
    Ok((identity, directory_fd))
}

fn verify_stage_root(root: &PackageInstallerStageRoot) -> Result<(), String> {
    let root_path = c_string(&root.canonical_path, "PackageInstaller stage root")?;
    let mut device = 0;
    call_status(|error| unsafe {
        native_storage_verify_package_installer_stage_root(
            root_path.as_ptr(),
            &mut device,
            error.as_mut_ptr(),
            error.len(),
        )
    })?;
    if device == 0 {
        return Err("native PackageInstaller stage root identity is incomplete".to_owned());
    }
    Ok(())
}

fn rollback_stage_directory(
    slot: &StageSlot,
    identity: &StageDirectoryIdentity,
) -> Result<(), String> {
    let root = c_string(&slot.root.canonical_path, "PackageInstaller stage root")?;
    let leaf = c_string(&slot.leaf, "PackageInstaller stage leaf")?;
    call_status(|error| unsafe {
        native_storage_rollback_package_installer_stage_directory(
            root.as_ptr(),
            leaf.as_ptr(),
            identity.device,
            identity.inode,
            error.as_mut_ptr(),
            error.len(),
        )
    })
}

fn remove_stage_directory(
    slot: &StageSlot,
    identity: &StageDirectoryIdentity,
) -> Result<(), String> {
    let root = c_string(&slot.root.canonical_path, "PackageInstaller stage root")?;
    let leaf = c_string(&slot.leaf, "PackageInstaller stage leaf")?;
    call_status(|error| unsafe {
        native_storage_remove_package_installer_stage_directory(
            root.as_ptr(),
            leaf.as_ptr(),
            identity.device,
            identity.inode,
            error.as_mut_ptr(),
            error.len(),
        )
    })
}

impl FileBridgeWriteControl {
    fn completed_result(&self) -> Option<Result<(), String>> {
        lock_bridge_state(&self.bridge).completion.clone()
    }

    fn authorize_live_writer(&self) -> Result<(), String> {
        if let Some(result) = self.completed_result() {
            return result;
        }
        let inner = self.authority.upgrade().ok_or_else(|| {
            stale_stage_error(
                self.lease.request.session_id,
                "FileBridge control authority",
            )
        })?;
        authorize_live_writer(&inner, &self.lease, self.writer_generation)
    }

    fn activate(&self) -> Result<(), String> {
        self.invoke("activate", |bridge| {
            call_bridge_status(bridge, |error| unsafe {
                native_storage_activate_package_installer_file_bridge(
                    bridge,
                    error.as_mut_ptr(),
                    error.len(),
                )
            })
        })
    }

    fn set_bridge(&self, bridge: usize) {
        let destroy = {
            let mut state = lock_bridge_state(&self.bridge);
            if state.bridge.is_some() {
                return;
            }
            if state.callback_completed {
                Some(bridge)
            } else {
                state.bridge = Some(bridge);
                None
            }
        };
        if let Some(bridge) = destroy {
            unsafe {
                native_storage_destroy_package_installer_file_bridge(
                    bridge as *mut NativeStorageStageFileBridge,
                );
            }
        }
    }

    fn invoke(
        &self,
        operation: &str,
        call: impl FnOnce(*mut NativeStorageStageFileBridge) -> Result<(), String>,
    ) -> Result<(), String> {
        let bridge = {
            let mut state = lock_bridge_state(&self.bridge);
            let Some(bridge) = state.bridge else {
                return state.completion.clone().unwrap_or(Ok(()));
            };
            state.active_calls = state.active_calls.checked_add(1).ok_or_else(|| {
                format!("PackageInstaller FileBridge {operation} call count overflow")
            })?;
            bridge
        };
        let result = call(bridge as *mut NativeStorageStageFileBridge);
        self.finish_call();
        result
    }

    fn finish_call(&self) {
        let destroy = {
            let mut state = lock_bridge_state(&self.bridge);
            if state.active_calls == 0 {
                return;
            }
            state.active_calls -= 1;
            take_destroyable_bridge(&mut state)
        };
        if let Some(bridge) = destroy {
            unsafe {
                native_storage_destroy_package_installer_file_bridge(
                    bridge as *mut NativeStorageStageFileBridge,
                );
            }
        }
    }

    fn bridge_finished(&self, result: Result<(), String>) {
        let destroy = {
            let mut state = lock_bridge_state(&self.bridge);
            if state.callback_completed {
                return;
            }
            state.callback_completed = true;
            state.completion = Some(result);
            take_destroyable_bridge(&mut state)
        };
        if let Some(bridge) = destroy {
            unsafe {
                native_storage_destroy_package_installer_file_bridge(
                    bridge as *mut NativeStorageStageFileBridge,
                );
            }
        }
    }
}

impl StageWriteControl for FileBridgeWriteControl {
    fn fsync(&self) -> Result<(), String> {
        self.authorize_live_writer()?;
        self.invoke("fsync", |bridge| {
            call_bridge_status(bridge, |error| unsafe {
                native_storage_fsync_package_installer_file_bridge(
                    bridge,
                    error.as_mut_ptr(),
                    error.len(),
                )
            })
        })
    }

    fn close(&self) -> Result<(), String> {
        self.authorize_live_writer()?;
        self.invoke("close", |bridge| {
            call_bridge_status(bridge, |error| unsafe {
                native_storage_close_package_installer_file_bridge(
                    bridge,
                    error.as_mut_ptr(),
                    error.len(),
                )
            })
        })
    }

    fn revoke(&self) -> Result<(), String> {
        self.invoke("revoke", |bridge| {
            call_bridge_status(bridge, |error| unsafe {
                native_storage_revoke_package_installer_file_bridge(
                    bridge,
                    error.as_mut_ptr(),
                    error.len(),
                )
            })
        })
    }
}

impl Drop for FileBridgeWriteControl {
    fn drop(&mut self) {
        let _ = self.revoke();
    }
}

fn lock_bridge_state(bridge: &Mutex<BridgeControlState>) -> MutexGuard<'_, BridgeControlState> {
    match bridge.lock() {
        Ok(state) => state,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn take_destroyable_bridge(state: &mut BridgeControlState) -> Option<usize> {
    if state.callback_completed && state.active_calls == 0 {
        state.bridge.take()
    } else {
        None
    }
}

fn validate_volume_uuid(volume_uuid: Option<&str>) -> Result<(), String> {
    if let Some(volume_uuid) = volume_uuid {
        if volume_uuid.is_empty()
            || volume_uuid.len() > 128
            || volume_uuid.bytes().any(|byte| byte == b'/' || byte == 0)
        {
            return Err("invalid PackageInstaller stage volume UUID".to_owned());
        }
    }
    Ok(())
}

fn canonical_absolute_path(path: &str) -> bool {
    if path.is_empty() || !path.starts_with('/') || path.contains('\0') {
        return false;
    }
    if path == "/" {
        return true;
    }
    !path.ends_with('/')
        && path
            .split('/')
            .skip(1)
            .all(|component| !component.is_empty() && component != "." && component != "..")
}

fn path_contains(parent: &str, child: &str) -> bool {
    parent != child
        && child.starts_with(parent)
        && child
            .as_bytes()
            .get(parent.len())
            .map(|separator| *separator == b'/')
            .unwrap_or(false)
}

fn validate_stage_request(request: &StageLeaseRequest) -> Result<(), String> {
    if request.session_id <= 0
        || request.user_id < 0
        || request.installer_uid < 0
        || request.session_generation == 0
    {
        return Err("invalid PackageInstaller stage lease request identity".to_owned());
    }
    validate_volume_uuid(request.volume_uuid.as_deref())?;
    let StageLocation::Directory(path) = &request.stage else {
        return Err(format!(
            "legacy external stage CID has no Storage lease for session {}",
            request.session_id
        ));
    };
    if !canonical_absolute_path(path) {
        return Err(format!(
            "PackageInstaller stage path for session {} is not canonical",
            request.session_id
        ));
    }
    Ok(())
}

fn stage_leaf_for_session(path: &str, session_id: i32) -> Result<String, String> {
    let parsed = Path::new(path);
    let leaf = parsed
        .file_name()
        .and_then(|leaf| leaf.to_str())
        .ok_or_else(|| "PackageInstaller stage path has no valid UTF-8 leaf".to_owned())?;
    let temporary = format!("vmdl{session_id}.tmp");
    let staged = format!("session_{session_id}");
    if leaf != temporary && leaf != staged {
        return Err(format!(
            "PackageInstaller stage leaf {leaf:?} does not match session {session_id}"
        ));
    }
    Ok(leaf.to_owned())
}

fn is_reconcilable_directory_leaf(leaf: &str) -> bool {
    fn positive_i32(value: &str) -> bool {
        !value.is_empty()
            && value.bytes().all(|byte| byte.is_ascii_digit())
            && value.parse::<i32>().map(|value| value > 0).unwrap_or(false)
    }
    leaf.strip_prefix("vmdl")
        .and_then(|suffix| suffix.strip_suffix(".tmp"))
        .map(positive_i32)
        .unwrap_or(false)
        || leaf
            .strip_prefix("session_")
            .map(positive_i32)
            .unwrap_or(false)
}

fn validate_write_request(request: &StageWriteRequest) -> Result<(), String> {
    validate_stage_request(&request.lease.request)?;
    if request.lease.lease_generation == 0
        || request.lease.storage_generation == 0
        || request.lease.directory_identity.device == 0
        || request.lease.directory_identity.inode == 0
        || request.writer_generation == 0
        || request.offset_bytes < 0
        || request.length_bytes < -1
        || (request.mode != 0o644 && request.mode != 0o640)
        || !valid_stage_file_name(&request.name)
    {
        return Err("invalid PackageInstaller FileBridge write request".to_owned());
    }
    Ok(())
}

fn valid_stage_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name != "."
        && name != ".."
        && !name.bytes().any(|byte| byte == b'/' || byte == 0)
}

fn stale_stage_error(session_id: i32, operation: &str) -> String {
    format!(
        "PackageInstaller stage capability for session {session_id} is stale during {operation}"
    )
}

fn receipt_from_entry(entry: &StageEntry) -> Result<StageLeaseReceipt, String> {
    let StageEntryState::Pending {
        created,
        transitioning: false,
    } = &entry.state
    else {
        return Err(stale_stage_error(entry.request.session_id, "receipt"));
    };
    Ok(StageLeaseReceipt {
        request: entry.request.clone(),
        storage_generation: entry.storage_generation,
        directory_identity: entry.identity.clone(),
        created: *created,
    })
}

fn allocate_storage_generation(registry: &mut StageRegistry) -> Result<u64, String> {
    let generation = registry.next_storage_generation;
    if generation == 0 || generation == u64::MAX {
        return Err("PackageInstaller Storage generation exhausted; refusing to wrap".to_owned());
    }
    registry.next_storage_generation = generation + 1;
    Ok(generation)
}

fn validate_receipt(receipt: &StageLeaseReceipt, slot: &StageSlot) -> Result<(), String> {
    validate_stage_request(&receipt.request)?;
    if receipt.storage_generation == 0
        || receipt.directory_identity.device == 0
        || receipt.directory_identity.inode == 0
        || receipt.directory_identity.canonical_path
            != format!("{}/{}", slot.root.canonical_path, slot.leaf)
    {
        return Err("invalid PackageInstaller Storage stage receipt".to_owned());
    }
    Ok(())
}

fn validate_entry_receipt(entry: &StageEntry, receipt: &StageLeaseReceipt) -> Result<(), String> {
    if entry.request != receipt.request
        || entry.storage_generation != receipt.storage_generation
        || entry.identity != receipt.directory_identity
    {
        return Err(stale_stage_error(receipt.request.session_id, "receipt"));
    }
    Ok(())
}

fn validate_lease_binding(entry: &StageEntry, lease: &StageLease) -> Result<(), String> {
    if lease.lease_generation == 0
        || lease.storage_generation == 0
        || lease.request != entry.request
        || lease.storage_generation != entry.storage_generation
        || lease.directory_identity != entry.identity
    {
        return Err(stale_stage_error(lease.request.session_id, "lease"));
    }
    Ok(())
}

fn activate_lease(entry: &mut StageEntry, lease: &StageLease) -> Result<(), String> {
    validate_lease_binding(entry, lease)?;
    match &entry.state {
        StageEntryState::Pending {
            transitioning: false,
            ..
        } => {
            entry.state = StageEntryState::Active {
                lease_generation: lease.lease_generation,
                transitioning: false,
                writers: BTreeMap::new(),
            };
            Ok(())
        }
        StageEntryState::Active {
            lease_generation, ..
        } if *lease_generation == lease.lease_generation => Ok(()),
        _ => Err(stale_stage_error(lease.request.session_id, "lease")),
    }
}

fn validate_active_lease(entry: &StageEntry, lease: &StageLease) -> Result<(), String> {
    validate_lease_binding(entry, lease)?;
    match &entry.state {
        StageEntryState::Active {
            lease_generation, ..
        } if *lease_generation == lease.lease_generation => Ok(()),
        _ => Err(stale_stage_error(lease.request.session_id, "active lease")),
    }
}

fn active_transitioning(entry: &StageEntry) -> Result<bool, String> {
    match &entry.state {
        StageEntryState::Active { transitioning, .. } => Ok(*transitioning),
        _ => Err(stale_stage_error(
            entry.request.session_id,
            "active transition",
        )),
    }
}

fn lock_registry(
    inner: &PackageInstallerStageAuthorityInner,
) -> Result<MutexGuard<'_, StageRegistry>, String> {
    inner
        .registry
        .lock()
        .map_err(|_| "PackageInstaller Storage registry lock is poisoned".to_owned())
}

fn wait_registry<'a>(
    inner: &'a PackageInstallerStageAuthorityInner,
    registry: MutexGuard<'a, StageRegistry>,
) -> Result<MutexGuard<'a, StageRegistry>, String> {
    inner
        .changed
        .wait(registry)
        .map_err(|_| "PackageInstaller Storage registry lock is poisoned".to_owned())
}

fn finish_writer_inner(
    inner: &Arc<PackageInstallerStageAuthorityInner>,
    lease: &StageLease,
    writer_generation: u64,
) {
    let Ok(mut registry) = lock_registry(inner) else {
        return;
    };
    let Some(entry) = registry.entries.get_mut(&lease.request.session_id) else {
        return;
    };
    if validate_active_lease(entry, lease).is_err() {
        return;
    }
    if let StageEntryState::Active { writers, .. } = &mut entry.state {
        if writers.remove(&writer_generation).is_some() {
            inner.changed.notify_all();
        }
    }
}

fn authorize_live_writer(
    inner: &Arc<PackageInstallerStageAuthorityInner>,
    lease: &StageLease,
    writer_generation: u64,
) -> Result<(), String> {
    let current_slot = inner
        .topology
        .topology()?
        .slot_for_request(&lease.request)?;
    let registry = lock_registry(inner)?;
    let entry = registry
        .entries
        .get(&lease.request.session_id)
        .ok_or_else(|| stale_stage_error(lease.request.session_id, "FileBridge callback"))?;
    validate_active_lease(entry, lease)?;
    if entry.slot != current_slot {
        return Err(stale_stage_error(
            lease.request.session_id,
            "mounted volume topology",
        ));
    }
    let StageEntryState::Active {
        transitioning,
        writers,
        ..
    } = &entry.state
    else {
        return Err(stale_stage_error(
            lease.request.session_id,
            "FileBridge callback",
        ));
    };
    if *transitioning || !writers.contains_key(&writer_generation) {
        return Err(stale_stage_error(
            lease.request.session_id,
            "FileBridge writer generation",
        ));
    }
    Ok(())
}

fn revoke_controls(controls: &[Arc<FileBridgeWriteControl>]) -> Result<(), String> {
    let mut first_error = None;
    for control in controls {
        if let Err(error) = control.revoke() {
            if first_error.is_none() {
                first_error = Some(error);
            }
        }
    }
    first_error.map_or(Ok(()), Err)
}

impl PackageInstallerStageAuthority {
    fn prepare_new_stage(&self, creating: &InFlightStage) -> Result<PreparedStage, String> {
        let (identity, created) = prepare_stage_directory(&creating.slot)?;
        // `restorecon` remains SELinux authority, but it is a path-based mutation. Retain an
        // exact O_NOFOLLOW directory fd while crossing that seam, then verify again afterwards
        // so a replacement cannot become a receipt capability.
        let (before_restorecon, stable_directory_fd) =
            match open_stage_directory_for_selinux(&creating.slot, &identity) {
                Ok(verified) => verified,
                Err(error) => {
                    if !created {
                        return Err(error);
                    }
                    return match rollback_stage_directory(&creating.slot, &identity) {
                        Ok(()) => Err(error),
                        Err(rollback_error) => Err(format!(
                            "{error}; exact rollback also failed: {rollback_error}"
                        )),
                    };
                }
            };
        if let Err(error) = self.inner.selinux.restorecon_stage_directory(
            &before_restorecon.canonical_path,
            stable_directory_fd.as_fd(),
            before_restorecon.device,
            before_restorecon.inode,
        ) {
            let rollback = if created {
                rollback_stage_directory(&creating.slot, &identity)
            } else {
                Ok(())
            };
            return match rollback {
                Ok(()) => Err(format!(
                    "restorecon PackageInstaller stage {} failed: {error}",
                    creating.request.session_id
                )),
                Err(rollback_error) => Err(format!(
                    "restorecon PackageInstaller stage {} failed: {error}; exact rollback also failed: {rollback_error}",
                    creating.request.session_id
                )),
            };
        }
        let verified = match verify_stage_directory(&creating.slot, &identity) {
            Ok(verified) if verified == identity => verified,
            Ok(_) => {
                let rollback = if created {
                    rollback_stage_directory(&creating.slot, &identity)
                } else {
                    Ok(())
                };
                return match rollback {
                    Ok(()) => Err(stale_stage_error(
                        creating.request.session_id,
                        "post-restorecon directory identity",
                    )),
                    Err(rollback_error) => Err(format!(
                        "{}; exact rollback also failed: {rollback_error}",
                        stale_stage_error(
                            creating.request.session_id,
                            "post-restorecon directory identity",
                        )
                    )),
                };
            }
            Err(error) => {
                let rollback = if created {
                    rollback_stage_directory(&creating.slot, &identity)
                } else {
                    Ok(())
                };
                return match rollback {
                    Ok(()) => Err(error),
                    Err(rollback_error) => Err(format!(
                        "{error}; exact rollback also failed: {rollback_error}"
                    )),
                };
            }
        };
        Ok(PreparedStage {
            identity: verified,
            created,
        })
    }

    fn verify_released_stage(&self, creating: &InFlightStage) -> Result<PreparedStage, String> {
        let expected = creating.expected_identity.as_ref().ok_or_else(|| {
            "released PackageInstaller stage has no prior directory identity".to_owned()
        })?;
        let (first, stable_directory_fd) =
            open_stage_directory_for_selinux(&creating.slot, expected)?;
        if &first != expected {
            return Err(stale_stage_error(
                creating.request.session_id,
                "released directory identity",
            ));
        }
        self.inner
            .selinux
            .restorecon_stage_directory(
                &first.canonical_path,
                stable_directory_fd.as_fd(),
                first.device,
                first.inode,
            )
            .map_err(|error| {
                format!(
                    "restorecon recovered PackageInstaller stage {} failed: {error}",
                    creating.request.session_id
                )
            })?;
        let verified = verify_stage_directory(&creating.slot, expected)?;
        if verified != first {
            return Err(stale_stage_error(
                creating.request.session_id,
                "post-restorecon recovered directory identity",
            ));
        }
        Ok(PreparedStage {
            identity: verified,
            created: false,
        })
    }

    fn restore_pending_receipt(&self, receipt: &StageLeaseReceipt) -> Result<(), String> {
        let mut registry = lock_registry(&self.inner)?;
        let entry = registry
            .entries
            .get_mut(&receipt.request.session_id)
            .ok_or_else(|| stale_stage_error(receipt.request.session_id, "receipt rollback"))?;
        validate_entry_receipt(entry, receipt)?;
        match &mut entry.state {
            StageEntryState::Pending { transitioning, .. } if *transitioning => {
                *transitioning = false;
                self.inner.changed.notify_all();
                Ok(())
            }
            _ => Err(stale_stage_error(
                receipt.request.session_id,
                "receipt rollback",
            )),
        }
    }

    fn reserve_writer(&self, request: &StageWriteRequest) -> Result<StageSlot, String> {
        let mut registry = lock_registry(&self.inner)?;
        let entry = registry
            .entries
            .get_mut(&request.lease.request.session_id)
            .ok_or_else(|| stale_stage_error(request.lease.request.session_id, "openWrite"))?;
        activate_lease(entry, &request.lease)?;
        let slot = entry.slot.clone();
        let StageEntryState::Active {
            transitioning,
            writers,
            ..
        } = &mut entry.state
        else {
            return Err(stale_stage_error(
                request.lease.request.session_id,
                "openWrite",
            ));
        };
        if *transitioning {
            return Err(stale_stage_error(
                request.lease.request.session_id,
                "openWrite transition",
            ));
        }
        if writers
            .insert(request.writer_generation, WriterSlot::Opening)
            .is_some()
        {
            return Err(format!(
                "PackageInstaller writer generation {} is already open for session {}",
                request.writer_generation, request.lease.request.session_id
            ));
        }
        self.inner.changed.notify_all();
        Ok(slot)
    }

    fn publish_writer(
        &self,
        lease: &StageLease,
        writer_generation: u64,
        control: &Arc<FileBridgeWriteControl>,
        deliver_closed: &Arc<AtomicBool>,
    ) -> Result<(), String> {
        let mut registry = lock_registry(&self.inner)?;
        let entry = registry
            .entries
            .get_mut(&lease.request.session_id)
            .ok_or_else(|| stale_stage_error(lease.request.session_id, "openWrite publish"))?;
        validate_active_lease(entry, lease)?;
        let StageEntryState::Active {
            transitioning,
            writers,
            ..
        } = &mut entry.state
        else {
            return Err(stale_stage_error(lease.request.session_id, "openWrite publish"));
        };
        if *transitioning {
            return Err(stale_stage_error(
                lease.request.session_id,
                "openWrite publish transition",
            ));
        }
        match writers.get_mut(&writer_generation) {
            Some(slot @ WriterSlot::Opening) => *slot = WriterSlot::Open(control.clone()),
            _ => {
                return Err(stale_stage_error(
                    lease.request.session_id,
                    "openWrite writer generation",
                ))
            }
        }
        // The native worker cannot reach a visible writer before this registry lock is released.
        // Arm Package's exact-once completion only after successful publication; Package's
        // callback itself must post to its existing owner Handler, as required by its contract.
        deliver_closed.store(true, Ordering::Release);
        self.inner.changed.notify_all();
        Ok(())
    }

    fn finish_writer(&self, lease: &StageLease, writer_generation: u64) {
        finish_writer_inner(&self.inner, lease, writer_generation);
    }

    fn begin_transition(
        &self,
        lease: &StageLease,
    ) -> Result<Vec<Arc<FileBridgeWriteControl>>, String> {
        let mut registry = lock_registry(&self.inner)?;
        let mut started = false;
        loop {
            if !started {
                let volume = registry
                    .entries
                    .get(&lease.request.session_id)
                    .ok_or_else(|| {
                        stale_stage_error(lease.request.session_id, "terminal operation")
                    })?
                    .request
                    .volume_uuid
                    .clone();
                if registry.reconciling_volumes.contains(&volume) {
                    registry = wait_registry(&self.inner, registry)?;
                    continue;
                }
            }
            let entry = registry
                .entries
                .get_mut(&lease.request.session_id)
                .ok_or_else(|| stale_stage_error(lease.request.session_id, "terminal operation"))?;
            activate_lease(entry, lease)?;
            let StageEntryState::Active {
                transitioning,
                writers,
                ..
            } = &mut entry.state
            else {
                return Err(stale_stage_error(lease.request.session_id, "terminal operation"));
            };
            if *transitioning && !started {
                return Err(stale_stage_error(
                    lease.request.session_id,
                    "terminal transition",
                ));
            }
            if !*transitioning {
                *transitioning = true;
                started = true;
            }
            if writers
                .values()
                .any(|writer| matches!(writer, WriterSlot::Opening))
            {
                registry = wait_registry(&self.inner, registry)?;
                continue;
            }
            let controls = writers
                .values()
                .filter_map(|writer| match writer {
                    WriterSlot::Open(control) => Some(control.clone()),
                    WriterSlot::Opening => None,
                })
                .collect();
            return Ok(controls);
        }
    }

    fn restore_active_transition(&self, lease: &StageLease) -> Result<(), String> {
        let mut registry = lock_registry(&self.inner)?;
        let entry = registry
            .entries
            .get_mut(&lease.request.session_id)
            .ok_or_else(|| stale_stage_error(lease.request.session_id, "terminal rollback"))?;
        validate_active_lease(entry, lease)?;
        let StageEntryState::Active { transitioning, .. } = &mut entry.state else {
            return Err(stale_stage_error(lease.request.session_id, "terminal rollback"));
        };
        if !*transitioning {
            return Err(stale_stage_error(
                lease.request.session_id,
                "terminal rollback",
            ));
        }
        *transitioning = false;
        self.inner.changed.notify_all();
        Ok(())
    }

    fn wait_transition_drained(&self, lease: &StageLease) -> Result<(), String> {
        let mut registry = lock_registry(&self.inner)?;
        loop {
            let entry = registry
                .entries
                .get(&lease.request.session_id)
                .ok_or_else(|| stale_stage_error(lease.request.session_id, "terminal drain"))?;
            validate_active_lease(entry, lease)?;
            let StageEntryState::Active {
                transitioning,
                writers,
                ..
            } = &entry.state
            else {
                return Err(stale_stage_error(lease.request.session_id, "terminal drain"));
            };
            if !*transitioning {
                return Err(stale_stage_error(
                    lease.request.session_id,
                    "terminal drain",
                ));
            }
            if writers.is_empty() {
                return Ok(());
            }
            registry = wait_registry(&self.inner, registry)?;
        }
    }

    fn slot_for_active_lease(&self, lease: &StageLease) -> Result<StageSlot, String> {
        let current_slot = self
            .inner
            .topology
            .topology()?
            .slot_for_request(&lease.request)?;
        let registry = lock_registry(&self.inner)?;
        let entry = registry
            .entries
            .get(&lease.request.session_id)
            .ok_or_else(|| stale_stage_error(lease.request.session_id, "stage directory"))?;
        validate_active_lease(entry, lease)?;
        if entry.slot != current_slot {
            return Err(stale_stage_error(
                lease.request.session_id,
                "mounted volume topology",
            ));
        }
        Ok(entry.slot.clone())
    }

    fn slot_for_live_lease(&self, lease: &StageLease) -> Result<StageSlot, String> {
        let current_slot = self
            .inner
            .topology
            .topology()?
            .slot_for_request(&lease.request)?;
        let mut registry = lock_registry(&self.inner)?;
        let entry = registry
            .entries
            .get_mut(&lease.request.session_id)
            .ok_or_else(|| stale_stage_error(lease.request.session_id, "stage directory"))?;
        activate_lease(entry, lease)?;
        if entry.slot != current_slot {
            return Err(stale_stage_error(
                lease.request.session_id,
                "mounted volume topology",
            ));
        }
        if active_transitioning(entry)? {
            return Err(stale_stage_error(
                lease.request.session_id,
                "stage transition",
            ));
        }
        Ok(entry.slot.clone())
    }

    fn checksum_slot_for_lease(
        &self,
        lease: &StageLease,
        activate: bool,
    ) -> Result<StageSlot, PackageInstallerChecksumStorageError> {
        let current_slot = self
            .inner
            .topology
            .topology()
            .and_then(|topology| topology.slot_for_request(&lease.request))
            .map_err(PackageInstallerChecksumStorageError::AuthorityUnavailable)?;
        let mut registry = lock_registry(&self.inner)
            .map_err(PackageInstallerChecksumStorageError::AuthorityUnavailable)?;
        let entry = registry
            .entries
            .get_mut(&lease.request.session_id)
            .ok_or(PackageInstallerChecksumStorageError::StaleCapability)?;
        if activate {
            activate_lease(entry, lease)
                .map_err(|_| PackageInstallerChecksumStorageError::StaleCapability)?;
        } else {
            validate_active_lease(entry, lease)
                .map_err(|_| PackageInstallerChecksumStorageError::StaleCapability)?;
        }
        if active_transitioning(entry)
            .map_err(|_| PackageInstallerChecksumStorageError::StaleCapability)?
        {
            return Err(PackageInstallerChecksumStorageError::StaleCapability);
        }
        if entry.slot != current_slot {
            return Err(PackageInstallerChecksumStorageError::StaleCapability);
        }
        Ok(entry.slot.clone())
    }

    fn reconcile_volume_roots(
        &self,
        roots: &[PackageInstallerStageRoot],
        claimed_slots: &BTreeMap<i32, (StageLeaseRequest, StageSlot)>,
        claimed_names: &BTreeSet<(String, String)>,
    ) -> Result<Vec<StageLeaseReceipt>, String> {
        let mut verified_claims = Vec::new();
        for (request, slot) in claimed_slots.values() {
            let identity = discover_stage_directory(slot)?;
            let (stable_identity, stable_directory_fd) =
                open_stage_directory_for_selinux(slot, &identity)?;
            if stable_identity != identity {
                return Err(stale_stage_error(
                    request.session_id,
                    "reconciled SELinux directory identity",
                ));
            }
            self.inner
                .selinux
                .restorecon_stage_directory(
                    &stable_identity.canonical_path,
                    stable_directory_fd.as_fd(),
                    stable_identity.device,
                    stable_identity.inode,
                )
                .map_err(|error| {
                    format!(
                        "restorecon recovered PackageInstaller stage {} failed: {error}",
                        request.session_id
                    )
                })?;
            let verified = verify_stage_directory(slot, &stable_identity)?;
            if verified != stable_identity {
                return Err(stale_stage_error(
                    request.session_id,
                    "reconciled directory identity",
                ));
            }
            verified_claims.push((request.clone(), slot.clone(), verified));
        }

        for root in roots {
            verify_stage_root(root)?;
            let directory = fs::read_dir(&root.canonical_path).map_err(|error| {
                format!(
                    "enumerate PackageInstaller stage root {} failed: {error}",
                    root.canonical_path
                )
            })?;
            for candidate in directory {
                let candidate = candidate.map_err(|error| {
                    format!(
                        "enumerate PackageInstaller stage root {} failed: {error}",
                        root.canonical_path
                    )
                })?;
                let Some(leaf) = candidate.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if !is_reconcilable_directory_leaf(&leaf) {
                    continue;
                }
                if claimed_names.contains(&(root.canonical_path.clone(), leaf.clone())) {
                    continue;
                }
                // `read_dir` is discovery only. The C++ owner reopens this leaf beneath the
                // canonical O_NOFOLLOW root before both the Incremental edge and installd call.
                let slot = StageSlot {
                    root: root.clone(),
                    leaf,
                };
                let identity = discover_stage_directory(&slot)?;
                self.inner
                    .incremental
                    .cleanup_stage_before_remove(&identity.canonical_path);
                remove_stage_directory(&slot, &identity)?;
            }
        }

        let mut registry = lock_registry(&self.inner)?;
        let mut receipts = Vec::with_capacity(verified_claims.len());
        for (request, slot, identity) in verified_claims {
            if registry.entries.contains_key(&request.session_id)
                || registry.creating.contains_key(&request.session_id)
            {
                return Err(format!(
                    "PackageInstaller reconciliation found a live authority for session {}",
                    request.session_id
                ));
            }
            let storage_generation = allocate_storage_generation(&mut registry)?;
            registry.entries.insert(
                request.session_id,
                StageEntry {
                    request: request.clone(),
                    slot,
                    storage_generation,
                    identity: identity.clone(),
                    state: StageEntryState::Pending {
                        created: false,
                        transitioning: false,
                    },
                },
            );
            receipts.push(StageLeaseReceipt {
                request,
                storage_generation,
                directory_identity: identity,
                created: false,
            });
        }
        self.inner.changed.notify_all();
        Ok(receipts)
    }
}
