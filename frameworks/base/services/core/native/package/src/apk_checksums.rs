// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/ApkChecksums.java
// Copyright (C) 2020 The Android Open Source Project

//! Package-owned API-34 `ApkChecksums` implementation.
//!
//! Storage supplies lease- and inode-bound descriptors; Package supplies live installer signing
//! facts and the existing `PackageManagerBg` Handler.  This module retains neither a stage path
//! nor a Package snapshot and creates no execution resource of its own.

use apkverify::{
    compute_partial_content_digests, verify_detached_checksum_signature,
    verify_v2_v3_for_checksums, verify_v4_checksum_signature, ChecksumSignatureInput,
    ProtectedContentDigestAlgorithm,
};
use native_framework::native_handler_runtime::{MessageOptions, TypedEventDispatcher, TypedHandler};
use crate::native_package_installer::{
    PackageChecksumRequest, PackageChecksumStartError, TrustedInstallerPolicy,
};
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeApkChecksum::NativeApkChecksum;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeChecksum::NativeChecksum;
use crate::native_package_service::{
    PackageChecksumAuthorityHandoff, PackageChecksumInstallerSigning, PackageSnapshotAuthority,
};
use crate::native_storage_process::packageinstaller_stage::{
    PackageInstallerChecksumCleanupReport, PackageInstallerChecksumCleanupStatus,
    PackageInstallerChecksumFdBundle, PackageInstallerChecksumLoadState,
    PackageInstallerChecksumMerkleFact, PackageInstallerChecksumStorage,
    PackageInstallerChecksumStorageError, PackageInstallerChecksumTarget,
};
use openssl::hash::{Hasher, MessageDigest};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::fd::{AsRawFd, BorrowedFd};
use std::ptr;
use std::sync::{Arc, Mutex};

const TYPE_WHOLE_MERKLE_ROOT_4K_SHA256: i32 = 1;
const TYPE_WHOLE_MD5: i32 = 1 << 1;
const TYPE_WHOLE_SHA1: i32 = 1 << 2;
const TYPE_WHOLE_SHA256: i32 = 1 << 3;
const TYPE_WHOLE_SHA512: i32 = 1 << 4;
const TYPE_PARTIAL_MERKLE_ROOT_1M_SHA256: i32 = 1 << 5;
const TYPE_PARTIAL_MERKLE_ROOT_1M_SHA512: i32 = 1 << 6;
const ALL_TYPES: i32 = TYPE_WHOLE_MERKLE_ROOT_4K_SHA256
    | TYPE_WHOLE_MD5
    | TYPE_WHOLE_SHA1
    | TYPE_WHOLE_SHA256
    | TYPE_WHOLE_SHA512
    | TYPE_PARTIAL_MERKLE_ROOT_1M_SHA256
    | TYPE_PARTIAL_MERKLE_ROOT_1M_SHA512;
const REQUIRED_RECHECK_DELAY_MILLIS: u64 = 1_000;
const MAX_INSTALLER_CHECKSUMS: usize = 100;
const FSVERITY_HASH_ALG_SHA256: u32 = 1;
const FSVERITY_DIGEST_SIZE_SHA256: usize = 32;

type ChecksumCompletion = Arc<Mutex<Option<Box<dyn FnOnce(Vec<NativeApkChecksum>) + Send>>>>;

/// Narrow Package checksum endpoint consumed by a later direct-effects composition.
///
/// It deliberately does not implement validation, uninstall, or install-existing.
#[derive(Clone)]
pub struct PackageChecksumEndpoint {
    worker: Arc<PackageChecksumWorker>,
    handler: TypedHandler<ChecksumEvent>,
}

/// One-way Package-owned attachment for the Storage checksum capability constructed later in the
/// API-34 system-server sequence. It can neither detach nor replace the authority.
#[derive(Clone)]
pub struct PackageChecksumStorageAttachment {
    storage: Arc<LatePackageChecksumStorage>,
}

impl PackageChecksumStorageAttachment {
    /// Installs the sole Storage authority exactly once after StorageManager starts.
    pub fn attach(&self, storage: Arc<dyn PackageInstallerChecksumStorage>) -> Result<(), String> {
        let mut endpoint = self
            .storage
            .endpoint
            .lock()
            .map_err(|_| "Package checksum Storage attachment lock is poisoned".to_owned())?;
        if endpoint.is_some() {
            return Err("Package checksum Storage was already attached".to_owned());
        }
        *endpoint = Some(storage);
        Ok(())
    }
}

struct LatePackageChecksumStorage {
    endpoint: Mutex<Option<Arc<dyn PackageInstallerChecksumStorage>>>,
}

impl LatePackageChecksumStorage {
    fn require(&self, operation: &str) -> Result<Arc<dyn PackageInstallerChecksumStorage>, String> {
        self.endpoint
            .lock()
            .map_err(|_| "Package checksum Storage attachment lock is poisoned".to_owned())?
            .as_ref()
            .cloned()
            .ok_or_else(|| format!("Package checksum Storage is not attached for {operation}"))
    }
}

impl PackageInstallerChecksumStorage for LatePackageChecksumStorage {
    fn verify_checksum_target(
        &self,
        lease: &crate::native_package_installer::StageLease,
        apk_name: &str,
    ) -> Result<PackageInstallerChecksumTarget, PackageInstallerChecksumStorageError> {
        self.require("checksum target")
            .map_err(PackageInstallerChecksumStorageError::AuthorityUnavailable)?
            .verify_checksum_target(lease, apk_name)
    }

    fn open_checksum_fd_bundle(
        &self,
        target: &PackageInstallerChecksumTarget,
    ) -> Result<PackageInstallerChecksumFdBundle, PackageInstallerChecksumStorageError> {
        self.require("checksum descriptor bundle")
            .map_err(PackageInstallerChecksumStorageError::AuthorityUnavailable)?
            .open_checksum_fd_bundle(target)
    }

    fn recheck_checksum_fully_loaded(
        &self,
        bundle: &PackageInstallerChecksumFdBundle,
    ) -> Result<PackageInstallerChecksumLoadState, PackageInstallerChecksumStorageError> {
        self.require("checksum IncFS recheck")
            .map_err(PackageInstallerChecksumStorageError::AuthorityUnavailable)?
            .recheck_checksum_fully_loaded(bundle)
    }

    fn checksum_enforced_merkle_fact(
        &self,
        bundle: &PackageInstallerChecksumFdBundle,
    ) -> Result<Option<PackageInstallerChecksumMerkleFact>, PackageInstallerChecksumStorageError>
    {
        self.require("checksum enforced Merkle fact")
            .map_err(PackageInstallerChecksumStorageError::AuthorityUnavailable)?
            .checksum_enforced_merkle_fact(bundle)
    }

    fn remove_invalid_checksum_companions(
        &self,
        bundle: &PackageInstallerChecksumFdBundle,
    ) -> PackageInstallerChecksumCleanupReport {
        match self.require("checksum companion cleanup") {
            Ok(storage) => storage.remove_invalid_checksum_companions(bundle),
            Err(error) => {
                let error = PackageInstallerChecksumStorageError::AuthorityUnavailable(error);
                PackageInstallerChecksumCleanupReport {
                    digests: Some(PackageInstallerChecksumCleanupStatus::Failed(error.clone())),
                    signature: Some(PackageInstallerChecksumCleanupStatus::Failed(error)),
                }
            }
        }
    }
}

pub(crate) struct PackageChecksumComposition {
    pub endpoint: PackageChecksumEndpoint,
    pub storage_attachment: PackageChecksumStorageAttachment,
}

/// Constructs Package's checksum owner in PMS order; Storage is attached after StorageManager
/// starts and before PackageInstaller systemReady.
pub(crate) fn compose_package_checksum_endpoint(
    handoff: PackageChecksumAuthorityHandoff,
) -> PackageChecksumComposition {
    let (snapshot_authority, package_manager_bg_handler) = handoff.into_parts();
    let storage = Arc::new(LatePackageChecksumStorage {
        endpoint: Mutex::new(None),
    });
    let worker = Arc::new(PackageChecksumWorker {
        snapshot_authority,
        storage: Arc::clone(&storage),
    });
    let dispatcher: Arc<dyn TypedEventDispatcher<ChecksumEvent>> =
        Arc::new(PackageChecksumDispatcher {
            worker: worker.clone(),
        });
    let handler = package_manager_bg_handler.typed(dispatcher);
    PackageChecksumComposition {
        endpoint: PackageChecksumEndpoint { worker, handler },
        storage_attachment: PackageChecksumStorageAttachment { storage },
    }
}

impl PackageChecksumEndpoint {
    /// Fails closed until the one Storage checksum capability has been attached.
    pub fn ensure_storage_ready(&self) -> Result<(), String> {
        self.worker
            .storage
            .require("checksum readiness")
            .map(|_| ())
    }

    /// Verifies the exact caller order and API-34 big-endian checksum serialization.
    pub fn verify_checksum_signature(
        &self,
        checksums: &[NativeChecksum],
        signature: &[u8],
    ) -> Result<(), String> {
        let inputs = checksums
            .iter()
            .map(|checksum| ChecksumSignatureInput {
                checksum_type: checksum.r#type,
                value: &checksum.value,
            })
            .collect::<Vec<_>>();
        let chains = verify_detached_checksum_signature(&inputs, signature)
            .map_err(|error| format!("checksum signature verification failed: {error:#}"))?;
        if chains.is_empty() || chains.iter().any(Vec::is_empty) {
            return Err("checksum signature verification returned no certificate chain".to_owned());
        }
        Ok(())
    }

    /// Performs the synchronous existence edge, then accepts all remaining work onto the exact
    /// PackageManagerBg Handler.  Once accepted, completion is delivered exactly once there.
    pub fn request_checksums(
        &self,
        mut request: PackageChecksumRequest,
        completion: Box<dyn FnOnce(Vec<NativeApkChecksum>) + Send>,
    ) -> Result<(), PackageChecksumStartError> {
        request.optional &= ALL_TYPES;
        request.required &= ALL_TYPES;
        let target = self
            .worker
            .storage
            .verify_checksum_target(&request.stage, &request.name)
            .map_err(|error| checksum_start_error(&request.name, error))?;
        let event = ChecksumEvent::Start(Box::new(ChecksumStart {
            target,
            request,
            completion: Arc::new(Mutex::new(Some(completion))),
            handler: self.handler.clone(),
        }));
        self.handler
            .send(event, MessageOptions::default())
            .map_err(|error| {
                PackageChecksumStartError::OwnerUnavailable(format!(
                    "PackageManagerBg rejected checksum work: {error}"
                ))
            })
    }
}

fn checksum_start_error(
    name: &str,
    error: PackageInstallerChecksumStorageError,
) -> PackageChecksumStartError {
    match error {
        PackageInstallerChecksumStorageError::TargetNotFound => {
            PackageChecksumStartError::FileNotFound(format!("checksum target {name:?} not found"))
        }
        other => PackageChecksumStartError::OwnerUnavailable(format!(
            "checksum target authority unavailable for {name:?}: {other}"
        )),
    }
}

struct PackageChecksumWorker {
    snapshot_authority: PackageSnapshotAuthority,
    storage: Arc<LatePackageChecksumStorage>,
}

struct PackageChecksumDispatcher {
    worker: Arc<PackageChecksumWorker>,
}

impl TypedEventDispatcher<ChecksumEvent> for PackageChecksumDispatcher {
    fn dispatch(&self, event: ChecksumEvent) {
        self.worker.dispatch(event);
    }
}

enum ChecksumEvent {
    Start(Box<ChecksumStart>),
    Required(ChecksumWork),
}

struct ChecksumStart {
    target: PackageInstallerChecksumTarget,
    request: PackageChecksumRequest,
    completion: ChecksumCompletion,
    handler: TypedHandler<ChecksumEvent>,
}

struct ChecksumWork {
    bundle: PackageInstallerChecksumFdBundle,
    required: i32,
    checksums: BTreeMap<i32, NativeApkChecksum>,
    completion: ChecksumCompletion,
    handler: TypedHandler<ChecksumEvent>,
}

impl PackageChecksumWorker {
    fn dispatch(&self, event: ChecksumEvent) {
        match event {
            ChecksumEvent::Start(start) => {
                let ChecksumStart {
                    target,
                    request,
                    completion,
                    handler,
                } = *start;
                let bundle = match self.storage.open_checksum_fd_bundle(&target) {
                    Ok(bundle) => bundle,
                    Err(error) => {
                        log::error!("Package checksum input became unavailable: {error}");
                        complete(&completion, BTreeMap::new());
                        return;
                    }
                };
                let mut checksums = BTreeMap::new();
                self.add_available_checksums(&bundle, &request, &mut checksums);
                self.process_required(ChecksumWork {
                    bundle,
                    required: request.required,
                    checksums,
                    completion,
                    handler,
                });
            }
            ChecksumEvent::Required(work) => self.process_required(work),
        }
    }

    fn add_available_checksums(
        &self,
        bundle: &PackageInstallerChecksumFdBundle,
        request: &PackageChecksumRequest,
        checksums: &mut BTreeMap<i32, NativeApkChecksum>,
    ) {
        let types = (request.optional | request.required) & ALL_TYPES;
        if needs(TYPE_WHOLE_MERKLE_ROOT_4K_SHA256, types, checksums) {
            match self.available_merkle_digest(bundle) {
                Ok(Some(value)) => {
                    checksums.insert(
                        TYPE_WHOLE_MERKLE_ROOT_4K_SHA256,
                        system_checksum(TYPE_WHOLE_MERKLE_ROOT_4K_SHA256, value),
                    );
                }
                Ok(None) => {}
                Err(error) => log::error!("Package available Merkle checksum failed: {error}"),
            }
        }

        if needs(TYPE_PARTIAL_MERKLE_ROOT_1M_SHA256, types, checksums)
            || needs(TYPE_PARTIAL_MERKLE_ROOT_1M_SHA512, types, checksums)
        {
            let apk_fd_path = proc_fd_path(bundle.apk().as_fd());
            match verify_v2_v3_for_checksums(&apk_fd_path, 34) {
                Ok(verified) => {
                    for (algorithm, value) in verified.protected_content_digests() {
                        let checksum_type = partial_type(*algorithm);
                        if needs(checksum_type, types, checksums) {
                            checksums.insert(
                                checksum_type,
                                system_checksum(checksum_type, value.to_vec()),
                            );
                        }
                    }
                }
                Err(error) => {
                    log::error!("Package v2/v3 available checksum extraction failed: {error:#}")
                }
            }
        }

        self.add_installer_checksums(bundle, request, types, checksums);
    }

    fn available_merkle_digest(
        &self,
        bundle: &PackageInstallerChecksumFdBundle,
    ) -> Result<Option<Vec<u8>>, String> {
        match self
            .storage
            .checksum_enforced_merkle_fact(bundle)
            .map_err(|error| error.to_string())?
        {
            None => Ok(None),
            Some(PackageInstallerChecksumMerkleFact::FsVeritySha256(digest)) => {
                Ok(Some(digest.to_vec()))
            }
            Some(PackageInstallerChecksumMerkleFact::IncFsV4Sha2564k {
                raw_root_hash,
                salt,
                file_size,
                v4_signature,
            }) => {
                if !salt.is_empty() {
                    return Err("IncFS v4 checksum unexpectedly contains a salt".to_owned());
                }
                let verified =
                    verify_v4_checksum_signature(&v4_signature, file_size).map_err(|error| {
                        format!("IncFS v4 signature verification failed: {error:#}")
                    })?;
                if verified.source_length() != file_size
                    || verified.source_length() != bundle.apk().identity().size()
                    || verified.root_hash() != &raw_root_hash
                {
                    return Err(
                        "IncFS v4 signature does not bind the enforced APK identity".to_owned()
                    );
                }
                verified
                    .descriptor_digest()
                    .map(|digest| Some(digest.to_vec()))
                    .map_err(|error| format!("IncFS descriptor digest failed: {error:#}"))
            }
        }
    }

    fn add_installer_checksums(
        &self,
        bundle: &PackageInstallerChecksumFdBundle,
        request: &PackageChecksumRequest,
        types: i32,
        checksums: &mut BTreeMap<i32, NativeApkChecksum>,
    ) {
        let installer_package = match request.installer_package.as_deref() {
            None | Some("com.android.shell") => return,
            Some(package) => package,
        };
        if matches!(
            request.trusted_installer_policy,
            TrustedInstallerPolicy::TrustNone
        ) {
            return;
        }
        let digests_file = match bundle.digests() {
            Some(file) => file,
            None => return,
        };
        let digests = match read_installer_checksums(digests_file.as_fd()) {
            Ok(digests) => digests,
            Err(error) => {
                log::error!("Package failed reading installer .digests: {error}");
                return;
            }
        };

        let (current, past) = if let Some(signature_file) = bundle.signature() {
            let signature = match read_all(signature_file.as_fd()) {
                Ok(signature) => signature,
                Err(error) => {
                    log::error!("Package failed reading installer checksum signature: {error}");
                    return;
                }
            };
            let signature_inputs = digests
                .iter()
                .map(|checksum| ChecksumSignatureInput {
                    checksum_type: checksum.checksum_type,
                    value: &checksum.value,
                })
                .collect::<Vec<_>>();
            match verify_detached_checksum_signature(&signature_inputs, &signature) {
                Ok(chains) => {
                    let current = chains
                        .into_iter()
                        .flat_map(|chain| chain.into_iter().map(|bytes|
                            crate::native_package_state::settings::CertificateBytes::new(Vec::from(bytes))))
                        .collect::<Vec<_>>();
                    (current, Vec::new())
                }
                Err(error) => {
                    log::error!(
                        "Package installer checksum signature is invalid; removing companions: {error:#}"
                    );
                    self.cleanup_invalid_companions(bundle);
                    return;
                }
            }
        } else {
            match self
                .snapshot_authority
                .checksum_installer_signing(installer_package)
            {
                Ok(Some(PackageChecksumInstallerSigning { current, past })) => (current, past),
                Ok(None) => {
                    log::error!("Package checksum installer {installer_package:?} was not found");
                    return;
                }
                Err(error) => {
                    log::error!("Package checksum installer signing facts failed: {error}");
                    return;
                }
            }
        };
        let trusted_certificate =
            match trusted_certificate(&current, &past, &request.trusted_installer_policy) {
                Some(certificate) => certificate,
                None => return,
            };

        for digest in &digests {
            if let Some(system) = checksums.get(&digest.checksum_type) {
                if system.value != digest.value {
                    log::error!(
                        "Package installer checksum type {} mismatches system digest; removing companions",
                        digest.checksum_type
                    );
                    self.cleanup_invalid_companions(bundle);
                    return;
                }
            }
        }
        for digest in digests {
            if is_known_type(digest.checksum_type) && needs(digest.checksum_type, types, checksums)
            {
                checksums.insert(
                    digest.checksum_type,
                    NativeApkChecksum {
                        splitName: None,
                        r#type: digest.checksum_type,
                        value: digest.value,
                        installerPackageName: Some(installer_package.to_owned()),
                        installerCertificate: Some(trusted_certificate.clone()),
                    },
                );
            }
        }
    }

    fn cleanup_invalid_companions(&self, bundle: &PackageInstallerChecksumFdBundle) {
        let report = self.storage.remove_invalid_checksum_companions(bundle);
        log::warn!("Package invalid checksum companion cleanup: {report:?}");
    }

    fn process_required(&self, mut work: ChecksumWork) {
        if !has_missing(work.required, &work.checksums) {
            complete_work(work);
            return;
        }
        match self.storage.recheck_checksum_fully_loaded(&work.bundle) {
            Ok(PackageInstallerChecksumLoadState::IncrementalMissingBlocks) => {
                let handler = work.handler.clone();
                let completion = Arc::clone(&work.completion);
                let partial = work.checksums.clone();
                if let Err(error) = handler.send_delayed(
                    ChecksumEvent::Required(work),
                    REQUIRED_RECHECK_DELAY_MILLIS,
                    MessageOptions::default(),
                ) {
                    // This is already executing on PackageManagerBg; queue shutdown cannot become
                    // a lost callback or false success.
                    log::error!("PackageManagerBg rejected checksum recheck: {error}");
                    complete(&completion, partial);
                }
                return;
            }
            Ok(PackageInstallerChecksumLoadState::NotIncremental)
            | Ok(PackageInstallerChecksumLoadState::IncrementalFullyLoaded) => {}
            Err(error) => {
                log::error!("Package checksum IncFS availability check failed: {error}")
            }
        }

        self.calculate_required(&work.bundle, work.required, &mut work.checksums);
        complete_work(work);
    }

    fn calculate_required(
        &self,
        bundle: &PackageInstallerChecksumFdBundle,
        required: i32,
        checksums: &mut BTreeMap<i32, NativeApkChecksum>,
    ) {
        if needs(TYPE_WHOLE_MERKLE_ROOT_4K_SHA256, required, checksums) {
            match fsverity_digest(bundle.apk().as_fd(), bundle.apk().identity().size()) {
                Ok(value) => {
                    checksums.insert(
                        TYPE_WHOLE_MERKLE_ROOT_4K_SHA256,
                        system_checksum(TYPE_WHOLE_MERKLE_ROOT_4K_SHA256, value),
                    );
                }
                Err(error) => log::error!("Package required fs-verity checksum failed: {error}"),
            }
        }
        for (checksum_type, algorithm) in [
            (TYPE_WHOLE_MD5, MessageDigest::md5()),
            (TYPE_WHOLE_SHA1, MessageDigest::sha1()),
            (TYPE_WHOLE_SHA256, MessageDigest::sha256()),
            (TYPE_WHOLE_SHA512, MessageDigest::sha512()),
        ] {
            if needs(checksum_type, required, checksums) {
                match whole_file_digest(bundle.apk().as_fd(), algorithm) {
                    Ok(value) => {
                        checksums.insert(checksum_type, system_checksum(checksum_type, value));
                    }
                    Err(error) => log::error!(
                        "Package required whole-file checksum type {checksum_type} failed: {error}"
                    ),
                }
            }
        }

        let requested = [
            (
                TYPE_PARTIAL_MERKLE_ROOT_1M_SHA256,
                ProtectedContentDigestAlgorithm::Sha256,
            ),
            (
                TYPE_PARTIAL_MERKLE_ROOT_1M_SHA512,
                ProtectedContentDigestAlgorithm::Sha512,
            ),
        ]
        .into_iter()
        .filter_map(|(checksum_type, algorithm)| {
            needs(checksum_type, required, checksums).then_some(algorithm)
        })
        .collect::<Vec<_>>();
        if !requested.is_empty() {
            let apk_fd_path = proc_fd_path(bundle.apk().as_fd());
            match compute_partial_content_digests(&apk_fd_path, &requested) {
                Ok(values) => {
                    for (algorithm, value) in values {
                        let checksum_type = partial_type(algorithm);
                        checksums.insert(
                            checksum_type,
                            system_checksum(checksum_type, value.into_vec()),
                        );
                    }
                }
                Err(error) => {
                    log::error!("Package required partial checksum calculation failed: {error:#}")
                }
            }
        }
    }
}

fn complete(completion: &ChecksumCompletion, checksums: BTreeMap<i32, NativeApkChecksum>) {
    let callback = completion
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(callback) = callback {
        callback(checksums.into_values().collect());
    }
}

fn complete_work(work: ChecksumWork) {
    let ChecksumWork {
        checksums,
        completion,
        ..
    } = work;
    complete(&completion, checksums);
}

fn needs(checksum_type: i32, types: i32, checksums: &BTreeMap<i32, NativeApkChecksum>) -> bool {
    types & checksum_type != 0 && !checksums.contains_key(&checksum_type)
}

fn has_missing(required: i32, checksums: &BTreeMap<i32, NativeApkChecksum>) -> bool {
    [
        TYPE_WHOLE_MERKLE_ROOT_4K_SHA256,
        TYPE_WHOLE_MD5,
        TYPE_WHOLE_SHA1,
        TYPE_WHOLE_SHA256,
        TYPE_WHOLE_SHA512,
        TYPE_PARTIAL_MERKLE_ROOT_1M_SHA256,
        TYPE_PARTIAL_MERKLE_ROOT_1M_SHA512,
    ]
    .into_iter()
    .any(|checksum_type| needs(checksum_type, required, checksums))
}

fn is_known_type(checksum_type: i32) -> bool {
    checksum_type > 0 && checksum_type.count_ones() == 1 && checksum_type & ALL_TYPES != 0
}

fn partial_type(algorithm: ProtectedContentDigestAlgorithm) -> i32 {
    match algorithm {
        ProtectedContentDigestAlgorithm::Sha256 => TYPE_PARTIAL_MERKLE_ROOT_1M_SHA256,
        ProtectedContentDigestAlgorithm::Sha512 => TYPE_PARTIAL_MERKLE_ROOT_1M_SHA512,
    }
}

fn system_checksum(checksum_type: i32, value: Vec<u8>) -> NativeApkChecksum {
    NativeApkChecksum {
        splitName: None,
        r#type: checksum_type,
        value,
        installerPackageName: None,
        installerCertificate: None,
    }
}

fn trusted_certificate(
    current: &[crate::native_package_state::settings::CertificateBytes],
    past: &[crate::native_package_state::settings::CertificateBytes],
    policy: &TrustedInstallerPolicy,
) -> Option<Vec<u8>> {
    let first = current.first()?;
    match policy {
        TrustedInstallerPolicy::TrustAll => Some(first.as_ref().clone()),
        TrustedInstallerPolicy::TrustNone => None,
        TrustedInstallerPolicy::Certificates(trusted) => current
            .iter()
            .find(|certificate| trusted.contains(certificate.as_ref()))
            .or_else(|| {
                past.iter()
                    .find(|certificate| trusted.contains(certificate.as_ref()))
            })
            .map(|certificate| certificate.as_ref().clone()),
    }
}

struct InstallerChecksum {
    checksum_type: i32,
    value: Vec<u8>,
}

fn read_installer_checksums(fd: BorrowedFd<'_>) -> Result<Vec<InstallerChecksum>, String> {
    let bytes = read_all(fd)?;
    let mut cursor = 0usize;
    let mut checksums = Vec::new();
    while checksums.len() < MAX_INSTALLER_CHECKSUMS {
        let checksum_type = match read_be_i32(&bytes, &mut cursor) {
            Some(value) => value,
            None => break,
        };
        let value_length = match read_be_i32(&bytes, &mut cursor) {
            Some(value) => value,
            None => break,
        };
        let value_length = usize::try_from(value_length)
            .map_err(|_| "installer checksum has a negative value length".to_owned())?;
        let end = cursor
            .checked_add(value_length)
            .ok_or_else(|| "installer checksum value length overflow".to_owned())?;
        if end > bytes.len() {
            return Err("installer checksum value is truncated".to_owned());
        }
        checksums.push(InstallerChecksum {
            checksum_type,
            value: bytes[cursor..end].to_vec(),
        });
        cursor = end;
    }
    Ok(checksums)
}

fn read_be_i32(bytes: &[u8], cursor: &mut usize) -> Option<i32> {
    let end = cursor.checked_add(4)?;
    let value = bytes.get(*cursor..end)?;
    *cursor = end;
    Some(i32::from_be_bytes(value.try_into().ok()?))
}

fn read_all(fd: BorrowedFd<'_>) -> Result<Vec<u8>, String> {
    let owned = fd
        .try_clone_to_owned()
        .map_err(|error| format!("clone checksum fd: {error}"))?;
    let mut file = File::from(owned);
    file.seek(SeekFrom::Start(0))
        .map_err(|error| format!("seek checksum fd: {error}"))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| format!("read checksum fd: {error}"))?;
    Ok(bytes)
}

fn proc_fd_path(fd: BorrowedFd<'_>) -> String {
    format!("/proc/self/fd/{}", fd.as_raw_fd())
}

fn whole_file_digest(fd: BorrowedFd<'_>, algorithm: MessageDigest) -> Result<Vec<u8>, String> {
    let owned = fd
        .try_clone_to_owned()
        .map_err(|error| format!("clone APK fd: {error}"))?;
    let mut file = File::from(owned);
    file.seek(SeekFrom::Start(0))
        .map_err(|error| format!("seek APK fd: {error}"))?;
    let mut hasher = Hasher::new(algorithm).map_err(|error| error.to_string())?;
    let mut buffer = [0u8; 128 * 1024];
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|error| format!("read APK fd: {error}"))?;
        if count == 0 {
            break;
        }
        hasher
            .update(&buffer[..count])
            .map_err(|error| error.to_string())?;
    }
    hasher
        .finish()
        .map(|digest| digest.to_vec())
        .map_err(|error| error.to_string())
}

#[repr(C)]
struct LibFsverityMerkleTreeParams {
    version: u32,
    hash_algorithm: u32,
    file_size: u64,
    block_size: u32,
    salt_size: u32,
    salt: *const u8,
    reserved1: [u64; 8],
    metadata_callbacks: *const c_void,
    reserved2: [usize; 7],
}

#[repr(C)]
struct LibFsverityDigest {
    digest_algorithm: u16,
    digest_size: u16,
}

type LibFsverityReadFn =
    unsafe extern "C" fn(fd: *mut c_void, buf: *mut c_void, count: usize) -> i32;

extern "C" {
    fn libfsverity_compute_digest(
        fd: *mut c_void,
        read_fn: LibFsverityReadFn,
        params: *const LibFsverityMerkleTreeParams,
        digest_ret: *mut *mut LibFsverityDigest,
    ) -> i32;
}

unsafe extern "C" fn fsverity_read(fd: *mut c_void, buf: *mut c_void, count: usize) -> i32 {
    let file = &mut *fd.cast::<File>();
    let output = std::slice::from_raw_parts_mut(buf.cast::<u8>(), count);
    match file.read_exact(output) {
        Ok(()) => 0,
        Err(error) => -error.raw_os_error().unwrap_or(libc::EIO),
    }
}

fn fsverity_digest(fd: BorrowedFd<'_>, file_size: u64) -> Result<Vec<u8>, String> {
    let owned = fd
        .try_clone_to_owned()
        .map_err(|error| format!("clone APK fd for fs-verity: {error}"))?;
    let mut file = File::from(owned);
    file.seek(SeekFrom::Start(0))
        .map_err(|error| format!("seek APK fd for fs-verity: {error}"))?;
    let params = LibFsverityMerkleTreeParams {
        version: 1,
        hash_algorithm: FSVERITY_HASH_ALG_SHA256,
        file_size,
        block_size: 4096,
        salt_size: 0,
        salt: ptr::null(),
        reserved1: [0; 8],
        metadata_callbacks: ptr::null(),
        reserved2: [0; 7],
    };
    let mut digest = ptr::null_mut();
    let status = unsafe {
        libfsverity_compute_digest(
            (&mut file as *mut File).cast(),
            fsverity_read,
            &params,
            &mut digest,
        )
    };
    if status != 0 || digest.is_null() {
        if !digest.is_null() {
            unsafe { libc::free(digest.cast()) };
        }
        return Err(format!(
            "libfsverity_compute_digest failed (status {status})"
        ));
    }
    let result = unsafe {
        let header = &*digest;
        if header.digest_algorithm as u32 != FSVERITY_HASH_ALG_SHA256
            || header.digest_size as usize != FSVERITY_DIGEST_SIZE_SHA256
        {
            Err(format!(
                "libfsverity returned algorithm {} size {}",
                header.digest_algorithm, header.digest_size
            ))
        } else {
            let bytes = (digest.cast::<u8>()).add(std::mem::size_of::<LibFsverityDigest>());
            Ok(std::slice::from_raw_parts(bytes, FSVERITY_DIGEST_SIZE_SHA256).to_vec())
        }
    };
    unsafe { libc::free(digest.cast()) };
    result
}
