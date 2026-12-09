// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageManager-owned install/restore effect for PackageInstaller.
//!
//! `PackageInstallerSession` owns the mutable session graph.  The actual APK/APEX mutation remains
//! with PackageManager's `InstallingSession`/`InstallPackageHelper` path.  This adapter is the
//! narrow handoff between those owners: it validates the immutable session generation, waits for
//! Package's real transaction and post-install queue, and consumes PackageInstaller's no-kill
//! capabilities at Package's one `mNoKillInstallObservers` analogue before replacement dispatch.

#[cfg(not(native_services_image))]
extern crate self as native_package_install_effects;
#[cfg(not(native_services_image))]
extern crate native_domain_verification;
#[cfg(not(native_services_image))]
extern crate native_package_installer;
#[cfg(not(native_services_image))]
extern crate native_permission_manager;
#[cfg(not(native_services_image))]
extern crate native_storage_process;
#[cfg(not(native_services_image))]
extern crate native_user_service;

mod apk_checksums;
mod session_commit_broadcast_projection;

use apk_checksums::compose_package_checksum_endpoint;
pub use apk_checksums::{PackageChecksumEndpoint, PackageChecksumStorageAttachment};
use apkverify::{
    verify_source_stamp as verify_apk_source_stamp, verify_v4_checksum_signature,
    SourceStampVerification,
};
pub use session_commit_broadcast_projection::NativePackageInstallerSessionCommitBroadcastProjectionAdapter;

use crate::native_package_installer::{
    DataLoaderPreparationResult, DataLoaderReleaseReason, InstallCompletion,
    IncrementalInstallFinalizationCapability, InstalledSession, OpenedStageWrite,
    PackageChecksumRequest, PackageChecksumStartError, PackageInstallerEffects,
    PackageInstallerNoKillInstallObserver,
    PackageInstallerNoKillInstallObserverRegistration, PackageInstallerPackageEffectsSource,
    PackageInstallerActivityManagerEffectsSource,
    PackageInstallerPackageEnvironmentSource, PackageInstallerPackagePublicationSource,
    PackageInstallerInstalledPackagePlacement, PackageInstallerInstalledValidationFacts,
    PackageInstallerPackageSnapshot, PackageInstallerPackageSnapshotReceipt,
    PackageInstallerStagedApexTransitionObserver, PackageInstallerStagedSessionSource,
    PackageInstallerSessionCommitBroadcastConsumer, PackageInstallerVerificationEffectsSource,
    PackageSessionCommitEvent, ReadyStagedApexSession, SessionInstallWork, SessionSetWork,
    StageLease, StageLeaseReceipt, StageLeaseRequest, StageLocation, StageWriteRequest,
};
use crate::native_app_integrity::{
    AppIntegrityPackageEffects, PackageInstallerAppIntegrityVerificationSource,
};
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityInstallRequest::NativeIntegrityInstallRequest;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityVerificationResult::NativeIntegrityVerificationResult;
use binder::{ParcelFileDescriptor, Strong, ThreadState};
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeApkChecksum::NativeApkChecksum;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeChecksum::NativeChecksum;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallConstraints::NativeInstallConstraints;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallResult::NativeInstallResult;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativePreapprovalDetails::NativePreapprovalDetails;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::INativePackageInstaller::INativePackageInstaller;
use crate::native_package_service::{
    domain_verification_consumer::PackageDomainVerificationRemovalSettingsTransaction,
    install_broadcast_consumer::{
        PackageInstallBroadcastBehavior, PackageInstallBroadcastConfigurationRecipients,
        PackageInstallBroadcastEffects, PackageInstallBroadcastInstallerFacts,
        PackageInstallBroadcastKind, PackageInstallBroadcastLeaf,
        PackageInstallBroadcastUserTargets, PackageInstallBroadcastVisibility,
        PackageInstallNoKillObserverDispatch, PackageInstallPackageCallbacks,
        PackageInstallPostCommitBroadcastEvent, PackageInstallPostCommitBroadcastInput,
        PackageInstallPostCommitReadiness,
    },
    PackageDomainVerificationInstallOperation,
    PackageDomainVerificationInstallSettingsTransaction, PackageDomainVerificationInstallFailure,
    PackageDomainVerificationParsedInstallFacts,
    PackageDomainVerificationSettingsParticipant,
    PackageInstallHandlerExecutor, PackageInstallNoKillObserverCapability,
    PackageInstallNoKillObserverRegistrar, PackageInstallPendingKillObserverRegistrar,
    PackageInstallPostInstallLeaf,
    PackageInstallSessionAuthorityHandoff, PackageIntegrityVerificationHandoff,
    PackageInstallPostCommitTransitionFacts, PackageInstallPreviousPackageFacts,
    PackageInstallSnapshotTransaction,
    PackageInstallerPackageDirectEffectsHandoff,
    PackageInstallerSnapshotFacts, PackageInstallerSnapshotFactsSource, PackagePermissionSnapshot,
    PackageSnapshotAuthority, PackageStagedApexObserverNotifier,
    PackageStagedSessionSource, PackageSystemDataLoaderNoKillInstallObserver,
    PackageSystemDataLoaderRemovalNotifier, PackageUninstallProtectedPackagesConsumer,
    PackageUninstallProtectedPackagesHandoff, UnpublishedNativePackageOwner,
};
use crate::native_package_service::uninstall_activity_manager_consumer::{
    PackageUninstallActivityManagerAttachment, PackageUninstallLockedTaskAttachment,
    PackageUninstallPermissionAttachment, PackageUninstallPackageCallbacks,
};
use crate::native_user_service::UserUnlockStateSource;
use crate::native_domain_verification::{
    DomainVerificationPackageInstallOperation, DomainVerificationPackageInstallTransaction,
    DomainVerificationPackageIntentFilter, DomainVerificationPackageProjection,
    DomainVerificationPackageRemovalTransaction, DomainVerificationPackageUserState,
    DomainVerificationParsedPackageInstallFacts, DomainVerificationSettingsFragments,
    NativeDomainVerificationPackageAdapter, NativeDomainVerificationSettingsParticipant,
};
use native_framework::native_handler_runtime::{
    CallbackFailure, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use crate::native_package_state::{
    abi::{
        AppliedPackageAbi, CxxNativeLibraryHelper, NativeLibraryEffects, PackageAbiErrorKind,
        PackageAbiProjection,
    },
    install::{
        build_install_runtime_info, build_install_seinfo, prepare_install, prepare_install_abis,
        reconcile_installs, InstallAbiInput, InstallError, InstallErrorKind, InstallFlags,
        InstallPermissionRuntimeInfo, InstallRequest, InstalledManifestSnapshot,
        ReconciledInstallBatch,
    },
    manifest::{
        validate_android_package_name, ManifestMetaDataValue, ManifestPackageVerifier,
        PackageManifest,
    },
    selinux_mmac::PackageSeInfoSource,
    settings::PackageDomainVerificationSettingsFragments,
    signing::{verify_package_signing, ApkSignatureScheme, VerifiedPackageSigning},
};
use crate::native_permission_manager::owner::{
    PermissionInstallKind, PermissionInstallParams, PermissionInstallerState,
    PermissionPackageInstallBatchPersistenceFailure, PermissionPackageInstallBatchTransaction,
    PermissionPackageListRuntimeProjection, PersistedPermissionPackageInstallBatchTransaction,
};
use crate::native_permission_manager::system_server::{
    NativePermissionPackageInstallRequestBuilder, PermissionPackageInstallRawBatchRequest,
    PermissionPackageInstallRawRequest, PermissionPackageInstallRawUidMemberFacts,
    PermissionPackageInstallRawUserFacts, PermissionPackageInstallProjection,
};
use crate::native_permission_manager::PermissionPackageAdapter;
use crate::native_permission_state::state::PermissionPackageIdentity;
use crate::native_storage_process::{
    InstalledUserAppDataSpec, PackageAppDataSpec, PackageInstallAppDataEffects,
    PostCommitAppDataReport, PostCommitAppDataRequest, ProcessStorageSnapshotAdapter,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const DATA_LOADER_NONE: i32 = 0;
const DATA_LOADER_STREAMING: i32 = 1;
const DATA_LOADER_INCREMENTAL: i32 = 2;
// API-34 PackageManager/PackageInstaller constants consumed at the frozen D02 effect boundary.
const INSTALL_DONT_KILL_APP: i32 = 0x0000_1000;
const INSTALL_FULL_APP: i32 = 0x0000_4000;
const INSTALL_REPLACE_EXISTING: i32 = 0x0000_0002;
const INSTALL_ALLOW_TEST: i32 = 0x0000_0004;
const INSTALL_FROM_ADB: i32 = 0x0000_0020;
const INSTALL_ALL_USERS: i32 = 0x0000_0040;
const INSTALL_REQUEST_DOWNGRADE: i32 = 0x0000_0080;
const INSTALL_GRANT_ALL_REQUESTED_PERMISSIONS: i32 = 0x0000_0100;
const INSTALL_INSTANT_APP: i32 = 0x0000_0800;
const INSTALL_VIRTUAL_PRELOAD: i32 = 0x0001_0000;
const INSTALL_APEX: i32 = 0x0002_0000;
const INSTALL_ENABLE_ROLLBACK: i32 = 0x0004_0000;
const INSTALL_ALLOW_DOWNGRADE: i32 = 0x0010_0000;
const INSTALL_ALL_WHITELIST_RESTRICTED_PERMISSIONS: i32 = 0x0040_0000;
const INSTALL_BYPASS_LOW_TARGET_SDK_BLOCK: i32 = 0x0100_0000;
const INSTALL_FAILED_INTERNAL_ERROR: i32 = -110;
const INSTALL_FAILED_ALREADY_EXISTS: i32 = -1;
const INSTALL_FAILED_INVALID_APK: i32 = -2;
const INSTALL_FAILED_DUPLICATE_PACKAGE: i32 = -5;
const INSTALL_FAILED_UPDATE_INCOMPATIBLE: i32 = -7;
const INSTALL_FAILED_SHARED_USER_INCOMPATIBLE: i32 = -8;
const INSTALL_FAILED_MISSING_SHARED_LIBRARY: i32 = -9;
const INSTALL_FAILED_OLDER_SDK: i32 = -12;
const INSTALL_FAILED_TEST_ONLY: i32 = -15;
const INSTALL_FAILED_VERSION_DOWNGRADE: i32 = -25;
const INSTALL_FAILED_PERMISSION_MODEL_DOWNGRADE: i32 = -26;
const INSTALL_FAILED_DEPRECATED_SDK_VERSION: i32 = -29;
const INSTALL_FAILED_NO_MATCHING_ABIS: i32 = -113;
const INSTALL_FAILED_SESSION_INVALID: i32 = -116;
const INSTALL_FAILED_VERIFICATION_FAILURE: i32 = -22;
const DELETE_FAILED_INTERNAL_ERROR: i32 = -1;
const STATUS_FAILURE: i32 = 1;
const INTEGRITY_VERIFICATION_ALLOW: i32 = 1;
const INTEGRITY_VERIFICATION_REJECT: i32 = 0;
const CHECK_PENDING_INTEGRITY_VERIFICATION: i32 = 26;
const DEFAULT_INTEGRITY_VERIFICATION_TIMEOUT_MILLIS: i64 = 30_000;
const CURRENT_API_LEVEL: u32 = 34;
const FRAMEWORK_RES_APK: &str = "/system/framework/framework-res.apk";
const INVALID_SESSION_ID: i32 = -1;
const INVALID_UID: i32 = -1;
const MODE_FULL_INSTALL: i32 = 1;
const MODE_INHERIT_EXISTING: i32 = 2;
const INSTALL_REASON_ROLLBACK: i32 = 5;
const VERSION_CODE_HIGHEST: i64 = i64::MAX;
const USER_ALL: i32 = -1;
const USER_SYSTEM: i32 = 0;
const USE_FULL_SCREEN_INTENT: &str = "android.permission.USE_FULL_SCREEN_INTENT";

/// Retained Incremental finalization capabilities for one atomic Package install batch.
///
/// Package creates this from the validated D02 work before mutation, calls `handoff` only after
/// it selected and renamed to each final code path, and calls `complete` only after Storage
/// post-commit succeeds. Any failure cancels every still-retained Incremental generation.
pub struct PackageIncrementalFinalization {
    capabilities: BTreeMap<i32, IncrementalInstallFinalizationCapability>,
}

impl PackageIncrementalFinalization {
    /// Captures every session-bound Incremental capability after validating atomic coverage.
    pub fn from_sessions(sessions: &SessionSetWork) -> Result<Self, String> {
        validate_incremental_capabilities(sessions)?;
        Ok(Self {
            capabilities: sessions
                .sessions
                .iter()
                .filter_map(|session| {
                    session
                        .incremental_finalization
                        .clone()
                        .map(|capability| (session.session_id, capability))
                })
                .collect(),
        })
    }

    /// Transfers each retained Incremental generation to its exact final code path.
    pub fn handoff(&self, final_code_paths: &BTreeMap<i32, String>) -> Result<(), String> {
        let expected = self.capabilities.keys().copied().collect::<BTreeSet<_>>();
        let supplied = final_code_paths.keys().copied().collect::<BTreeSet<_>>();
        if expected != supplied {
            self.cancel_all();
            return Err(format!(
                "Incremental final paths cover sessions {supplied:?}, expected {expected:?}"
            ));
        }
        for (session_id, capability) in &self.capabilities {
            let final_code_path = &final_code_paths[session_id];
            if let Err(error) = capability.handoff(final_code_path) {
                self.cancel_all();
                return Err(format!(
                    "Incremental HANDOFF failed for Package session {session_id}: {error}"
                ));
            }
        }
        Ok(())
    }

    /// Marks all handed-off Incremental generations complete, cancelling the batch on failure.
    pub fn complete(self) -> Result<(), String> {
        for (session_id, capability) in &self.capabilities {
            if let Err(error) = capability.complete() {
                self.cancel_all();
                return Err(format!(
                    "Incremental COMPLETE failed for Package session {session_id}: {error}"
                ));
            }
        }
        Ok(())
    }

    /// Cancels every still-retained Incremental generation in the atomic batch.
    pub fn cancel(self) {
        self.cancel_all();
    }

    fn cancel_all(&self) {
        for capability in self.capabilities.values() {
            let _ = capability.cancel();
        }
    }
}

/// Process-local DomainVerification participant used by Package's install/removal Settings
/// transactions.
///
/// This wrapper owns no Domain or Package state. It converts Package's immutable unpublished
/// projection into Domain's frozen input and keeps each opaque Domain token paired with the exact
/// adapter that prepared it. Integration constructs it from the settings participant and package
/// adapter returned by the same unpublished DomainVerification composition.
#[derive(Clone)]
pub struct PackageDomainVerificationParticipant {
    settings: NativeDomainVerificationSettingsParticipant,
    package: NativeDomainVerificationPackageAdapter,
}

impl PackageDomainVerificationParticipant {
    /// Pairs the Settings and Package adapters from one unpublished Domain generation.
    pub fn new(
        settings: NativeDomainVerificationSettingsParticipant,
        package: NativeDomainVerificationPackageAdapter,
    ) -> Self {
        Self { settings, package }
    }
}

struct PackageDomainRemovalToken {
    package: NativeDomainVerificationPackageAdapter,
    transaction: DomainVerificationPackageRemovalTransaction,
    fragments: PackageDomainVerificationSettingsFragments,
}

impl PackageDomainVerificationRemovalSettingsTransaction for PackageDomainRemovalToken {
    fn package_name(&self) -> &str {
        self.transaction.package_name()
    }

    fn post_delete_settings_fragments(&self) -> &PackageDomainVerificationSettingsFragments {
        &self.fragments
    }

    fn acknowledge(self: Box<Self>) -> Result<(), String> {
        self.package
            .acknowledge_package_removal_settings_transaction(self.transaction)
    }
}

struct PackageDomainInstallToken {
    package: NativeDomainVerificationPackageAdapter,
    transaction: DomainVerificationPackageInstallTransaction,
    package_names: Vec<String>,
    fragments: PackageDomainVerificationSettingsFragments,
}

impl PackageDomainVerificationInstallSettingsTransaction for PackageDomainInstallToken {
    fn package_names(&self) -> &[String] {
        &self.package_names
    }

    fn post_install_settings_fragments(&self) -> &PackageDomainVerificationSettingsFragments {
        &self.fragments
    }

    fn acknowledge(self: Box<Self>) -> Result<(), PackageDomainVerificationInstallFailure> {
        self.package
            .acknowledge_package_install_settings_transaction(self.transaction).map_err(domain_install_failure)
    }
}

impl PackageDomainVerificationSettingsParticipant for PackageDomainVerificationParticipant {
    fn generate_new_id_for_settings(&self)
        -> Result<String, crate::native_package_state::settings::SettingsReadFailure> {
        // The SAME already-published Domain ID allocator is used by boot reconciliation.
        // Its only Result error is the existing Native publication boundary, not a captured
        // Java Throwable; preserve it as opaque unchecked failure, never an XML/number error.
        self.package.generate_new_id().map_err(|message|
            crate::native_package_state::settings::SettingsReadFailure::unchecked(
                native_framework::native_handler_runtime::CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other, message))))
    }

    fn read_package_settings_section(&self, start: &native_framework::native_xml::Element,
        reader: &mut native_framework::native_xml::ResolvedReader)
        -> Result<(), crate::native_package_state::settings::SettingsReadFailure> {
        self.settings.read_package_settings_section(start, reader).map_err(domain_read_failure)
    }

    fn read_legacy_settings_section(&self, start: &native_framework::native_xml::Element,
        reader: &mut native_framework::native_xml::ResolvedReader)
        -> Result<(), crate::native_package_state::settings::SettingsReadFailure> {
        self.settings.read_legacy_settings_section(start, reader).map_err(domain_read_failure)
    }

    fn read_legacy_package_settings_section(&self, package: &str,
        start: &native_framework::native_xml::Element,
        reader: &mut native_framework::native_xml::ResolvedReader)
        -> Result<(), crate::native_package_state::settings::SettingsReadFailure> {
        self.settings.read_legacy_package_settings_section(package, start, reader)
            .map_err(domain_read_failure)
    }

    fn read_package_settings_fragments(
        &self,
        fragments: PackageDomainVerificationSettingsFragments,
    ) -> Result<(), String> {
        self.settings
            .read_package_settings_fragments(domain_fragments(fragments))
    }

    fn package_settings_fragments(
        &self,
    ) -> Result<PackageDomainVerificationSettingsFragments, String> {
        self.settings
            .package_settings_fragments()
            .map(package_fragments)
    }

    fn clear_package_for_boot_removal(&self, package_name: &str) -> Result<(), String> {
        self.package.clear_package_for_boot_removal(package_name)
    }

    fn prepare_package_removal_settings_transaction(
        &self,
        package_name: &str,
    ) -> Result<Box<dyn PackageDomainVerificationRemovalSettingsTransaction>, String> {
        let transaction = self
            .package
            .prepare_package_removal_settings_transaction(package_name)?;
        let fragments = package_fragments(transaction.settings_fragments().clone());
        Ok(Box::new(PackageDomainRemovalToken {
            package: self.package.clone(),
            transaction,
            fragments,
        }))
    }

    fn prepare_package_install_settings_transaction(
        &self,
        operations: Vec<PackageDomainVerificationInstallOperation>,
    ) -> Result<Box<dyn PackageDomainVerificationInstallSettingsTransaction>, PackageDomainVerificationInstallFailure> {
        let operations = operations
            .into_iter()
            .map(domain_install_operation)
            .collect::<Vec<_>>();
        let transaction = self
            .package
            .prepare_package_install_settings_transaction(operations).map_err(domain_install_failure)?;
        let package_names = transaction.package_names().to_vec();
        let fragments = package_fragments(transaction.settings_fragments().clone());
        Ok(Box::new(PackageDomainInstallToken {
            package: self.package.clone(),
            transaction,
            package_names,
            fragments,
        }))
    }
}

fn domain_install_failure(error: crate::native_domain_verification::DomainVerificationError)
    -> PackageDomainVerificationInstallFailure {
    match error {
        crate::native_domain_verification::DomainVerificationError::Existing(message) =>
            PackageDomainVerificationInstallFailure::Existing(message),
        crate::native_domain_verification::DomainVerificationError::Original(failure) =>
            PackageDomainVerificationInstallFailure::Original(failure),
    }
}

fn domain_read_failure(error: crate::native_domain_verification::DomainVerificationSettingsReadError)
    -> crate::native_package_state::settings::SettingsReadFailure {
    match error {
        crate::native_domain_verification::DomainVerificationSettingsReadError::Parser(error) => {
            let checked = native_framework::native_xml::file_exception(&error);
            crate::native_package_state::settings::SettingsReadFailure::from_io(error, checked)
        }
        crate::native_domain_verification::DomainVerificationSettingsReadError::Original(failure) =>
            crate::native_package_state::settings::SettingsReadFailure::unchecked(failure),
    }
}

fn package_fragments(
    fragments: DomainVerificationSettingsFragments,
) -> PackageDomainVerificationSettingsFragments {
    PackageDomainVerificationSettingsFragments {
        modern: fragments.modern,
        legacy: fragments.legacy,
    }
}

fn domain_fragments(
    fragments: PackageDomainVerificationSettingsFragments,
) -> DomainVerificationSettingsFragments {
    DomainVerificationSettingsFragments {
        modern: fragments.modern,
        legacy: fragments.legacy,
    }
}

fn domain_install_operation(
    operation: PackageDomainVerificationInstallOperation,
) -> DomainVerificationPackageInstallOperation {
    match operation {
        PackageDomainVerificationInstallOperation::NewPackage { new_package } => {
            DomainVerificationPackageInstallOperation::NewPackage {
                new_package: domain_install_facts(new_package),
            }
        }
        PackageDomainVerificationInstallOperation::UpdatePackage {
            old_package,
            new_package,
        } => DomainVerificationPackageInstallOperation::UpdatePackage {
            old_package: domain_install_facts(old_package),
            new_package: domain_install_facts(new_package),
        },
    }
}

fn domain_install_facts(
    facts: PackageDomainVerificationParsedInstallFacts,
) -> DomainVerificationParsedPackageInstallFacts {
    let package = facts.package;
    DomainVerificationParsedPackageInstallFacts {
        projection: DomainVerificationPackageProjection {
            package_name: package.package_name().to_owned(),
            domain_set_id: package.domain_set_id().to_owned(),
            signature_sha256: package.signature_sha256().map(str::to_owned),
            system_package: package.system_package(),
            intent_filters: package
                .intent_filters()
                .iter()
                .map(|filter| DomainVerificationPackageIntentFilter {
                    auto_verify: filter.auto_verify(),
                    has_default_category: filter.has_default_category(),
                    handles_web_uris: filter.handles_web_uris(),
                    handles_auto_verify_web_uris: filter.handles_auto_verify_web_uris(),
                    hosts: filter.hosts().to_vec(),
                })
                .collect(),
            user_states: package
                .user_states()
                .iter()
                .map(|state| DomainVerificationPackageUserState {
                    user_id: state.user_id(),
                    installed: state.installed(),
                    enabled: state.enabled(),
                    suspended: state.suspended(),
                    instant_app: state.instant_app(),
                    first_install_time_millis: state.first_install_time_millis(),
                })
                .collect(),
        },
        version_code: facts.version_code,
        target_sdk_version: facts.target_sdk_version,
    }
}

/// Package's process-local, whole-`SessionSetWork` Permission participant.
///
/// API-34 `InstallPackageHelper.installPackagesLI` prepares and commits the complete request
/// list as one unit.  This surface therefore deliberately has no per-leaf `prepare` operation:
/// its one receipt covers the exact unpublished Package generation and every PackageInstaller
/// leaf in order.  It owns neither Permission state nor a second Package transaction.
#[derive(Clone)]
pub struct PackagePermissionInstallParticipant {
    request_builder: NativePermissionPackageInstallRequestBuilder,
    permission: PermissionPackageAdapter,
}

impl PackagePermissionInstallParticipant {
    /// Pairs Permission's request builder with the adapter that owns one prepared batch receipt.
    pub fn new(
        request_builder: NativePermissionPackageInstallRequestBuilder,
        permission: PermissionPackageAdapter,
    ) -> Self {
        Self {
            request_builder,
            permission,
        }
    }

    /// Converts the complete PackageInstaller session set from one unpublished Package generation
    /// and prepares one sibling Permission candidate without publishing Permission live state.
    ///
    /// The builder is invoked once for the raw batch and Permission is invoked once for the
    /// resulting batch.  The Package install authority must then use the returned projection to
    /// durably commit the same complete Package batch exactly once before calling
    /// [`PreparedPackagePermissionInstallBatch::commit`] and
    /// [`PersistedPackagePermissionInstallBatch::acknowledge`].  Dropping the receipt on any
    /// earlier failure leaves Permission unpublished.
    pub fn prepare_batch(
        &self,
        sessions: &SessionSetWork,
        mut raw_batch: PermissionPackageInstallRawBatchRequest,
    ) -> Result<PreparedPackagePermissionInstallBatch, String> {
        if raw_batch.package_generation == 0 || raw_batch.package_transaction_token == 0 {
            return Err(
                "Package Permission install batch generation/token must both be nonzero".to_owned(),
            );
        }
        // `SessionSetWork` is PackageInstaller's immutable authority for this one install.  Do
        // not trust a separately projected coverage vector: a stale or prefix projection would
        // let the Permission builder prepare a different atomic set than the one Package is
        // committing.  The raw facts remain Package-owned, but their coverage is canonicalized
        // here from the root-first SessionSet leaf order.
        let expected_package_names = session_set_expected_package_names(sessions)?;
        raw_batch.expected_package_names = expected_package_names.clone();
        let leaf_count = raw_batch.leaves.len();
        if leaf_count == 0 {
            return Err("Package Permission install batch has no leaves".to_owned());
        }
        let generation = raw_batch.package_generation;
        let transaction_token = raw_batch.package_transaction_token;
        let batch = self
            .request_builder
            .build_package_install_batch_request(raw_batch)?;
        let transaction = self
            .permission
            .prepare_package_install_settings_batch_transaction(batch)
            .map_err(|error| error.to_string())?;
        if transaction.settings_fragments().package_generation() != generation
            || transaction.settings_fragments().package_transaction_token() != transaction_token
            || transaction.package_names() != expected_package_names.as_slice()
        {
            return Err(
                "Permission prepared batch changed Package generation/token or SessionSet coverage"
                    .to_owned(),
            );
        }
        Ok(PreparedPackagePermissionInstallBatch {
            permission: self.permission.clone(),
            transaction,
            generation,
            transaction_token,
            expected_package_names,
        })
    }
}

/// Returns the exact real-package leaves of one validated `SessionSetWork` in PackageInstaller
/// order.  A synthetic multi-package root never participates in Permission state.
fn session_set_expected_package_names(sessions: &SessionSetWork) -> Result<Vec<String>, String> {
    let (root_is_multi_package, restoring_staged_session) = {
        let root = sessions
            .sessions
            .first()
            .ok_or_else(|| "Package Permission install batch has an empty SessionSet".to_owned())?;
        (root.params.multiPackage, root.params.staged)
    };
    // Reuse Package's install-boundary validation before treating a SessionSet as the authority
    // for Permission coverage.  Deriving the staged mode from its root makes a mixed staged set
    // fail closed here too.
    validate_session_set(sessions, restoring_staged_session)?;

    let mut package_names = Vec::with_capacity(sessions.sessions.len());
    for (index, session) in sessions.sessions.iter().enumerate() {
        if root_is_multi_package && index == 0 {
            continue;
        }
        let package_name = session.package_name.clone().ok_or_else(|| {
            format!(
                "Package Permission SessionSet leaf {} has no validated package name",
                session.session_id
            )
        })?;
        package_names.push(package_name);
    }
    if package_names.is_empty() {
        return Err("Package Permission SessionSet has no real package leaves".to_owned());
    }
    Ok(package_names)
}

/// Opaque prepared Permission state for one full PackageInstaller session set.
#[must_use = "Package must consume the complete batch: normal acknowledgement, or the already durable error prefix"]
pub struct PreparedPackagePermissionInstallBatch {
    permission: PermissionPackageAdapter,
    transaction: PermissionPackageInstallBatchTransaction,
    generation: u64,
    transaction_token: u64,
    expected_package_names: Vec<String>,
}

/// Validated Permission receipt after one complete durable Package Settings commit.
/// Normal acknowledgement publishes its authority and runs the persistence/effect tail.
#[must_use = "Package must publish the matching complete Package generation and acknowledge this token once"]
pub struct PersistedPackagePermissionInstallBatch {
    permission: PermissionPackageAdapter,
    transaction: PersistedPermissionPackageInstallBatchTransaction,
    generation: u64,
    transaction_token: u64,
}

/// Recoverable Permission persistence receipt retained after Package's durable batch commit.
///
/// The contained [`PermissionPackageInstallBatchPersistenceFailure`] is deliberately not
/// stringified: it owns Permission's one in-flight candidate and records the exact durable user
/// prefix.  Retrying this capability repeats only Permission's idempotent complete-user write;
/// it cannot re-enter Package's filesystem commit or publish a Package snapshot.
#[must_use = "Package durable commit succeeded; retry this Permission receipt or fail-stop for boot reconciliation"]
pub struct RecoverablePackagePermissionInstallBatch {
    permission: PermissionPackageAdapter,
    failure: PermissionPackageInstallBatchPersistenceFailure,
    generation: u64,
    transaction_token: u64,
    expected_package_names: Vec<String>,
}

/// Package's synchronous Storage participant for post-commit AppData creation.
#[derive(Clone)]
pub struct PackageStorageInstallParticipant {
    storage: Arc<dyn PackageInstallAppDataEffects>,
}

impl PackageStorageInstallParticipant {
    /// Wraps the live Storage AppData authority used by Package post-commit work.
    pub fn new(storage: Arc<dyn PackageInstallAppDataEffects>) -> Self {
        Self { storage }
    }

    /// Returns Storage's current nonzero readiness generation before Package mutates state.
    pub fn ensure_ready(&self) -> Result<u64, String> {
        self.storage
            .ensure_ready()
            .map_err(|error| error.to_string())
    }

    /// Runs every leaf while Package still holds its install lock. A later-leaf failure destroys
    /// AppData prepared for earlier leaves before returning failure to the Package transaction.
    pub fn prepare_post_commit_batch(
        &self,
        readiness_generation: u64,
        requests: &[PostCommitAppDataRequest],
    ) -> Result<Vec<PostCommitAppDataReport>, String> {
        if readiness_generation == 0 {
            return Err("Storage AppData readiness generation is zero".to_owned());
        }
        let mut completed: Vec<(&PostCommitAppDataRequest, PostCommitAppDataReport)> = Vec::new();
        for request in requests {
            let report = match self.storage.prepare_post_commit(request) {
                Ok(report) => report,
                Err(error) => {
                    cleanup_prepared_app_data(self.storage.as_ref(), &completed);
                    return Err(format!(
                        "Storage post-commit AppData failed for {:?}: {error}",
                        request.package.package_name
                    ));
                }
            };
            if report.facts_generation != readiness_generation {
                cleanup_prepared_app_data(self.storage.as_ref(), &completed);
                let _ = self.storage.destroy_prepared_app_data(
                    &request.package,
                    &report.prepared_users,
                    false,
                    false,
                );
                return Err(format!(
                    "Storage post-commit generation changed from {readiness_generation} to {}",
                    report.facts_generation
                ));
            }
            if !report.issues.is_empty() {
                cleanup_prepared_app_data(self.storage.as_ref(), &completed);
                let _ = self.storage.destroy_prepared_app_data(
                    &request.package,
                    &report.prepared_users,
                    false,
                    false,
                );
                return Err(format!(
                    "Storage post-commit AppData reported partial failure for {:?}: {:?}",
                    request.package.package_name, report.issues
                ));
            }
            completed.push((request, report));
        }
        Ok(completed.into_iter().map(|(_, report)| report).collect())
    }

    fn cleanup_batch(
        &self,
        requests: &[PostCommitAppDataRequest],
        reports: &[PostCommitAppDataReport],
    ) {
        for (request, report) in requests.iter().zip(reports).rev() {
            let _ = self.storage.destroy_prepared_app_data(
                &request.package,
                &report.prepared_users,
                false,
                false,
            );
        }
    }
}

fn cleanup_prepared_app_data(
    storage: &dyn PackageInstallAppDataEffects,
    completed: &[(&PostCommitAppDataRequest, PostCommitAppDataReport)],
) {
    for (request, report) in completed.iter().rev() {
        let _ = storage.destroy_prepared_app_data(
            &request.package,
            &report.prepared_users,
            false,
            false,
        );
    }
}

/// Package-owned lock-held sequence after the outer Settings commit and live publication.
pub struct PackageInstallPostCommitCoordinator {
    storage: PackageStorageInstallParticipant,
    native_libraries: Arc<dyn PackageInstallNativeLibraryEffects>,
}

impl PackageInstallPostCommitCoordinator {
    /// Creates Package's post-commit coordinator over the live Storage participant.
    pub fn new(
        storage: PackageStorageInstallParticipant,
        native_libraries: Arc<dyn PackageInstallNativeLibraryEffects>,
    ) -> Self {
        Self {
            storage,
            native_libraries,
        }
    }

    /// Performs Incremental HANDOFF, Storage AppData, and Incremental COMPLETE in API-34 order.
    /// The readiness token is created only after all three succeed, then passed to Package's
    /// owner-side fact builder; Integration never sees or derives mutable Package facts.
    pub fn finish<F>(
        &self,
        storage_generation: u64,
        storage_requests: &[PostCommitAppDataRequest],
        incremental: PackageIncrementalFinalization,
        incremental_final_paths: &BTreeMap<i32, String>,
        build_broadcast_inputs: F,
    ) -> Result<Vec<PackageInstallPostCommitBroadcastInput>, String>
    where
        F: FnOnce(
            PackageInstallPostCommitReadiness,
        ) -> Result<Vec<PackageInstallPostCommitBroadcastInput>, String>,
    {
        incremental.handoff(incremental_final_paths)?;
        let storage_reports = match self
            .storage
            .prepare_post_commit_batch(storage_generation, storage_requests)
        {
            Ok(reports) => reports,
            Err(error) => {
                incremental.cancel();
                return Err(error);
            }
        };
        if let Err(error) = self
            .native_libraries
            .wait_for_incremental_extraction(incremental_final_paths)
        {
            self.storage
                .cleanup_batch(storage_requests, &storage_reports);
            incremental.cancel();
            return Err(error);
        }
        if let Err(error) = incremental.complete() {
            self.storage
                .cleanup_batch(storage_requests, &storage_reports);
            return Err(error);
        }
        let readiness = PackageInstallPostCommitReadiness::new(true, true, true, true)?;
        build_broadcast_inputs(readiness)
    }
}

impl PreparedPackagePermissionInstallBatch {
    /// Returns every PackageInstaller leaf covered by this one Permission candidate, in the
    /// original session-set order.
    pub fn package_names(&self) -> &[String] {
        &self.expected_package_names
    }

    /// Permission-owned GID projection consumed by Package's `packages.list` builder. Runtime
    /// permission documents remain inaccessible to Package.
    pub fn package_list_projection(
        &self,
    ) -> &BTreeMap<String, PermissionPackageListRuntimeProjection> {
        self.transaction
            .settings_fragments()
            .package_list_projection()
    }

    /// Keeps only Permission's already-prepared authority prefix after a later
    /// Package journal failure. Permission owns validation, publication and lease
    /// retirement; no normal persistence or callback tail runs here.
    fn keep_committed_prefix(self) -> Result<(), String> {
        self.permission.keep_package_install_batch_prefix(self.transaction,
            self.generation, self.transaction_token).map_err(|error| error.to_string())
    }

    /// Validates the one same-batch receipt after Package's durable commit. This
    /// step performs no IO; normal acknowledgement publishes memory and then runs
    /// Permission's persistence/effects. Package never owns those documents.
    pub fn commit(
        self,
    ) -> Result<PersistedPackagePermissionInstallBatch, RecoverablePackagePermissionInstallBatch>
    {
        let Self {
            permission,
            transaction,
            generation,
            transaction_token,
            expected_package_names,
        } = self;
        match permission.commit_package_install_batch_permission_state(
            transaction,
            generation,
            transaction_token,
        ) {
            Ok(transaction) => Ok(PersistedPackagePermissionInstallBatch {
                permission,
                transaction,
                generation,
                transaction_token,
            }),
            Err(failure) => Err(RecoverablePackagePermissionInstallBatch {
                permission,
                failure,
                generation,
                transaction_token,
                expected_package_names,
            }),
        }
    }
}

impl RecoverablePackagePermissionInstallBatch {
    /// Returns Permission's original typed persistence-failure receipt.
    pub fn permission_failure(&self) -> &PermissionPackageInstallBatchPersistenceFailure {
        &self.failure
    }

    /// Returns the exact SessionSet package coverage retained with this recovery capability.
    pub fn package_names(&self) -> &[String] {
        &self.expected_package_names
    }

    /// Repeats Permission's complete synchronous persistence phase for the same durable Package
    /// generation.  `runtime-permissions.xml` writes are atomic per user, so this intentionally
    /// rewrites every changed user's candidate rather than trying to infer a partial suffix from
    /// the prior failure.  No Package durable commit or snapshot publication occurs here.
    pub fn retry_permission_persistence(
        self,
    ) -> Result<PersistedPackagePermissionInstallBatch, Self> {
        let Self {
            permission,
            failure,
            generation,
            transaction_token,
            expected_package_names,
        } = self;
        match permission.commit_package_install_batch_permission_state(
            failure.into_transaction(),
            generation,
            transaction_token,
        ) {
            Ok(transaction) => Ok(PersistedPackagePermissionInstallBatch {
                permission,
                transaction,
                generation,
                transaction_token,
            }),
            Err(failure) => Err(Self {
                permission,
                failure,
                generation,
                transaction_token,
                expected_package_names,
            }),
        }
    }

    /// Releases the exact Permission receipt when Package intentionally fail-stops and leaves
    /// recovery to boot reconciliation.  This is never a Package rollback capability.
    pub fn into_permission_failure(self) -> PermissionPackageInstallBatchPersistenceFailure {
        self.failure
    }
}

impl PersistedPackagePermissionInstallBatch {
    /// Publishes the complete Permission candidate only after Package published the matching
    /// complete durable generation. Permission validates the complete receipt before this one
    /// publication edge, so an error cannot expose only a prefix of the session-set leaves.
    pub fn acknowledge(self) -> Result<(), CallbackFailure> {
        self.permission
            .acknowledge_package_install_settings_batch_transaction(
                self.transaction,
                self.generation,
                self.transaction_token,
            )
            .map(|_| ())
            .map_err(|error| error.into_callback_failure())
    }
}

/// Package's final result for one real package leaf.
///
/// These facts are produced after the durable Package mutation and its Permission/Domain/AppData
/// work.  In particular, `effective_kill_app` is the final Package decision, not a replay of the
/// requested install flag.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallLeafOutcome {
    /// PackageInstaller session that produced this real package leaf.
    pub session_id: i32,
    /// Android user receiving the install, or `USER_ALL` before Backup mapping.
    pub user_id: i32,
    /// Canonical installed package name from Package's committed snapshot.
    pub package_name: String,
    /// App UID assigned by the committed Package transaction.
    pub package_uid: i32,
    /// Whether this leaf replaced an existing package and must skip restore-at-install.
    pub replacing: bool,
    /// Final Package kill decision after applying install flags and package state.
    pub effective_kill_app: bool,
}

/// Successful atomic Package transaction awaiting PackageHandler post-install dispatch.
///
/// The value is intentionally opaque to Integration.  Only this module can split it into the
/// PackageInstaller result and the token returned to Package's post-install owner.
pub struct PackageInstallTransaction {
    root_session_id: i32,
    leaves: Vec<PackageInstallLeafOutcome>,
    post_commit_broadcasts: Vec<PackageInstallPostCommitBroadcastInput>,
}

impl PackageInstallTransaction {
    /// Creates the exact successful Package result before post-install broadcast dispatch.
    pub fn new(
        root_session_id: i32,
        leaves: Vec<PackageInstallLeafOutcome>,
        post_commit_broadcasts: Vec<PackageInstallPostCommitBroadcastInput>,
    ) -> Result<Self, String> {
        if root_session_id <= 0 {
            return Err("Package install transaction has an invalid root session ID".to_owned());
        }
        if leaves.is_empty() {
            return Err("Package install transaction has no package leaves".to_owned());
        }
        if leaves.len() != post_commit_broadcasts.len() {
            return Err(
                "Package install transaction post-commit facts do not cover every leaf".to_owned(),
            );
        }
        for (leaf, broadcast) in leaves.iter().zip(&post_commit_broadcasts) {
            if leaf.session_id != broadcast.leaf.session_id
                || leaf.package_name != broadcast.leaf.package_name
                || leaf.replacing
                    != matches!(
                        broadcast.leaf.kind,
                        crate::native_package_service::install_broadcast_consumer::PackageInstallBroadcastKind::Update
                            | crate::native_package_service::install_broadcast_consumer::PackageInstallBroadcastKind::Downgrade
                            | crate::native_package_service::install_broadcast_consumer::PackageInstallBroadcastKind::SystemPackageRestore
                    )
                || leaf.effective_kill_app != broadcast.behavior.kill_app
            {
                return Err(format!(
                    "Package install transaction post-commit facts disagree for session {}",
                    leaf.session_id
                ));
            }
            if broadcast.behavior.no_kill_observer_dispatch.is_some() {
                return Err(format!(
                    "Package install transaction pre-armed no-kill dispatch for session {}",
                    leaf.session_id
                ));
            }
        }
        Ok(Self {
            root_session_id,
            leaves,
            post_commit_broadcasts,
        })
    }

    /// Returns the root PackageInstaller session completed by this atomic transaction.
    pub fn root_session_id(&self) -> i32 {
        self.root_session_id
    }

    /// Returns the committed real-package leaves in PackageInstaller transaction order.
    pub fn leaves(&self) -> &[PackageInstallLeafOutcome] {
        &self.leaves
    }

    fn set_launched_for_restore(
        &mut self,
        session_id: i32,
        did_launch: bool,
    ) -> Result<(), String> {
        let input = self
            .post_commit_broadcasts
            .iter_mut()
            .find(|input| input.leaf.session_id == session_id)
            .ok_or_else(|| {
                format!(
                    "Package restore completion references unknown install session {session_id}"
                )
            })?;
        input.behavior.launched_for_restore = did_launch;
        Ok(())
    }

    fn into_post_commit_broadcasts(
        mut self,
        registered_no_kill_session_ids: &[i32],
    ) -> Result<Vec<PackageInstallPostCommitBroadcastEvent>, String> {
        let registered = registered_no_kill_session_ids
            .iter()
            .copied()
            .collect::<BTreeSet<_>>();
        self.post_commit_broadcasts
            .iter_mut()
            .map(|input| {
                if registered.contains(&input.leaf.session_id) {
                    input.behavior.no_kill_observer_dispatch = Some(
                        PackageInstallNoKillObserverDispatch::new(input.leaf.session_id)?,
                    );
                }
                PackageInstallPostCommitBroadcastEvent::new(input.clone())
            })
            .collect()
    }
}

type PackageInstallAuthorityCompletion =
    Box<dyn FnOnce(Result<PackageInstallTransaction, (i32, String)>) + Send>;

struct PendingPackageInstall {
    session_id: i32,
    group: Arc<PendingPackageInstallGroup>,
    finishing: bool,
}

struct PendingPackageInstallGroup {
    state: Mutex<PendingPackageInstallGroupState>,
}

struct PendingPackageInstallGroupState {
    transaction: Option<PackageInstallTransaction>,
    completion: Option<PackageInstallAuthorityCompletion>,
    remaining: usize,
    launched_sessions: BTreeSet<i32>,
}

/// Package-owned in-memory `mRunningInstalls` analogue used by fresh-install Backup restore.
///
/// API 34 does not persist this table, its next token, the `InstallRequest`, or the corresponding
/// `POST_INSTALL` message. Package and Backup share the system_server lifetime, so process death
/// drops both sides of an in-flight round trip; `install_sessions.xml` is not a recovery log for
/// this state. Backup receives a positive process-local token and eventually calls
/// [`Self::finish_package_install`]. It cannot read or remove Package state, observer capabilities,
/// or broadcast facts.
#[derive(Clone)]
pub struct PackageInstallPostRestoreGate {
    package_handler: PackageInstallHandlerExecutor,
    state: Arc<Mutex<PackageInstallPostRestoreState>>,
}

/// Narrow API-34 Package callback handed to the Backup owner.
///
/// Success means the one process-local token was accepted for PackageHandler delivery. There is
/// intentionally no durable receipt/query or cross-restart replay protocol.
pub trait PackageInstallPostRestoreCompletion: Send + Sync + 'static {
    /// Returns one accepted restore token to PackageHandler with Backup's launch result.
    fn finish_package_install(&self, token: i32, did_launch: bool) -> Result<(), String>;
}

/// Whether Backup retained responsibility for one fresh-install restore round trip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageInstallBackupRestoreSubmission {
    /// Backup accepted the token and will finish it asynchronously exactly once.
    Accepted,
    /// No ready per-user Backup authority accepted the token; Package must finish it locally.
    UserNotReady,
}

/// Package's narrow process-local call into BackupManager's restore-at-install authority.
///
/// Integration supplies an adapter over the one live Backup authority. `restore_at_install`
/// returning `Accepted` transfers responsibility for the positive token to Backup; every other
/// result leaves responsibility with Package. An error must mean Backup did not retain the token.
pub trait PackageInstallBackupRestore: Send + Sync + 'static {
    /// Mirrors `IBackupManager.isUserReadyForBackup` for the mapped concrete user.
    fn is_user_ready_for_backup(&self, user_id: i32) -> Result<bool, String>;

    /// Submits `restoreAtInstallForUser` with system_server identity and no local state copy.
    fn restore_at_install(
        &self,
        user_id: i32,
        package_name: &str,
        token: i32,
    ) -> Result<PackageInstallBackupRestoreSubmission, String>;
}

struct PackageInstallPostRestoreState {
    next_token: i32,
    pending: BTreeMap<i32, PendingPackageInstall>,
}

impl PackageInstallPostRestoreState {
    fn allocate_token(&mut self, reserved: &BTreeSet<i32>) -> Result<i32, String> {
        let start = self.next_token.max(1);
        let mut token = start;
        loop {
            if !self.pending.contains_key(&token) && !reserved.contains(&token) {
                self.next_token = if token == i32::MAX { 1 } else { token + 1 };
                return Ok(token);
            }
            token = if token == i32::MAX { 1 } else { token + 1 };
            if token == start {
                return Err("Package pending-install token space is exhausted".to_owned());
            }
        }
    }
}

impl PackageInstallPostRestoreGate {
    /// Creates Package's process-local token gate on its existing serialized `PackageHandler`.
    pub fn new(package_handler: PackageInstallHandlerExecutor) -> Self {
        Self {
            package_handler,
            state: Arc::new(Mutex::new(PackageInstallPostRestoreState {
                next_token: 1,
                pending: BTreeMap::new(),
            })),
        }
    }

    /// Registers every fresh leaf from one committed atomic install before invoking Backup.
    ///
    /// The returned tokens preserve `session_ids` order. Registration failure consumes the
    /// transaction and reports the terminal PackageInstaller error through `completion`.
    fn register_pending_installs(
        &self,
        transaction: PackageInstallTransaction,
        completion: PackageInstallAuthorityCompletion,
        session_ids: &[i32],
    ) -> Result<Vec<i32>, String> {
        if session_ids.is_empty() {
            let error = "Package pending-install registration has no fresh sessions".to_owned();
            completion(Err((INSTALL_FAILED_INTERNAL_ERROR, error.clone())));
            return Err(error);
        }
        let mut state = match self.state.lock() {
            Ok(state) => state,
            Err(_) => {
                let error = "Package pending-install token lock poisoned".to_owned();
                completion(Err((INSTALL_FAILED_INTERNAL_ERROR, error.clone())));
                return Err(error);
            }
        };
        let mut tokens = Vec::with_capacity(session_ids.len());
        let mut reserved = BTreeSet::new();
        for _ in session_ids {
            match state.allocate_token(&reserved) {
                Ok(token) => {
                    reserved.insert(token);
                    tokens.push(token);
                }
                Err(error) => {
                    drop(state);
                    completion(Err((INSTALL_FAILED_INTERNAL_ERROR, error.clone())));
                    return Err(error);
                }
            }
        }
        let group = Arc::new(PendingPackageInstallGroup {
            state: Mutex::new(PendingPackageInstallGroupState {
                transaction: Some(transaction),
                completion: Some(completion),
                remaining: session_ids.len(),
                launched_sessions: BTreeSet::new(),
            }),
        });
        for (session_id, token) in session_ids.iter().copied().zip(tokens.iter().copied()) {
            state.pending.insert(
                token,
                PendingPackageInstall {
                    session_id,
                    group: Arc::clone(&group),
                    finishing: false,
                },
            );
        }
        Ok(tokens)
    }

    /// API-34 `finishPackageInstall(token, didLaunch)`: accept once in this system_server process,
    /// then consume on the existing PackageHandler before observer registration or post-install
    /// broadcast dispatch. Unknown/repeated tokens fail closed; they are not durable replay keys.
    pub fn finish_package_install(&self, token: i32, did_launch: bool) -> Result<(), String> {
        if token <= 0 {
            return Err("Package finishPackageInstall received a non-positive token".to_owned());
        }
        {
            let mut state = self
                .state
                .lock()
                .map_err(|_| "Package pending-install token lock poisoned".to_owned())?;
            let pending = state.pending.get_mut(&token).ok_or_else(|| {
                format!("Package finishPackageInstall references unknown token {token}")
            })?;
            if pending.finishing {
                return Err(format!(
                    "Package finishPackageInstall repeated token {token}"
                ));
            }
            pending.finishing = true;
        }
        let state = Arc::clone(&self.state);
        if let Err(error) = self.package_handler.execute(move || {
            let pending = state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .pending
                .remove(&token);
            if let Some(pending) = pending {
                let ready = {
                    let mut group = pending
                        .group
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if did_launch {
                        group.launched_sessions.insert(pending.session_id);
                    }
                    group.remaining = group.remaining.saturating_sub(1);
                    if group.remaining == 0 {
                        Some((
                            group.transaction.take(),
                            group.completion.take(),
                            std::mem::take(&mut group.launched_sessions),
                        ))
                    } else {
                        None
                    }
                };
                if let Some((Some(mut transaction), Some(completion), launched_sessions)) = ready {
                    for session_id in launched_sessions {
                        if let Err(error) = transaction.set_launched_for_restore(session_id, true) {
                            completion(Err((INSTALL_FAILED_INTERNAL_ERROR, error)));
                            return;
                        }
                    }
                    completion(Ok(transaction));
                }
            }
        }) {
            if let Ok(mut state) = self.state.lock() {
                if let Some(pending) = state.pending.get_mut(&token) {
                    pending.finishing = false;
                }
            }
            return Err(error);
        }
        Ok(())
    }

    fn fail_pending_group(&self, token: i32, error: String) {
        let group = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let group = state
                .pending
                .get(&token)
                .map(|pending| Arc::clone(&pending.group));
            if let Some(group) = group.as_ref() {
                state
                    .pending
                    .retain(|_, pending| !Arc::ptr_eq(&pending.group, group));
            }
            group
        };
        let Some(group) = group else { return };
        let completion = group
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .completion
            .take();
        if let Some(completion) = completion {
            completion(Err((INSTALL_FAILED_INTERNAL_ERROR, error)));
        }
    }

    /// Number of fresh-install tokens still awaiting PackageHandler consumption.
    pub fn pending_count(&self) -> Result<usize, String> {
        self.state
            .lock()
            .map(|state| state.pending.len())
            .map_err(|_| "Package pending-install token lock poisoned".to_owned())
    }
}

impl PackageInstallPostRestoreCompletion for PackageInstallPostRestoreGate {
    fn finish_package_install(&self, token: i32, did_launch: bool) -> Result<(), String> {
        PackageInstallPostRestoreGate::finish_package_install(self, token, did_launch)
    }
}

/// Write-once delivery endpoint for Package's immutable post-install broadcast events.
///
/// Integration attaches D03 once together with Package's real PackageList callback endpoint.
/// Event construction and all Package visibility/user decisions remain above this boundary.
pub struct PackageInstallPostCommitEffects {
    callbacks: Arc<dyn PackageInstallPackageCallbacks>,
    effects: Mutex<Option<Arc<dyn PackageInstallBroadcastEffects>>>,
}

impl PackageInstallPostCommitEffects {
    /// Creates the write-once effect slot with Package's authoritative callback endpoint.
    pub fn new(callbacks: Arc<dyn PackageInstallPackageCallbacks>) -> Self {
        Self {
            callbacks,
            effects: Mutex::new(None),
        }
    }

    /// Attaches the single D03 broadcast authority and its Package callback endpoint.
    pub fn attach(&self, effects: Arc<dyn PackageInstallBroadcastEffects>) -> Result<(), String> {
        let mut slot = self
            .effects
            .lock()
            .map_err(|_| "Package install post-commit effects lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err(
                "Package install post-commit effects were attached more than once".to_owned(),
            );
        }
        effects.attach_package_install_callbacks(Arc::clone(&self.callbacks))?;
        *slot = Some(effects);
        Ok(())
    }

    /// Fails until the D03 post-install broadcast authority has been attached.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.effects
            .lock()
            .map_err(|_| "Package install post-commit effects lock poisoned".to_owned())?
            .as_ref()
            .map(|_| ())
            .ok_or_else(|| "Package install post-commit effects are not attached".to_owned())
    }

    /// Delivers immutable Package post-install events to D03 in transaction order.
    pub fn dispatch(
        &self,
        events: &[PackageInstallPostCommitBroadcastEvent],
    ) -> Result<(), String> {
        let effects = self
            .effects
            .lock()
            .map_err(|_| "Package install post-commit effects lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "Package install post-commit effects are not attached".to_owned())?;
        for event in events {
            let envelope = event.broadcast_envelope()?;
            effects.send_package_install_broadcasts(&envelope)?;
        }
        Ok(())
    }
}

/// API-34's two possible default responses for an integrity-verification timeout.
///
/// The value remains Settings-owned.  Package uses it only when its own
/// `CHECK_PENDING_INTEGRITY_VERIFICATION` message fires for a still-pending request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageIntegrityVerificationResponse {
    /// Continue the ordinary APK verifier lifecycle after the integrity timeout.
    Allow,
    /// Reject the install with `INSTALL_FAILED_VERIFICATION_FAILURE`.
    Reject,
}

/// Immutable source-stamp input derived from one sealed PackageInstaller leaf.
///
/// Package has already parsed and cryptographically verified every listed APK.  The source-stamp
/// owner receives no mutable session or Package snapshot and must not retain this request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSourceStampVerificationRequest {
    /// PackageInstaller's stable root session ID for the atomic set.
    pub root_session_id: i32,
    /// Exact leaf session ID whose source stamp is being checked.
    pub session_id: i32,
    /// Runtime incarnation of the sealed leaf session.
    pub session_generation: u64,
    /// Parsed candidate package identity.
    pub package_name: String,
    /// Every verified base/split APK in Package's stable order.
    pub apk_paths: Vec<PathBuf>,
}

/// Source-stamp facts supplied by the real source-stamp authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageSourceStampVerificationResult {
    /// The APK set does not carry a source stamp.
    Absent,
    /// A source stamp exists but did not verify; no certificate hash may be manufactured.
    PresentButUnverified,
    /// A verified stamp with its exact X.509 certificate DER.
    Verified {
        /// The source-stamp certificate's verbatim DER encoding.
        certificate_der: Vec<u8>,
    },
}

/// Live source-stamp authority consumed by Package's verification handler.
///
/// Source stamps are neither PackageInstaller session state nor App Integrity rule state.  The
/// owner is injected by Integration and must perform a fresh verification for every request.
pub trait PackageSourceStampVerificationSource: Send + Sync + 'static {
    /// Fails closed until the source-stamp owner is attached and usable.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Returns source-stamp facts for exactly one already-verified APK set.
    fn verify_source_stamp(
        &self,
        request: &PackageSourceStampVerificationRequest,
    ) -> Result<PackageSourceStampVerificationResult, String>;
}

/// Package's stateless Native translation of API-34 `SourceStampVerifier`.
///
/// It creates no queue, cache, manager, or thread. Every request verifies the already frozen
/// base/split APK set in Package order through the shared APK parsing owner.
pub struct NativePackageSourceStampVerifier;

impl PackageSourceStampVerificationSource for NativePackageSourceStampVerifier {
    fn ensure_ready(&self) -> Result<(), String> {
        Ok(())
    }

    fn verify_source_stamp(
        &self,
        request: &PackageSourceStampVerificationRequest,
    ) -> Result<PackageSourceStampVerificationResult, String> {
        if request.apk_paths.is_empty() {
            return Err(format!(
                "Package source-stamp request for {:?} has no APK paths",
                request.package_name
            ));
        }
        Ok(match verify_apk_source_stamp(&request.apk_paths) {
            SourceStampVerification::Absent => PackageSourceStampVerificationResult::Absent,
            SourceStampVerification::PresentButUnverified => {
                PackageSourceStampVerificationResult::PresentButUnverified
            }
            SourceStampVerification::Verified {
                certificate_der, ..
            } => PackageSourceStampVerificationResult::Verified {
                certificate_der: certificate_der.into_vec(),
            },
        })
    }
}

/// Package-owned live projection consumed by the separate App Integrity owner.
///
/// Every call re-enters Package's one snapshot authority. The adapter stores no package, UID,
/// signing, visibility, or generation state and creates no worker or Binder surface.
pub struct NativePackageAppIntegrityEffects {
    snapshot: PackageSnapshotAuthority,
}

impl NativePackageAppIntegrityEffects {
    /// Binds App Integrity to the exact Package authority used by ordinary install verification.
    pub fn new(snapshot: PackageSnapshotAuthority) -> Self {
        Self { snapshot }
    }
}

impl AppIntegrityPackageEffects for NativePackageAppIntegrityEffects {
    fn packages_for_uid(&self, uid: i32) -> Result<Vec<String>, String> {
        let calling_uid = i32::try_from(ThreadState::get_calling_uid()).map_err(|_| {
            "App Integrity Binder caller UID exceeds Android's signed range".to_owned()
        })?;
        self.snapshot
            .app_integrity_packages_for_uid(uid, calling_uid)
    }

    fn is_system_app(&self, package_name: &str) -> Result<bool, String> {
        self.snapshot.app_integrity_is_system_app(package_name)
    }

    fn installer_certificate_hashes(
        &self,
        package_name: &str,
    ) -> Result<Option<Vec<String>>, String> {
        self.snapshot
            .app_integrity_installer_certificate_hashes(package_name)
    }
}

/// Live Settings authority used by Package's integrity-verification lifecycle.
///
/// Package does not cache the global timeout or default response; the source is queried while
/// the matching `PackageHandler` message is processed.
pub trait PackageIntegrityVerificationSettingsSource: Send + Sync + 'static {
    /// Fails closed until Settings recovery and its live read endpoint are ready.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Raw `Settings.Global.APP_INTEGRITY_VERIFICATION_TIMEOUT` milliseconds.
    fn integrity_verification_timeout_millis(&self) -> Result<i64, String>;

    /// API-34 `PackageHandler.getDefaultIntegrityVerificationResponse()` fact.
    fn default_integrity_verification_response(
        &self,
    ) -> Result<PackageIntegrityVerificationResponse, String>;
}

/// Immutable Package-owned input to the ordinary APK verifier lifecycle.
///
/// It intentionally contains only the facts that API-34 `VerifyingSession` forwards to its
/// verifier side.  Package never stores this object after dispatch and the verifier cannot obtain
/// a mutable PackageInstaller session from it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageApkVerifierRequest {
    /// Package's pending-verification ID.
    pub verification_id: i32,
    /// Root session ID of the atomic PackageInstaller set.
    pub root_session_id: i32,
    /// Exact leaf session ID.
    pub session_id: i32,
    /// Runtime generation of the sealed leaf session.
    pub session_generation: u64,
    /// Requested install user from the sealed session.
    pub user_id: i32,
    /// Candidate package identity parsed by Package.
    pub package_name: String,
    /// Candidate long version code parsed by Package.
    pub version_code: i64,
    /// Candidate manifest debuggable bit consumed by ADB verification-disable policy.
    pub debuggable: bool,
    /// Candidate SDK-library declaration which adds the system_server sufficient verifier.
    pub sdk_library: bool,
    /// Valid manifest sufficient-verifier declarations in base-APK order.
    pub sufficient_verifier_declarations: Vec<ManifestPackageVerifier>,
    /// Every verified base/split APK path in Package's stable base-first order.
    pub apk_paths: Vec<PathBuf>,
    /// Base APK's verified API-34 signing-scheme version. V4 remains an Incremental/idsig fact
    /// and is selected only from the matching PackageInstaller/Incremental signature capability.
    pub apk_signature_scheme_version: i32,
    /// API-34 `EXTRA_VERIFICATION_ROOT_HASH` spelling for Incremental APKs, or absent otherwise.
    pub verification_root_hash: Option<String>,
    /// Storage's exact directory stage identity.
    pub stage_path: PathBuf,
    /// Sealed PackageInstaller install flags.
    pub install_flags: i32,
    /// Whether PackageInstaller displayed install confirmation before this verification.
    pub user_action_required: bool,
    /// Whether this is the pre-reboot portion of a staged install.
    pub staged: bool,
    /// Sealed data-loader type.
    pub data_loader_type: i32,
    /// `InstallSource.initiatingPackageName` equivalent.
    pub initiating_package: Option<String>,
    /// Installer package visible to ordinary verifier policy, when present.
    pub installer_package: Option<String>,
    /// Session installer UID.
    pub installer_uid: i32,
    /// Original installer UID retained by PackageInstaller.
    pub original_installer_uid: i32,
    /// Originating UID from the sealed install parameters.
    pub originating_uid: i32,
    /// Originating URI from the sealed install parameters.
    pub originating_uri: Option<String>,
    /// Referrer URI from the sealed install parameters.
    pub referrer_uri: Option<String>,
    /// Generation of the one live Package snapshot used for current-package facts.
    pub package_snapshot_generation: u64,
}

/// One ordinary verifier decision for a pending Package verification ID.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageApkVerificationDecision {
    /// Ordinary required/sufficient verifier state permits the candidate to continue.
    Allow,
    /// Ordinary verifier state rejects the candidate with its authoritative diagnostic.
    Reject {
        /// Error returned by the ordinary verifier lifecycle.
        message: String,
    },
}

/// Ordered completion element from the ordinary APK verifier lifecycle.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageApkVerificationResult {
    /// Package's pending-verification ID.
    pub verification_id: i32,
    /// Final ordinary verifier decision for this ID.
    pub decision: PackageApkVerificationDecision,
}

/// Existing normal APK verifier lifecycle injected into the Package owner.
///
/// The implementation owns required/sufficient verifier identity, broadcasts, ordinary verifier
/// timeout and response policy.  Package owns only the shared pending-ID map and waits for this
/// ordered completion together with App Integrity's result.
pub trait PackageApkVerifierLifecycleSource: Send + Sync + 'static {
    /// Fails closed until the real ordinary verifier lifecycle is attached.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Starts every ordinary verifier request in leaf order and completes exactly once with the
    /// same IDs in the same order.  Queue rejection returns an error and invokes no completion.
    fn verify_apk_batch(
        &self,
        requests: Vec<PackageApkVerifierRequest>,
        completion: Box<dyn FnOnce(Vec<PackageApkVerificationResult>) + Send>,
    ) -> Result<(), String>;
}

/// All independently owned live inputs necessary for Package's verification authority.
///
/// There are deliberately no optional/default endpoints.  Integration must pass real owner
/// adapters before PackageInstaller commits any session; missing sources reject the operation.
pub struct PackageIntegrityVerificationDependencies {
    /// App Integrity's one live request/evaluation endpoint.
    pub app_integrity: Arc<dyn PackageInstallerAppIntegrityVerificationSource>,
    /// The source-stamp verifier for already-parsed/signed APKs.
    pub source_stamp: Arc<dyn PackageSourceStampVerificationSource>,
    /// Live Settings timeout/default-response authority.
    pub settings: Arc<dyn PackageIntegrityVerificationSettingsSource>,
    /// Existing ordinary APK verifier lifecycle.
    pub apk_verifier: Arc<dyn PackageApkVerifierLifecycleSource>,
}

/// PackageManager's sole API-34 integrity and APK verification authority.
///
/// This object owns the `mPendingVerificationToken` equivalent and the pending-verification map.
/// It binds its typed events to the existing PackageHandler handed out by the same unpublished
/// Package owner as the install authority, so it creates neither a session graph nor another
/// Looper.  The retained state contains only pending IDs and final results; sealed
/// `SessionSetWork` is discarded as soon as request dispatch returns.
#[derive(Clone)]
pub struct PackageIntegrityVerificationAuthority {
    runtime: Arc<PackageIntegrityVerificationRuntime>,
}

impl PackageIntegrityVerificationAuthority {
    /// Binds Package's one verification-ID namespace to its existing `PackageHandler`.
    ///
    /// Construction deliberately performs no readiness probe: API-34 composition creates PMS and
    /// its handler before every verifier/service has published.  `ensure_ready` and every commit
    /// path probe the injected live sources and fail closed until the complete chain is attached.
    pub fn new(
        handoff: PackageIntegrityVerificationHandoff,
        dependencies: PackageIntegrityVerificationDependencies,
    ) -> Self {
        let runtime = Arc::new(PackageIntegrityVerificationRuntime {
            snapshot_authority: handoff.snapshot_authority(),
            dependencies,
            handler: Mutex::new(None),
            state: Mutex::new(PackageIntegrityVerificationState {
                next_verification_id: 1,
                pending: BTreeMap::new(),
                batches: BTreeMap::new(),
            }),
        });
        let dispatcher: Arc<dyn TypedEventDispatcher<PackageIntegrityVerificationEvent>> =
            Arc::new(PackageIntegrityVerificationDispatcher {
                runtime: Arc::downgrade(&runtime),
            });
        let handler = handoff.package_handler().typed(dispatcher);
        *runtime
            .handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(handler);
        Self { runtime }
    }

    /// Confirms that every real verification owner has attached before PackageInstaller commit.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.runtime.ensure_ready()
    }

    /// Returns this exact pending-verification authority for PackageInstaller's production slot.
    ///
    /// [`compose_package_installer_package_effects`] consumes this authority's handoff and uses
    /// this coercion for PackageInstaller's split production verification slot. The legacy
    /// [`PackageOwningInstallerEffects::new`] compatibility decorator must receive the same Arc
    /// if it is used instead; constructing another authority is impossible after the one-shot
    /// Package handoff has been consumed.
    pub fn as_package_installer_verification_source(
        self: &Arc<Self>,
    ) -> Arc<dyn PackageInstallerVerificationEffectsSource> {
        let authority: Arc<PackageIntegrityVerificationAuthority> = Arc::clone(self);
        let source: Arc<dyn PackageInstallerVerificationEffectsSource> = authority;
        source
    }

    /// Returns the exact API-34 `PackageManagerInternal.setIntegrityVerificationResult` target
    /// for App Integrity's late process-local attachment.
    pub fn as_app_integrity_completion_source(
        self: &Arc<Self>,
    ) -> Arc<dyn crate::native_app_integrity::AppIntegrityPackageInstallerEffects> {
        let authority: Arc<PackageIntegrityVerificationAuthority> = Arc::clone(self);
        authority
    }
}

impl PackageInstallerVerificationEffectsSource for PackageIntegrityVerificationAuthority {
    fn ensure_ready(&self) -> Result<(), String> {
        self.runtime.ensure_ready()
    }

    fn verify_session(
        &self,
        sessions: SessionSetWork,
        completion: Box<dyn FnOnce(Result<(), (i32, String)>) + Send>,
    ) -> Result<(), String> {
        self.runtime.ensure_ready()?;
        self.runtime
            .handler()?
            .send(
                PackageIntegrityVerificationEvent::Start {
                    sessions,
                    completion,
                },
                MessageOptions::default(),
            )
            .map_err(|error| format!("PackageHandler rejected verification start: {error}"))
    }
}

impl crate::native_app_integrity::AppIntegrityPackageInstallerEffects
    for PackageIntegrityVerificationAuthority
{
    fn set_integrity_verification_result(&self, verification_id: i32, result_code: i32) {
        let event = PackageIntegrityVerificationEvent::AppIntegritySingleResult {
            verification_id,
            result_code,
        };
        if let Err(error) = self.runtime.handler().and_then(|handler| {
            handler
                .send(event, MessageOptions::default())
                .map_err(|error| error.to_string())
        }) {
            // API-34's LocalServices callback is void. Queue failure cannot become an allow; the
            // retained Package timeout remains authoritative and rejects the pending install.
            log::error!(
                "PackageHandler rejected App Integrity result for verification {verification_id}: {error}"
            );
        }
    }
}

type PackageIntegrityVerificationCompletion = Box<dyn FnOnce(Result<(), (i32, String)>) + Send>;

struct PackageIntegrityVerificationRuntime {
    snapshot_authority: PackageSnapshotAuthority,
    dependencies: PackageIntegrityVerificationDependencies,
    handler: Mutex<Option<TypedHandler<PackageIntegrityVerificationEvent>>>,
    state: Mutex<PackageIntegrityVerificationState>,
}

struct PackageIntegrityVerificationState {
    next_verification_id: i32,
    pending: BTreeMap<i32, PendingPackageVerification>,
    batches: BTreeMap<i32, PendingPackageVerificationBatch>,
}

struct PendingPackageVerification {
    root_session_id: i32,
    package_name: String,
    integrity: PendingIntegrityVerification,
    ordinary: PendingOrdinaryVerification,
}

struct PendingPackageVerificationBatch {
    verification_ids: Vec<i32>,
    completion: Option<PackageIntegrityVerificationCompletion>,
    first_failure: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PendingIntegrityVerification {
    Pending,
    Allow,
    Reject,
    TimedOutAllow,
    TimedOutReject,
}

impl PendingIntegrityVerification {
    fn complete(self) -> bool {
        !matches!(self, Self::Pending)
    }

    fn timed_out(self) -> bool {
        matches!(self, Self::TimedOutAllow | Self::TimedOutReject)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PendingOrdinaryVerification {
    Pending,
    Allow,
    Reject,
}

impl PendingOrdinaryVerification {
    fn complete(self) -> bool {
        !matches!(self, Self::Pending)
    }
}

enum PackageIntegrityVerificationEvent {
    Start {
        sessions: SessionSetWork,
        completion: PackageIntegrityVerificationCompletion,
    },
    AppIntegrityResults {
        root_session_id: i32,
        results: Vec<NativeIntegrityVerificationResult>,
    },
    AppIntegritySingleResult {
        verification_id: i32,
        result_code: i32,
    },
    OrdinaryVerifierResults {
        root_session_id: i32,
        results: Vec<PackageApkVerificationResult>,
    },
    IntegrityTimeout {
        verification_id: i32,
    },
}

struct PackageIntegrityVerificationDispatcher {
    runtime: std::sync::Weak<PackageIntegrityVerificationRuntime>,
}

impl TypedEventDispatcher<PackageIntegrityVerificationEvent>
    for PackageIntegrityVerificationDispatcher
{
    fn dispatch(&self, event: PackageIntegrityVerificationEvent) {
        let Some(runtime) = self.runtime.upgrade() else {
            return;
        };
        match event {
            PackageIntegrityVerificationEvent::Start {
                sessions,
                completion,
            } => runtime.start(sessions, completion),
            PackageIntegrityVerificationEvent::AppIntegrityResults {
                root_session_id,
                results,
            } => runtime.on_app_integrity_results(root_session_id, results),
            PackageIntegrityVerificationEvent::AppIntegritySingleResult {
                verification_id,
                result_code,
            } => runtime.on_app_integrity_single_result(verification_id, result_code),
            PackageIntegrityVerificationEvent::OrdinaryVerifierResults {
                root_session_id,
                results,
            } => runtime.on_ordinary_verifier_results(root_session_id, results),
            PackageIntegrityVerificationEvent::IntegrityTimeout { verification_id } => {
                runtime.on_integrity_timeout(verification_id)
            }
        }
    }
}

#[derive(Clone, Copy)]
struct PackageIntegrityVerificationPolicy {
    integrity_enabled: bool,
    timeout_millis: u64,
}

struct ParsedVerificationCandidate {
    session_id: i32,
    session_generation: u64,
    user_id: i32,
    package_name: String,
    version_code: i64,
    stage_path: PathBuf,
    install_flags: i32,
    user_action_required: bool,
    staged: bool,
    data_loader_type: i32,
    initiating_package: Option<String>,
    installer_package: Option<String>,
    installer_uid: i32,
    original_installer_uid: i32,
    originating_uid: i32,
    originating_uri: Option<String>,
    referrer_uri: Option<String>,
    manifest: PackageManifest,
    signing: VerifiedPackageSigning,
    apk_signature_scheme_version: i32,
    verification_root_hash: Option<String>,
}

impl PackageIntegrityVerificationRuntime {
    fn handler(&self) -> Result<TypedHandler<PackageIntegrityVerificationEvent>, String> {
        self.handler
            .lock()
            .map_err(|_| "Package integrity-verification handler lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "Package integrity-verification handler is not attached".to_owned())
    }

    fn ensure_ready(&self) -> Result<(), String> {
        self.verification_policy()?;
        self.dependencies.apk_verifier.ensure_ready()
    }

    fn verification_policy(&self) -> Result<PackageIntegrityVerificationPolicy, String> {
        self.dependencies.settings.ensure_ready()?;
        // API-34's `VerifyingSession.isIntegrityVerificationEnabled()` returns the fixed
        // `DEFAULT_INTEGRITY_VERIFY_ENABLE == true`; it is not a Settings or host policy knob.
        self.dependencies.app_integrity.ensure_ready()?;
        self.dependencies.source_stamp.ensure_ready()?;
        let timeout_millis = self
            .dependencies
            .settings
            .integrity_verification_timeout_millis()?
            .max(DEFAULT_INTEGRITY_VERIFICATION_TIMEOUT_MILLIS) as u64;
        Ok(PackageIntegrityVerificationPolicy {
            integrity_enabled: true,
            timeout_millis,
        })
    }

    fn start(&self, sessions: SessionSetWork, completion: PackageIntegrityVerificationCompletion) {
        let mut completion = Some(completion);
        let result = self.start_inner(sessions, &mut completion);
        if let Err(error) = result {
            if let Some(completion) = completion.take() {
                completion(Err((INSTALL_FAILED_VERIFICATION_FAILURE, error)));
            }
        }
    }

    fn start_inner(
        &self,
        sessions: SessionSetWork,
        completion: &mut Option<PackageIntegrityVerificationCompletion>,
    ) -> Result<(), String> {
        let policy = self.verification_policy()?;
        self.dependencies.apk_verifier.ensure_ready()?;
        let leaves = verification_leaves(&sessions)?;
        let candidates = leaves
            .into_iter()
            .filter(|session| session.params.installFlags & INSTALL_APEX == 0)
            .map(parse_verification_candidate)
            .collect::<Result<Vec<_>, _>>()?;

        // `VerifyingSession.handleStartVerify` intentionally skips APK verifier and integrity
        // work for an all-APEX operation.  PackageInstaller retains staged/APEX completion.
        if candidates.is_empty() {
            let completion = completion
                .take()
                .ok_or_else(|| "Package verification completion was already consumed".to_owned())?;
            completion(Ok(()));
            return Ok(());
        }

        let package_names = candidates
            .iter()
            .map(|candidate| candidate.package_name.clone())
            .collect::<Vec<_>>();
        let current_facts = self
            .snapshot_authority
            .integrity_current_package_facts(&package_names)?;
        let verification_ids = self.reserve_verification_ids(candidates.len())?;

        let mut integrity_requests = Vec::with_capacity(candidates.len());
        let mut ordinary_requests = Vec::with_capacity(candidates.len());
        for (candidate, verification_id) in candidates.iter().zip(verification_ids.iter().copied())
        {
            let preinstalled = current_facts.is_preinstalled(&candidate.package_name)?;
            if policy.integrity_enabled {
                let source_stamp = self.dependencies.source_stamp.verify_source_stamp(
                    &PackageSourceStampVerificationRequest {
                        root_session_id: sessions.root_session_id,
                        session_id: candidate.session_id,
                        session_generation: candidate.session_generation,
                        package_name: candidate.package_name.clone(),
                        apk_paths: candidate.signing.apk_paths().to_vec(),
                    },
                )?;
                let (source_stamp_present, source_stamp_verified, source_stamp_certificate_hash) =
                    source_stamp_facts(source_stamp)?;
                let (app_certificate_hashes, app_certificate_lineage_hashes) =
                    signing_hashes(&candidate.signing)?;
                let allowed_installers = match candidate
                    .manifest
                    .application_meta_data
                    .get("allowed-installers")
                {
                    Some(ManifestMetaDataValue::String(value)) => Some(value.clone()),
                    _ => None,
                };
                integrity_requests.push(NativeIntegrityInstallRequest {
                    verificationId: verification_id,
                    packageName: candidate.package_name.clone(),
                    initiatingPackageName: candidate.initiating_package.clone(),
                    installerUid: candidate.installer_uid,
                    originatingUid: candidate.originating_uid,
                    integrityInputValid: true,
                    packageMetadataAvailable: true,
                    versionCode: candidate.version_code,
                    preInstalled: preinstalled,
                    appCertificateHashes: app_certificate_hashes,
                    appCertificateLineageHashes: app_certificate_lineage_hashes,
                    allowedInstallers: allowed_installers,
                    sourceStampPresent: source_stamp_present,
                    sourceStampVerified: source_stamp_verified,
                    sourceStampCertificateHash: source_stamp_certificate_hash,
                });
            }
            ordinary_requests.push(PackageApkVerifierRequest {
                verification_id,
                root_session_id: sessions.root_session_id,
                session_id: candidate.session_id,
                session_generation: candidate.session_generation,
                user_id: candidate.user_id,
                package_name: candidate.package_name.clone(),
                version_code: candidate.version_code,
                debuggable: candidate.manifest.debuggable,
                sdk_library: candidate.manifest.sdk_library_name.is_some(),
                sufficient_verifier_declarations: candidate.manifest.package_verifiers.clone(),
                apk_paths: candidate.signing.apk_paths().to_vec(),
                apk_signature_scheme_version: candidate.apk_signature_scheme_version,
                verification_root_hash: candidate.verification_root_hash.clone(),
                stage_path: candidate.stage_path.clone(),
                install_flags: candidate.install_flags,
                user_action_required: candidate.user_action_required,
                staged: candidate.staged,
                data_loader_type: candidate.data_loader_type,
                initiating_package: candidate.initiating_package.clone(),
                installer_package: candidate.installer_package.clone(),
                installer_uid: candidate.installer_uid,
                original_installer_uid: candidate.original_installer_uid,
                originating_uid: candidate.originating_uid,
                originating_uri: candidate.originating_uri.clone(),
                referrer_uri: candidate.referrer_uri.clone(),
                package_snapshot_generation: current_facts.generation(),
            });
        }

        self.insert_pending_batch(
            sessions.root_session_id,
            &package_names,
            &verification_ids,
            policy.integrity_enabled,
            completion,
        )?;

        if policy.integrity_enabled {
            let handler = match self.handler() {
                Ok(handler) => handler,
                Err(error) => {
                    self.fail_batch(sessions.root_session_id, error);
                    return Ok(());
                }
            };
            let callback_handler = handler.clone();
            let root_session_id = sessions.root_session_id;
            let completion = Box::new(move |results| {
                if let Err(error) = callback_handler.send(
                    PackageIntegrityVerificationEvent::AppIntegrityResults {
                        root_session_id,
                        results,
                    },
                    MessageOptions::default(),
                ) {
                    log::warn!(
                        "PackageHandler rejected App Integrity completion for root {}: {}",
                        root_session_id,
                        error
                    );
                }
            });
            if let Err(error) = self
                .dependencies
                .app_integrity
                .verify_install_batch(integrity_requests, completion)
            {
                self.fail_batch(
                    sessions.root_session_id,
                    format!("App Integrity verification dispatch failed: {error}"),
                );
                return Ok(());
            }
            for verification_id in &verification_ids {
                if let Err(error) = handler.send_delayed(
                    PackageIntegrityVerificationEvent::IntegrityTimeout {
                        verification_id: *verification_id,
                    },
                    policy.timeout_millis,
                    MessageOptions {
                        what: CHECK_PENDING_INTEGRITY_VERIFICATION,
                        object_equality_key: Some(*verification_id as u64),
                        ..MessageOptions::default()
                    },
                ) {
                    self.fail_batch(
                        sessions.root_session_id,
                        format!(
                            "PackageHandler rejected integrity timeout for verification {}: {}",
                            verification_id, error
                        ),
                    );
                    return Ok(());
                }
            }
        }

        let callback_handler = match self.handler() {
            Ok(handler) => handler,
            Err(error) => {
                self.fail_batch(sessions.root_session_id, error);
                return Ok(());
            }
        };
        let root_session_id = sessions.root_session_id;
        let completion = Box::new(move |results| {
            if let Err(error) = callback_handler.send(
                PackageIntegrityVerificationEvent::OrdinaryVerifierResults {
                    root_session_id,
                    results,
                },
                MessageOptions::default(),
            ) {
                log::warn!(
                    "PackageHandler rejected ordinary verifier completion for root {}: {}",
                    root_session_id,
                    error
                );
            }
        });
        if let Err(error) = self
            .dependencies
            .apk_verifier
            .verify_apk_batch(ordinary_requests, completion)
        {
            self.fail_batch(
                sessions.root_session_id,
                format!("ordinary APK verification dispatch failed: {error}"),
            );
        }
        Ok(())
    }

    fn reserve_verification_ids(&self, count: usize) -> Result<Vec<i32>, String> {
        if count == 0 {
            return Err("Package verification cannot reserve an empty ID set".to_owned());
        }
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Package pending-verification lock poisoned".to_owned())?;
        let first = state.next_verification_id;
        if first <= 0 {
            return Err("Package pending-verification ID namespace is invalid".to_owned());
        }
        let count = i32::try_from(count)
            .map_err(|_| "Package verification batch exceeds ID namespace".to_owned())?;
        let next = first
            .checked_add(count)
            .ok_or_else(|| "Package pending-verification ID namespace exhausted".to_owned())?;
        state.next_verification_id = next;
        Ok((first..next).collect())
    }

    fn insert_pending_batch(
        &self,
        root_session_id: i32,
        package_names: &[String],
        verification_ids: &[i32],
        integrity_enabled: bool,
        completion: &mut Option<PackageIntegrityVerificationCompletion>,
    ) -> Result<(), String> {
        if package_names.len() != verification_ids.len() || package_names.is_empty() {
            return Err("Package verification batch has inconsistent pending inputs".to_owned());
        }
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Package pending-verification lock poisoned".to_owned())?;
        if state.batches.contains_key(&root_session_id) {
            return Err(format!(
                "Package verification root session {root_session_id} is already pending"
            ));
        }
        let mut seen = BTreeSet::new();
        for verification_id in verification_ids {
            if *verification_id <= 0
                || !seen.insert(*verification_id)
                || state.pending.contains_key(verification_id)
            {
                return Err("Package verification allocated a duplicate pending ID".to_owned());
            }
        }
        let completion = completion
            .take()
            .ok_or_else(|| "Package verification completion was already consumed".to_owned())?;
        for (package_name, verification_id) in package_names.iter().zip(verification_ids) {
            state.pending.insert(
                *verification_id,
                PendingPackageVerification {
                    root_session_id,
                    package_name: package_name.clone(),
                    integrity: if integrity_enabled {
                        PendingIntegrityVerification::Pending
                    } else {
                        PendingIntegrityVerification::Allow
                    },
                    ordinary: PendingOrdinaryVerification::Pending,
                },
            );
        }
        state.batches.insert(
            root_session_id,
            PendingPackageVerificationBatch {
                verification_ids: verification_ids.to_vec(),
                completion: Some(completion),
                first_failure: None,
            },
        );
        Ok(())
    }

    fn on_app_integrity_results(
        &self,
        root_session_id: i32,
        results: Vec<NativeIntegrityVerificationResult>,
    ) {
        let expected = match self.expected_ids(root_session_id) {
            Some(expected) => expected,
            None => return,
        };
        if expected.len() != results.len()
            || !expected
                .iter()
                .zip(results.iter())
                .all(|(expected, result)| *expected == result.verificationId)
        {
            self.fail_batch(
                root_session_id,
                "App Integrity returned an unordered or incomplete verification result batch"
                    .to_owned(),
            );
            return;
        }
        if results.iter().any(|result| {
            result.resultCode != INTEGRITY_VERIFICATION_ALLOW
                && result.resultCode != INTEGRITY_VERIFICATION_REJECT
        }) {
            self.fail_batch(
                root_session_id,
                "App Integrity returned an invalid verification result code".to_owned(),
            );
            return;
        }

        let mut completed_ids = Vec::new();
        let mut duplicate = None;
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for result in &results {
                let failure = {
                    let Some(pending) = state.pending.get_mut(&result.verificationId) else {
                        duplicate =
                            Some("App Integrity completed an unknown verification ID".to_owned());
                        break;
                    };
                    if pending.root_session_id != root_session_id {
                        duplicate = Some(
                            "App Integrity completed a verification ID for another root".to_owned(),
                        );
                        break;
                    }
                    if pending.integrity.timed_out() {
                        // A `CHECK_PENDING_INTEGRITY_VERIFICATION` decision is terminal for this
                        // ID. A late receiver result must not reopen a default response.
                        continue;
                    }
                    if pending.integrity != PendingIntegrityVerification::Pending {
                        duplicate = Some(
                            "App Integrity completed a verification ID more than once".to_owned(),
                        );
                        break;
                    }
                    if result.resultCode == INTEGRITY_VERIFICATION_ALLOW {
                        pending.integrity = PendingIntegrityVerification::Allow;
                        None
                    } else {
                        let message = format!(
                            "Integrity verification failed for package {}",
                            pending.package_name
                        );
                        pending.integrity = PendingIntegrityVerification::Reject;
                        Some(message)
                    }
                };
                if let Some(message) = failure {
                    record_batch_failure(&mut state, root_session_id, message);
                }
                completed_ids.push(result.verificationId);
            }
        }
        if let Some(error) = duplicate {
            self.fail_batch(root_session_id, error);
            return;
        }
        for verification_id in completed_ids {
            self.cancel_integrity_timeout(verification_id);
        }
        self.complete_if_ready(root_session_id);
    }

    fn on_ordinary_verifier_results(
        &self,
        root_session_id: i32,
        results: Vec<PackageApkVerificationResult>,
    ) {
        let expected = match self.expected_ids(root_session_id) {
            Some(expected) => expected,
            None => return,
        };
        if expected.len() != results.len()
            || !expected
                .iter()
                .zip(results.iter())
                .all(|(expected, result)| *expected == result.verification_id)
        {
            self.fail_batch(
                root_session_id,
                "ordinary APK verifier returned an unordered or incomplete result batch".to_owned(),
            );
            return;
        }
        let mut duplicate = None;
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for result in results {
                let failure = {
                    let Some(pending) = state.pending.get_mut(&result.verification_id) else {
                        duplicate =
                            Some("ordinary verifier completed an unknown verification ID".to_owned());
                        break;
                    };
                    if pending.root_session_id != root_session_id {
                        duplicate = Some(
                            "ordinary verifier completed a verification ID for another root"
                                .to_owned(),
                        );
                        break;
                    }
                    if pending.ordinary != PendingOrdinaryVerification::Pending {
                        duplicate = Some(
                            "ordinary verifier completed a verification ID more than once"
                                .to_owned(),
                        );
                        break;
                    }
                    match result.decision {
                        PackageApkVerificationDecision::Allow => {
                            pending.ordinary = PendingOrdinaryVerification::Allow;
                            None
                        }
                        PackageApkVerificationDecision::Reject { message } => {
                            pending.ordinary = PendingOrdinaryVerification::Reject;
                            Some(message)
                        }
                    }
                };
                if let Some(message) = failure {
                    record_batch_failure(&mut state, root_session_id, message);
                }
            }
        }
        if let Some(error) = duplicate {
            self.fail_batch(root_session_id, error);
            return;
        }
        self.complete_if_ready(root_session_id);
    }

    fn on_app_integrity_single_result(&self, verification_id: i32, result_code: i32) {
        let root_session_id = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(pending) = state.pending.get_mut(&verification_id) else {
                log::warn!(
                    "App Integrity completed unknown Package verification {verification_id}"
                );
                return;
            };
            if pending.integrity != PendingIntegrityVerification::Pending {
                log::warn!(
                    "App Integrity completed Package verification {verification_id} more than once"
                );
                return;
            }
            pending.integrity = if result_code == INTEGRITY_VERIFICATION_ALLOW {
                PendingIntegrityVerification::Allow
            } else {
                PendingIntegrityVerification::Reject
            };
            let root_session_id = pending.root_session_id;
            if result_code != INTEGRITY_VERIFICATION_ALLOW {
                let package_name = pending.package_name.clone();
                record_batch_failure(
                    &mut state,
                    root_session_id,
                    format!("Integrity verification failed for package {package_name}"),
                );
            }
            root_session_id
        };
        self.cancel_integrity_timeout(verification_id);
        self.complete_if_ready(root_session_id);
    }

    fn on_integrity_timeout(&self, verification_id: i32) {
        let (root_session_id, package_name) = {
            let state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(pending) = state.pending.get(&verification_id) else {
                return;
            };
            if pending.integrity != PendingIntegrityVerification::Pending {
                return;
            }
            (pending.root_session_id, pending.package_name.clone())
        };
        let response = match self
            .dependencies
            .settings
            .default_integrity_verification_response()
        {
            Ok(response) => response,
            Err(error) => {
                self.fail_batch(
                    root_session_id,
                    format!("Settings could not supply the integrity timeout response: {error}"),
                );
                return;
            }
        };
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let failure = {
                let Some(pending) = state.pending.get_mut(&verification_id) else {
                    return;
                };
                if pending.integrity != PendingIntegrityVerification::Pending {
                    return;
                }
                match response {
                    PackageIntegrityVerificationResponse::Allow => {
                        pending.integrity = PendingIntegrityVerification::TimedOutAllow;
                        None
                    }
                    PackageIntegrityVerificationResponse::Reject => {
                        pending.integrity = PendingIntegrityVerification::TimedOutReject;
                        Some(format!(
                            "Integrity verification timed out for package {package_name}"
                        ))
                    }
                }
            };
            if let Some(message) = failure {
                record_batch_failure(&mut state, root_session_id, message);
            }
        }
        self.complete_if_ready(root_session_id);
    }

    fn expected_ids(&self, root_session_id: i32) -> Option<Vec<i32>> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .batches
            .get(&root_session_id)
            .map(|batch| batch.verification_ids.clone())
    }

    fn complete_if_ready(&self, root_session_id: i32) {
        let completed = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(verification_ids) = state
                .batches
                .get(&root_session_id)
                .map(|batch| batch.verification_ids.clone())
            else {
                return;
            };
            let ready = verification_ids.iter().all(|verification_id| {
                state
                    .pending
                    .get(verification_id)
                    .map(|pending| pending.integrity.complete() && pending.ordinary.complete())
                    .unwrap_or(false)
            });
            if !ready {
                return;
            }
            let batch = state
                .batches
                .remove(&root_session_id)
                .expect("pending verification batch disappeared while locked");
            for verification_id in &batch.verification_ids {
                state.pending.remove(verification_id);
            }
            (
                batch.verification_ids,
                batch.first_failure,
                batch.completion,
            )
        };
        for verification_id in &completed.0 {
            self.cancel_integrity_timeout(*verification_id);
        }
        if let Some(completion) = completed.2 {
            match completed.1 {
                Some(message) => completion(Err((INSTALL_FAILED_VERIFICATION_FAILURE, message))),
                None => completion(Ok(())),
            }
        }
    }

    fn fail_batch(&self, root_session_id: i32, message: String) {
        let failed = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(batch) = state.batches.remove(&root_session_id) else {
                return;
            };
            for verification_id in &batch.verification_ids {
                state.pending.remove(verification_id);
            }
            (batch.verification_ids, batch.completion)
        };
        for verification_id in &failed.0 {
            self.cancel_integrity_timeout(*verification_id);
        }
        if let Some(completion) = failed.1 {
            completion(Err((INSTALL_FAILED_VERIFICATION_FAILURE, message)));
        }
    }

    fn cancel_integrity_timeout(&self, verification_id: i32) {
        if let Ok(handler) = self.handler() {
            let _ = handler.handler().remove_equal_messages(
                CHECK_PENDING_INTEGRITY_VERIFICATION,
                Some(verification_id as u64),
            );
        }
    }
}

fn record_batch_failure(
    state: &mut PackageIntegrityVerificationState,
    root_session_id: i32,
    message: String,
) {
    if let Some(batch) = state.batches.get_mut(&root_session_id) {
        if batch.first_failure.is_none() {
            batch.first_failure = Some(message);
        }
    }
}

/// Validates the exact root-first sealed session snapshot consumed by PMS verification and
/// returns its executable APK leaves in PackageInstaller child order.
///
/// This deliberately differs from install validation: an initial staged verification has not yet
/// set `session_ready`, so requiring that later staged-restoration fact here would deadlock the
/// real pre-reboot lifecycle.
fn verification_leaves(sessions: &SessionSetWork) -> Result<Vec<&SessionInstallWork>, String> {
    let Some(root) = sessions.sessions.first() else {
        return Err("Package verification received an empty session set".to_owned());
    };
    if root.session_id != sessions.root_session_id
        || root.parent_session_id != INVALID_SESSION_ID
        || root.session_generation == 0
        || root.user_id < 0
    {
        return Err("Package verification received an invalid root session".to_owned());
    }
    let root_is_multi = root.params.multiPackage;
    if root_is_multi != !root.child_session_ids.is_empty()
        || sessions.sessions.len() != root.child_session_ids.len() + 1
    {
        return Err("Package verification root child graph is inconsistent".to_owned());
    }
    let child_ids = root
        .child_session_ids
        .iter()
        .copied()
        .collect::<BTreeSet<_>>();
    if child_ids.len() != root.child_session_ids.len() {
        return Err("Package verification root repeats a child session ID".to_owned());
    }

    let mut seen_ids = BTreeSet::new();
    let mut seen_packages = BTreeSet::new();
    let mut seen_stages = BTreeSet::new();
    let mut leaves = Vec::with_capacity(sessions.sessions.len());
    for (index, session) in sessions.sessions.iter().enumerate() {
        if session.session_id <= 0
            || session.session_generation == 0
            || !seen_ids.insert(session.session_id)
            || session.user_id != root.user_id
            || !session.committed
            || !session.sealed
            || session.session_failed
            || session.session_applied
            || session.params.staged != root.params.staged
        {
            return Err(format!(
                "Package verification received an invalid sealed session {}",
                session.session_id
            ));
        }
        validate_verification_installer_facts(session)?;
        if !matches!(
            session.params.dataLoaderType,
            DATA_LOADER_NONE | DATA_LOADER_STREAMING | DATA_LOADER_INCREMENTAL
        ) {
            return Err(format!(
                "Package verification session {} has an unknown data-loader type",
                session.session_id
            ));
        }
        if session.params.dataLoaderType != DATA_LOADER_NONE && !session.data_loader_finished {
            return Err(format!(
                "Package verification session {} reached PMS before its data-loader completed",
                session.session_id
            ));
        }

        if index == 0 && root_is_multi {
            if session.package_name.is_some()
                || session.stage.is_some()
                || session.stage_lease.is_some()
                || !session.params.multiPackage
            {
                return Err(
                    "Package verification multi-package root carries leaf code authority"
                        .to_owned(),
                );
            }
            continue;
        }
        if index == 0 {
            if session.params.multiPackage || !session.child_session_ids.is_empty() {
                return Err("Package verification single root has a child graph".to_owned());
            }
        } else if session.parent_session_id != root.session_id
            || !child_ids.contains(&session.session_id)
            || root.child_session_ids[index - 1] != session.session_id
            || session.params.multiPackage
            || !session.child_session_ids.is_empty()
        {
            return Err(format!(
                "Package verification child {} disagrees with its root graph",
                session.session_id
            ));
        }

        if !matches!(
            session.params.mode,
            MODE_FULL_INSTALL | MODE_INHERIT_EXISTING
        ) {
            return Err(format!(
                "Package verification leaf {} has an invalid install mode {}",
                session.session_id, session.params.mode
            ));
        }
        let package_name = session.package_name.as_deref().ok_or_else(|| {
            format!(
                "Package verification leaf {} has no validated package name",
                session.session_id
            )
        })?;
        if validate_android_package_name(package_name).is_err()
            || session
                .params
                .appPackageName
                .as_deref()
                .map_or(false, |requested| requested != package_name)
            || !seen_packages.insert(package_name.to_owned())
        {
            return Err(format!(
                "Package verification leaf {} changed its validated package identity",
                session.session_id
            ));
        }
        let stage = verification_stage_path(session)?;
        if !seen_stages.insert(stage.clone()) {
            return Err(format!(
                "Package verification leaf {} repeats a Storage stage",
                session.session_id
            ));
        }
        leaves.push(session);
    }
    Ok(leaves)
}

fn validate_verification_installer_facts(session: &SessionInstallWork) -> Result<(), String> {
    if session.original_installer_uid < 0 || session.installer_uid < 0 {
        return Err(format!(
            "Package verification session {} has an invalid installer UID",
            session.session_id
        ));
    }
    match session.installer_package.as_deref() {
        Some("") => Err(format!(
            "Package verification session {} has an empty installer package",
            session.session_id
        )),
        Some(_) if session.installer_package_uid < 0 => Err(format!(
            "Package verification session {} has an installer package without its UID",
            session.session_id
        )),
        None if session.installer_package_uid != INVALID_UID => Err(format!(
            "Package verification session {} has an installer UID without a package",
            session.session_id
        )),
        _ => Ok(()),
    }
}

fn verification_stage_path(session: &SessionInstallWork) -> Result<PathBuf, String> {
    let stage_path = match session.stage.as_ref() {
        Some(StageLocation::Directory(path)) if is_absolute_normal_descendant(path) => {
            PathBuf::from(path)
        }
        Some(StageLocation::Directory(_)) => {
            return Err(format!(
                "Package verification leaf {} has an invalid directory stage",
                session.session_id
            ))
        }
        Some(StageLocation::ExternalContainer(_)) => {
            return Err(format!(
                "Package verification leaf {} has a legacy external-container stage",
                session.session_id
            ))
        }
        None => {
            return Err(format!(
                "Package verification leaf {} has no Storage-owned stage",
                session.session_id
            ))
        }
    };
    let lease = session.stage_lease.as_ref().ok_or_else(|| {
        format!(
            "Package verification leaf {} has no current Storage lease",
            session.session_id
        )
    })?;
    let request_matches = lease.request.session_id == session.session_id
        && lease.request.user_id == session.user_id
        && lease.request.installer_uid == session.installer_uid
        && lease.request.session_generation == session.session_generation
        && lease.request.volume_uuid == session.params.volumeUuid
        && matches!(
            &lease.request.stage,
            StageLocation::Directory(path) if Path::new(path) == stage_path.as_path()
        );
    if !request_matches
        || lease.lease_generation == 0
        || lease.storage_generation == 0
        || lease.directory_identity.device == 0
        || lease.directory_identity.inode == 0
        || Path::new(&lease.directory_identity.canonical_path) != stage_path.as_path()
    {
        return Err(format!(
            "Package verification leaf {} has a stale Storage stage lease",
            session.session_id
        ));
    }
    Ok(stage_path)
}

fn parse_verification_candidate(
    session: &SessionInstallWork,
) -> Result<ParsedVerificationCandidate, String> {
    let stage_path = verification_stage_path(session)?;
    let package_name = session.package_name.clone().ok_or_else(|| {
        format!(
            "Package verification leaf {} has no parsed package identity",
            session.session_id
        )
    })?;
    let manifest = PackageManifest::scan(&stage_path, FRAMEWORK_RES_APK).map_err(|error| {
        format!(
            "Package verification could not parse {} from {}: {}",
            package_name,
            stage_path.display(),
            error
        )
    })?;
    if manifest.package_name != package_name || manifest.version_code != session.version_code {
        return Err(format!(
            "Package verification parsed facts disagree with sealed session {}",
            session.session_id
        ));
    }
    let signing = verify_package_signing(&stage_path, CURRENT_API_LEVEL).map_err(|error| {
        format!(
            "Package verification signing failed for {} at {}: {}",
            package_name,
            stage_path.display(),
            error
        )
    })?;
    if signing.apk_paths().is_empty() || signing.current_signing_certificates().is_empty() {
        return Err(format!(
            "Package verification has no complete signing facts for {package_name}"
        ));
    }
    let base_signature_scheme = signing
        .schemes()
        .first()
        .copied()
        .map(apk_signature_scheme_version)
        .ok_or_else(|| {
            format!("Package verification has no base signing scheme for {package_name}")
        })?;
    let (apk_signature_scheme_version, verification_root_hash) =
        incremental_verification_facts(session, signing.apk_paths(), base_signature_scheme)?;
    Ok(ParsedVerificationCandidate {
        session_id: session.session_id,
        session_generation: session.session_generation,
        user_id: session.user_id,
        package_name,
        version_code: manifest.version_code,
        stage_path,
        install_flags: session.params.installFlags,
        user_action_required: session.user_action_required,
        staged: session.params.staged,
        data_loader_type: session.params.dataLoaderType,
        initiating_package: session.initiating_package.clone(),
        installer_package: session.installer_package.clone(),
        installer_uid: session.installer_uid,
        original_installer_uid: session.original_installer_uid,
        originating_uid: session.params.originatingUid,
        originating_uri: session.params.originatingUri.clone(),
        referrer_uri: session.params.referrerUri.clone(),
        manifest,
        signing,
        apk_signature_scheme_version,
        verification_root_hash,
    })
}

fn apk_signature_scheme_version(scheme: ApkSignatureScheme) -> i32 {
    match scheme {
        ApkSignatureScheme::V1 => 1,
        ApkSignatureScheme::V2 => 2,
        ApkSignatureScheme::V3 => 3,
    }
}

fn incremental_verification_facts(
    session: &SessionInstallWork,
    apk_paths: &[PathBuf],
    base_signature_scheme: i32,
) -> Result<(i32, Option<String>), String> {
    if session.params.dataLoaderType != DATA_LOADER_INCREMENTAL
        || session.incremental_finalization.is_none()
    {
        return Ok((base_signature_scheme, None));
    }
    let base_path = apk_paths
        .first()
        .ok_or_else(|| "Incremental verification has no base APK path".to_owned())?;
    let base_name = base_path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "Incremental verification base APK has no UTF-8 filename".to_owned())?;
    let base_file = session
        .files
        .iter()
        .find(|file| file.location == 0 && file.name == base_name);
    let signature_scheme = match base_file.filter(|file| !file.signature.is_empty()) {
        Some(file) => {
            let source_length = u64::try_from(file.lengthBytes).map_err(|_| {
                format!("Incremental base APK {base_name:?} has a negative source length")
            })?;
            verify_v4_checksum_signature(&file.signature, source_length).map_err(|error| {
                format!("Incremental base APK {base_name:?} has an invalid v4 signature: {error}")
            })?;
            4
        }
        None => base_signature_scheme,
    };

    let mut root_hash = incremental_root_hash_element(base_path, base_file);
    // `PackageLite` supplies its split array in ascending split-name order; API-34 appends that
    // array in reverse. Package signing's stable base-first APK order preserves the same order.
    for split_path in apk_paths.iter().skip(1).rev() {
        let split_name = split_path.file_name().and_then(|name| name.to_str());
        let split_file = split_name.and_then(|name| {
            session
                .files
                .iter()
                .find(|file| file.location == 0 && file.name == name)
        });
        root_hash.push(';');
        root_hash.push_str(&incremental_root_hash_element(split_path, split_file));
    }
    Ok((signature_scheme, Some(root_hash)))
}

fn incremental_root_hash_element(
    apk_path: &Path,
    file: Option<&native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallationFile::NativeInstallationFile>,
) -> String {
    let name = apk_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    let digest = file
        .filter(|file| !file.signature.is_empty())
        .and_then(|file| {
            u64::try_from(file.lengthBytes)
                .ok()
                .map(|length| (file, length))
        })
        .and_then(|(file, length)| verify_v4_checksum_signature(&file.signature, length).ok())
        .and_then(|verified| verified.descriptor_digest().ok())
        .map(|digest| {
            let mut encoded = String::with_capacity(digest.len() * 2);
            for byte in digest {
                let _ = write!(&mut encoded, "{byte:02X}");
            }
            encoded
        })
        .unwrap_or_else(|| "0".to_owned());
    format!("{name}:{digest}")
}

fn source_stamp_facts(
    source_stamp: PackageSourceStampVerificationResult,
) -> Result<(bool, bool, Option<String>), String> {
    match source_stamp {
        PackageSourceStampVerificationResult::Absent => Ok((false, false, None)),
        PackageSourceStampVerificationResult::PresentButUnverified => Ok((true, false, None)),
        PackageSourceStampVerificationResult::Verified { certificate_der } => Ok((
            true,
            true,
            Some(certificate_sha256(&certificate_der, "source-stamp")?),
        )),
    }
}

fn signing_hashes(signing: &VerifiedPackageSigning) -> Result<(Vec<String>, Vec<String>), String> {
    let current = signing.current_signing_certificates();
    if current.is_empty() {
        return Err("Package verification has no current signing certificates".to_owned());
    }
    let current_hashes = current
        .iter()
        .map(|certificate| certificate_sha256(certificate, "current signing"))
        .collect::<Result<Vec<_>, _>>()?;
    // AppIntegrityManagerServiceImpl appends `getPastSigningCertificates()` only for a
    // single-current-signer package.  Preserve the exact verified proof order, including any
    // terminal certificate emitted by the APK verifier.
    let mut lineage_hashes = current_hashes.clone();
    if current.len() == 1 {
        if let Some(proof) = signing.proof_of_rotation() {
            lineage_hashes.extend(
                proof
                    .iter()
                    .map(|certificate| {
                        certificate_sha256(certificate.certificate_der(), "past signing")
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            );
        }
    }
    Ok((current_hashes, lineage_hashes))
}

fn certificate_sha256(certificate_der: &[u8], label: &str) -> Result<String, String> {
    if certificate_der.is_empty() {
        return Err(format!(
            "Package verification received an empty {label} certificate"
        ));
    }
    native_framework::native_package_utils::compute_sha256_digest(Some(certificate_der))
        .map(|text| String::from_utf16_lossy(&text))
        .map_err(|error| error.to_string())
}

/// The real PackageManager `PackageHandler` install authority.
///
/// `execute_session` must enqueue on Package's existing Handler, acquire Package's install lock,
/// run prepare/scan/reconcile, commit Settings durably with Permission and Domain state, prepare
/// AppData/Incremental state, publish the live snapshot, and release all Package locks before
/// invoking `completion`.  Missing rollback, apexd/checkpoint, Permission, Domain, AppData,
/// DataLoader/Incremental, User/Storage, or D03 endpoints must reject the request before the first
/// mutation.  It may not call `completion` with success after a partial/no-op transaction.
///
/// For one `SessionSetWork`, the Permission edge is one whole-set transaction: after every leaf
/// has been reconciled into the same unpublished Package generation, the implementation must call
/// [`PackagePermissionInstallParticipant::prepare_batch`] once, use that receipt's complete GID
/// projection in one Package durable commit, call its `commit` once while the Package snapshot is
/// still unpublished, then publish the Package generation and acknowledge the one persisted
/// Permission receipt.  It must never split a SessionSet into leaf receipts or acknowledge a
/// prefix of the package set.
///
/// `dispatch_post_install` runs on the same PackageHandler only after this adapter has registered
/// every eligible no-kill observer and reserved every pending-kill observer. It owns Package
/// added/replaced broadcasts and returns only after D03 has durably accepted them. No Package
/// lock may be held across that call.
pub trait PackageInstallSessionAuthority: Send + Sync + 'static {
    /// Verifies every mandatory Package install dependency before the first mutation.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Enqueues one validated session set on PackageHandler and completes after durable commit.
    fn execute_session(
        &self,
        sessions: SessionSetWork,
        restoring_staged_session: bool,
        completion: Box<dyn FnOnce(Result<PackageInstallTransaction, (i32, String)>) + Send>,
    ) -> Result<(), String>;

    /// Enqueues committed post-install events after observer registration and all Package locks.
    fn dispatch_post_install(
        &self,
        events: Vec<PackageInstallPostCommitBroadcastEvent>,
    ) -> Result<(), String>;
}

/// The Package-owned prepare/scan/reconcile/commit half of one install session set.
///
/// This executor is constructed from the one [`PackageInstallSessionAuthorityHandoff`] consumed
/// by [`compose_package_installer_package_effects`]. It must use that handoff's snapshot
/// authority and ABI environment to perform one `InstallPackageHelper.installPackagesLI`-style
/// transaction: prepare every leaf, reconcile the complete batch, durably commit Package with
/// Permission and Domain state, run AppData/Incremental post-commit work, publish once, and then
/// invoke `completion` exactly once. Missing Staging/APEX, Permission, Domain, Storage, User,
/// ABI, or D03 prerequisites must call `completion` with failure before any mutation.
///
/// `execute_session` is called only on the supplied PackageHandler after a fresh readiness check.
/// It must not post to another Package queue or call `completion` while holding Package's install
/// or mutation lock. The outer adapter owns no Package transaction state and performs the
/// no-kill/POST_INSTALL/D03 sequence only after this executor reports its immutable result.
pub trait PackageInstallTransactionExecutor: Send + Sync + 'static {
    /// Confirms every transaction dependency is live before Package work is enqueued.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Runs one complete Package transaction on the current PackageHandler. Normal and
    /// reported install results invoke `completion` once; an original unchecked failure
    /// returns to that same Handler instead of becoming a fabricated install result.
    fn execute_session(
        &self,
        sessions: SessionSetWork,
        restoring_staged_session: bool,
        completion: Box<dyn FnOnce(Result<PackageInstallTransaction, (i32, String)>) + Send>,
    ) -> Result<(), CallbackFailure>;
}

/// Storage's exact current `/data/app` root for one Package install volume.
///
/// This is intentionally a capability-shaped fact rather than a path inferred by Package.  The
/// Storage owner resolves the requested volume, binds it to its own nonzero generation, and
/// revalidates that generation immediately before Package changes Settings or moves a stage.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallDataAppRoot {
    volume_uuid: Option<String>,
    path: PathBuf,
    storage_generation: u64,
}

impl PackageInstallDataAppRoot {
    /// Creates one Storage-owned data-app layout fact after Storage has resolved the volume.
    pub fn new(
        volume_uuid: Option<String>,
        path: impl Into<PathBuf>,
        storage_generation: u64,
    ) -> Result<Self, String> {
        if storage_generation == 0 {
            return Err("Package install data-app root has a zero Storage generation".to_owned());
        }
        if matches!(volume_uuid.as_deref(), Some("")) {
            return Err("Package install data-app root has an empty volume UUID".to_owned());
        }
        let path = path.into();
        if !is_absolute_normal_path(&path) {
            return Err(format!(
                "Package install data-app root is not an absolute canonical path: {}",
                path.display()
            ));
        }
        Ok(Self {
            volume_uuid,
            path,
            storage_generation,
        })
    }

    /// Exact nullable private-volume UUID resolved by Storage.
    pub fn volume_uuid(&self) -> Option<&str> {
        self.volume_uuid.as_deref()
    }

    /// Canonical Storage-owned data-app root for this volume.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Storage generation that made this layout current.
    pub fn storage_generation(&self) -> u64 {
        self.storage_generation
    }
}

/// Storage's narrow volume-layout authority used by Package install reconciliation.
///
/// Implementations must be the real Storage owner projection.  They may not synthesize an
/// internal-volume path, retain a Package stage, or claim currentness after their generation has
/// changed.
pub trait PackageInstallDataAppRootSource: Send + Sync + 'static {
    /// Confirms that Storage has a complete current private-volume layout projection.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Resolves the exact data-app root for the requested nullable volume UUID.
    fn resolve_data_app_root(
        &self,
        volume_uuid: Option<&str>,
    ) -> Result<PackageInstallDataAppRoot, String>;

    /// Revalidates the exact Storage fact at Package's mutation boundary.
    ///
    /// This is an owner-local immutable-generation check. It must not perform a synchronous
    /// Binder call while Package holds `mInstallLock`/the mutation monitor.
    fn is_current(&self, root: &PackageInstallDataAppRoot) -> Result<bool, String>;
}

/// Package's zero-state projection of StorageManager's live private-volume `/data/app` layout.
///
/// The adapter retains only Storage's immutable snapshot handle. Every resolution returns the
/// Storage generation with the exact mounted volume root, and every mutation-edge check re-reads
/// that same owner rather than caching a path in Package.
#[derive(Clone)]
pub struct NativePackageInstallDataAppRootSource {
    storage: ProcessStorageSnapshotAdapter,
}

impl NativePackageInstallDataAppRootSource {
    /// Binds Package install reconciliation to the one production Storage composition.
    pub fn new(storage: ProcessStorageSnapshotAdapter) -> Self {
        Self { storage }
    }
}

impl PackageInstallDataAppRootSource for NativePackageInstallDataAppRootSource {
    fn ensure_ready(&self) -> Result<(), String> {
        let projection = self
            .storage
            .mounted_writable_private_volume_projection()
            .map_err(|error| format!("Package install Storage layout unavailable: {error}"))?;
        if !projection
            .mounts()
            .iter()
            .any(|mount| mount.volume_uuid.is_none())
        {
            return Err("Package install Storage layout has no internal private volume".to_owned());
        }
        if !self
            .storage
            .mounted_writable_private_volume_projection_is_current(&projection)
            .map_err(|error| format!("Package install Storage layout check failed: {error}"))?
        {
            return Err("Package install Storage layout changed during readiness check".to_owned());
        }
        Ok(())
    }

    fn resolve_data_app_root(
        &self,
        volume_uuid: Option<&str>,
    ) -> Result<PackageInstallDataAppRoot, String> {
        if matches!(volume_uuid, Some("")) {
            return Err("Package install requested an empty volume UUID".to_owned());
        }
        let projection = self
            .storage
            .mounted_writable_private_volume_projection()
            .map_err(|error| format!("Package install Storage layout unavailable: {error}"))?;
        let mount = projection
            .mounts()
            .iter()
            .find(|mount| mount.volume_uuid.as_deref() == volume_uuid)
            .ok_or_else(|| {
                format!("Package install volume {volume_uuid:?} is not mounted writable")
            })?;
        let root = PackageInstallDataAppRoot::new(
            mount.volume_uuid.clone(),
            PathBuf::from(&mount.data_root).join("app"),
            projection.storage_generation(),
        )?;
        if !self.is_current(&root)? {
            return Err("Package install Storage layout changed during root resolution".to_owned());
        }
        Ok(root)
    }

    fn is_current(&self, root: &PackageInstallDataAppRoot) -> Result<bool, String> {
        let projection = self
            .storage
            .mounted_writable_private_volume_projection()
            .map_err(|error| format!("Package install Storage layout unavailable: {error}"))?;
        if projection.storage_generation() != root.storage_generation() {
            return Ok(false);
        }
        let same_root = projection.mounts().iter().any(|mount| {
            mount.volume_uuid.as_deref() == root.volume_uuid()
                && PathBuf::from(&mount.data_root).join("app") == root.path()
        });
        if !same_root {
            return Ok(false);
        }
        self.storage
            .mounted_writable_private_volume_projection_is_current(&projection)
            .map_err(|error| format!("Package install Storage layout check failed: {error}"))
    }
}

/// Platform build facts consumed by `InstallPackageHelper.preparePackageLI`.
///
/// Package does not read a fallback property or manufacture a user-build answer.  The source is
/// the existing platform-build projection held by system_server composition.
pub trait PackageInstallPlatformFactsSource: Send + Sync + 'static {
    /// Confirms that the platform-build projection is live.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Exact `Build.IS_DEBUGGABLE` fact used by downgrade and package-prepare policy.
    ///
    /// The mutation-edge call is a local projection lookup, never a property/Binder fallback.
    fn platform_debuggable(&self) -> Result<bool, String>;
}

/// Immutable platform build projection captured once by system_server from `Build.IS_DEBUGGABLE`.
#[derive(Clone, Copy)]
pub struct NativePackageInstallPlatformFactsSource {
    debuggable: bool,
}

impl NativePackageInstallPlatformFactsSource {
    /// Creates the Package install view from the same boot-stable build fact used by AMS/AppOps.
    pub fn new(debuggable: bool) -> Self {
        Self { debuggable }
    }
}

impl PackageInstallPlatformFactsSource for NativePackageInstallPlatformFactsSource {
    fn ensure_ready(&self) -> Result<(), String> {
        Ok(())
    }

    fn platform_debuggable(&self) -> Result<bool, String> {
        Ok(self.debuggable)
    }
}

/// DomainVerification's ID allocator used while Package reconciles a new Settings candidate.
///
/// This duplicates neither Domain state nor UUID generation.  It is deliberately narrower than
/// the complete Domain participant so Integration must bind both to the same live Domain owner.
pub trait PackageInstallDomainSetIdSource: Send + Sync + 'static {
    /// Confirms that the live Domain ID allocator is ready before Package begins mutation.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Allocates one Domain-owned ID for a package that genuinely lacks a persisted ID.
    ///
    /// The implementation must be the same-process Domain participant used by the settings
    /// transaction; it may not cross a remote Binder edge while Package owns its locks.
    fn generate_new_id(&self) -> Result<String, String>;
}

impl PackageInstallDomainSetIdSource for NativeDomainVerificationPackageAdapter {
    fn ensure_ready(&self) -> Result<(), String> {
        self.ensure_package_install_ready()
    }

    fn generate_new_id(&self) -> Result<String, String> {
        NativeDomainVerificationPackageAdapter::generate_new_id(self)
    }
}

/// Permission/AppOps mapping needed only for installer-controlled permission state.
///
/// Package derives the requested grants, denials, restricted-permission allowlist, and auto-revoke
/// mode from the immutable PackageInstaller session.  This source supplies only the real
/// Permission-to-AppOps mapping for the resulting exact state set; it cannot add a permission or
/// alter a requested state.
pub trait PackageInstallPermissionAppOpsSource: Send + Sync + 'static {
    /// Confirms that the Permission/AppOps mapping owner has completed its boot lifecycle.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Returns mappings for the supplied installer-controlled permission states.
    ///
    /// Package invokes this only while its candidate snapshot is locked, so the source must be
    /// a local immutable Permission/AppOps projection rather than a remote service lookup.
    fn installer_changeable_app_ops(
        &self,
        package_name: &str,
        permission_states: &BTreeMap<String, PermissionInstallerState>,
    ) -> Result<BTreeMap<String, u32>, CallbackFailure>;
}

/// Permission's lifecycle gate for Package's atomic install participant.
///
/// The request builder and prepared-token adapter intentionally do not expose Permission's
/// mutable owner. Integration supplies this narrow readiness projection from that same owner so
/// PackageInstaller cannot advertise a ready ordinary-install path before Permission completed
/// its package-policy and persistence lifecycle.
pub trait PackageInstallPermissionReadinessSource: Send + Sync + 'static {
    /// Fails closed until Permission can prepare, persist, and acknowledge one Package batch.
    ///
    /// The mutation-edge check is local and may not make a synchronous Binder call while
    /// Package holds `mInstallLock`/the mutation monitor.
    fn ensure_ready(&self) -> Result<(), String>;
}

impl PackageInstallPermissionReadinessSource for PermissionPackageInstallProjection {
    fn ensure_ready(&self) -> Result<(), String> {
        PermissionPackageInstallProjection::ensure_ready(self)
    }
}

impl PackageInstallPermissionAppOpsSource for PermissionPackageInstallProjection {
    fn ensure_ready(&self) -> Result<(), String> {
        PermissionPackageInstallProjection::ensure_ready(self)
    }

    fn installer_changeable_app_ops(
        &self,
        _package_name: &str,
        permission_states: &BTreeMap<String, PermissionInstallerState>,
    ) -> Result<BTreeMap<String, u32>, CallbackFailure> {
        PermissionPackageInstallProjection::installer_changeable_app_ops(self, permission_states)
    }
}

/// Real native-library and Incremental effects retained by the Package install transaction.
///
/// The Package state crate keeps ABI selection and regular-filesystem rollback guards. This
/// participant provides only the actual effect endpoint; a regular APK implementation delegates
/// extraction to the mature C++ helper, while Incremental configuration and post-commit waiting
/// delegate to the live Incremental owner. Incremental cleanup remains with PackageInstaller's
/// exact stage lifecycle because API-34 exposes no per-ABI rollback operation.
pub trait PackageInstallNativeLibraryEffects: Send + Sync + 'static {
    /// Checks regular or Incremental effect availability before Package state changes.
    fn ensure_ready(&self, requires_incremental: bool) -> Result<(), String>;

    /// Returns the exact effect endpoint consumed by Package ABI application.
    fn effects(&self) -> &dyn NativeLibraryEffects;

    /// Waits for API-34 Incremental native-library extraction after final-path handoff and
    /// post-commit AppData work, before PackageInstaller completes the retained generations.
    fn wait_for_incremental_extraction(
        &self,
        final_code_paths: &BTreeMap<i32, String>,
    ) -> Result<(), String>;
}

/// One committed Package leaf supplied to the Package-owned post-install fact builder.
///
/// It contains no Package snapshot or session authority.  The builder may use this immutable
/// identity only to produce the Package-side D03 envelope after Storage and Incremental have
/// succeeded.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallCommittedLeafFacts {
    /// PackageInstaller leaf session ID.
    pub session_id: i32,
    /// Immutable PackageInstaller session incarnation.
    pub session_generation: u64,
    /// Target Android user.
    pub user_id: i32,
    /// Package name selected by Package scan/reconcile.
    pub package_name: String,
    /// Package appId published by the matching Package generation.
    pub app_id: u32,
    /// Whether this is a replacement of an existing package.
    pub replacing: bool,
    /// Package-owned final code directory after the durable stage move.
    pub final_code_path: PathBuf,
    /// PackageInstaller-recorded current installer package.
    pub installer_package: Option<String>,
    /// Completed DataLoader type for this leaf.
    pub data_loader_type: i32,
    /// Final Package kill decision derived at the authorized install boundary.
    pub kill_app: bool,
    /// Whether PackageInstaller authorized the API-34 virtual-preload behavior.
    pub virtual_preload: bool,
    /// Package-owned before/after transition frozen before publication.
    pub transition: PackageInstallPostCommitTransitionFacts,
}

/// Immutable Package input for all post-install broadcast facts in one atomic transaction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallPostCommitFactsRequest {
    /// Newly published Package snapshot generation.
    pub package_generation: u64,
    /// Root PackageInstaller session ID.
    pub root_session_id: i32,
    /// DeviceConfig privacy switch captured before entering Package's install lock.
    pub privacy_safety_label_notifications_enabled: bool,
    /// Real package leaves in PackageInstaller order.
    pub leaves: Vec<PackageInstallCommittedLeafFacts>,
}

/// SettingsProvider's live DeviceConfig fact required by Package post-install delivery.
///
/// This read may cross Binder and therefore occurs before Package acquires `mInstallLock`.
/// Package carries the immutable value into the one transaction and combines it with its own
/// FeatureRegistry suppression only after publication.
pub trait PackageInstallPrivacySafetyLabelSettingsSource: Send + Sync + 'static {
    /// Reads API-34 `safety_label_change_notifications_enabled` without a consumer cache.
    fn notifications_enabled(&self) -> Result<bool, String>;
}

/// Package's owner-local builder for post-install D03 payloads.
///
/// It runs only after Package durable persistence, live publication, Storage AppData work, and
/// Incremental finalization.  Implementations must read the current Package generation they were
/// composed with; they may not invent AppsFilter visibility, configuration recipients, user
/// targets, kill decisions, or no-kill observer state.
pub trait PackageInstallPostCommitFactsSource: Send + Sync + 'static {
    /// Confirms that Package's live post-install fact source is attached.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Captures the external DeviceConfig switch before Package's install lock is held.
    fn capture_privacy_safety_label_notifications_enabled(&self) -> Result<bool, String>;

    /// Builds one immutable pre-dispatch broadcast input per committed package leaf.
    ///
    /// The call is made on PackageHandler while the Package install lock remains held. The
    /// implementation therefore has to be a Package-owned local transition projection; D03 is
    /// attached only later by the outer adapter and is never called from here.
    fn build_post_commit_broadcasts(
        &self,
        request: PackageInstallPostCommitFactsRequest,
        readiness: PackageInstallPostCommitReadiness,
    ) -> Result<Vec<PackageInstallPostCommitBroadcastInput>, String>;
}

/// Package's concrete post-install fact adapter over its one live snapshot authority.
///
/// It owns no Package state. Before mutation it reads the external SettingsProvider flag; after
/// publication it validates the exact Package generation and mechanically maps the transition
/// frozen by `PackageInstallSnapshotTransaction` into D03's immutable envelope input.
pub struct NativePackageInstallPostCommitFactsSource {
    snapshot_authority: PackageSnapshotAuthority,
    privacy_settings: Arc<dyn PackageInstallPrivacySafetyLabelSettingsSource>,
}

impl NativePackageInstallPostCommitFactsSource {
    /// Binds the one Package authority to SettingsProvider's owner-specific live projection.
    pub fn new(
        snapshot_authority: PackageSnapshotAuthority,
        privacy_settings: Arc<dyn PackageInstallPrivacySafetyLabelSettingsSource>,
    ) -> Self {
        Self {
            snapshot_authority,
            privacy_settings,
        }
    }
}

impl PackageInstallPostCommitFactsSource for NativePackageInstallPostCommitFactsSource {
    fn ensure_ready(&self) -> Result<(), String> {
        // Both mandatory authority handles are fixed at construction. External Binder liveness
        // is checked by the pre-lock capture, never by this lock-held readiness check.
        Ok(())
    }

    fn capture_privacy_safety_label_notifications_enabled(&self) -> Result<bool, String> {
        self.privacy_settings.notifications_enabled()
    }

    fn build_post_commit_broadcasts(
        &self,
        request: PackageInstallPostCommitFactsRequest,
        readiness: PackageInstallPostCommitReadiness,
    ) -> Result<Vec<PackageInstallPostCommitBroadcastInput>, String> {
        if !self
            .snapshot_authority
            .install_generation_is_current(request.package_generation)?
        {
            return Err(format!(
                "Package post-install generation {} is not current",
                request.package_generation
            ));
        }
        request
            .leaves
            .into_iter()
            .map(|leaf| {
                if leaf.transition.package_generation != request.package_generation {
                    return Err(format!(
                        "Package post-install transition generation {} disagrees with transaction {} for session {}",
                        leaf.transition.package_generation,
                        request.package_generation,
                        leaf.session_id
                    ));
                }
                let kind = if leaf.replacing {
                    if leaf.transition.downgrade {
                        PackageInstallBroadcastKind::Downgrade
                    } else {
                        PackageInstallBroadcastKind::Update
                    }
                } else {
                    if leaf.transition.downgrade {
                        return Err(format!(
                            "new Package install session {} was marked as a downgrade",
                            leaf.session_id
                        ));
                    }
                    PackageInstallBroadcastKind::NewInstall
                };
                let configuration_recipients =
                    PackageInstallBroadcastConfigurationRecipients::new(
                        leaf.transition.required_installer_package.clone(),
                        leaf.transition.permission_controller_package.clone(),
                        request.privacy_safety_label_notifications_enabled
                            && leaf.transition.privacy_safety_label_device_eligible,
                        leaf.transition.required_verifier_packages.clone(),
                    )?;
                Ok(PackageInstallPostCommitBroadcastInput {
                    readiness,
                    leaf: PackageInstallBroadcastLeaf {
                        session_id: leaf.session_id,
                        package_name: leaf.package_name,
                        app_id: leaf.app_id,
                        broadcast_app_id: leaf.app_id,
                        kind,
                    },
                    installer: PackageInstallBroadcastInstallerFacts {
                        installer_package: leaf.installer_package,
                        previous_installer_package: leaf
                            .transition
                            .previous_installer_package
                            .clone(),
                        data_loader_type: leaf.data_loader_type,
                    },
                    users: PackageInstallBroadcastUserTargets {
                        first_users: leaf.transition.first_users.clone(),
                        first_instant_users: leaf.transition.first_instant_users.clone(),
                        update_users: leaf.transition.update_users.clone(),
                        update_instant_users: leaf.transition.update_instant_users.clone(),
                        static_shared_library_users: leaf
                            .transition
                            .static_shared_library_users
                            .clone(),
                    },
                    visibility: PackageInstallBroadcastVisibility {
                        first_user_broadcast_allow_list: leaf
                            .transition
                            .first_user_broadcast_allow_list
                            .clone(),
                        update_user_broadcast_allow_list: leaf
                            .transition
                            .update_user_broadcast_allow_list
                            .clone(),
                        replacement_broadcast_allow_list: leaf
                            .transition
                            .replacement_broadcast_allow_list
                            .clone(),
                    },
                    behavior: PackageInstallBroadcastBehavior {
                        static_shared_library: leaf.transition.static_shared_library,
                        launched_for_restore: false,
                        install_system: leaf.transition.install_system,
                        virtual_preload: leaf.virtual_preload,
                        all_new_users: leaf.transition.all_new_users,
                        data_removed: false,
                        kill_app: leaf.kill_app,
                        no_kill_observer_dispatch: None,
                    },
                    configuration_recipients,
                })
            })
            .collect()
    }
}

/// Permission's recovery owner for the one failure window after Package Settings became durable
/// and before the prepared Permission batch could persist.
///
/// The receipt is the only valid retry path.  The sink must retain it in Permission's real
/// recovery lifecycle or fail-stop; it may not retry Package filesystem mutation, publish a
/// replacement Package snapshot, or turn the failure into a successful installer callback.
pub trait PackageInstallPermissionPersistenceFailureSink: Send + Sync + 'static {
    /// Confirms that Permission's recovery lifecycle is attached before Package can mutate.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Transfers the one recoverable Permission persistence receipt exactly once.
    ///
    /// This runs in the durable-but-unpublished failure window under Package's install lock; the
    /// sink must retain the receipt locally or fail-stop and must not synchronously call back
    /// into Package.
    fn retain_permission_persistence_failure(
        &self,
        root_session_id: i32,
        package_generation: u64,
        package_transaction_token: u64,
        failure: RecoverablePackagePermissionInstallBatch,
    ) -> Result<(), String>;
}

/// API-34 fail-stop boundary for the impossible durable-Package/invalid-Permission window.
///
/// Android has no separate persistence-recovery manager for this callback. If Permission rejects
/// the exact prepared receipt after Package Settings are durable, continuing system_server could
/// expose mismatched package and permission authority. Terminating the process leaves the durable
/// Package generation for the normal boot reconciliation path and does not invent a retry queue,
/// daemon, or alternate owner.
pub struct PackageInstallPermissionPersistenceFailStopSink;

impl PackageInstallPermissionPersistenceFailureSink
    for PackageInstallPermissionPersistenceFailStopSink
{
    fn ensure_ready(&self) -> Result<(), String> {
        Ok(())
    }

    fn retain_permission_persistence_failure(
        &self,
        root_session_id: i32,
        package_generation: u64,
        package_transaction_token: u64,
        failure: RecoverablePackagePermissionInstallBatch,
    ) -> Result<(), String> {
        let permission_failure = failure.into_permission_failure();
        log::error!(
            "Package install fail-stop: root session {} durable Package generation {} token {} has rejected Permission receipt after users {:?}: {}",
            root_session_id,
            package_generation,
            package_transaction_token,
            permission_failure.persisted_user_ids(),
            permission_failure.error()
        );
        std::process::abort()
    }
}

/// All non-Package owners required by the ordinary Package install core.
///
/// Every field is mandatory.  This constructor surface intentionally has no defaults, optional
/// callbacks, ServiceManager lookup, or host-owned state cache: a missing producer prevents the
/// PackageInstaller composition from becoming ready.
pub struct NativePackageInstallTransactionExecutorDependencies {
    /// Storage's current data-app-volume layout.
    pub data_app_root: Arc<dyn PackageInstallDataAppRootSource>,
    /// Platform debuggable-build fact.
    pub platform_facts: Arc<dyn PackageInstallPlatformFactsSource>,
    /// Domain's real ID allocator for reconciliation.
    pub domain_set_ids: Arc<dyn PackageInstallDomainSetIdSource>,
    /// Domain's Settings prepare/ack participant.
    pub domain_settings: Arc<dyn PackageDomainVerificationSettingsParticipant>,
    /// Permission's whole-session prepare/persist/ack participant.
    pub permission: PackagePermissionInstallParticipant,
    /// Permission's live package-install lifecycle gate.
    pub permission_readiness: Arc<dyn PackageInstallPermissionReadinessSource>,
    /// Permission/AppOps mapping for installer-selected grants/denials.
    pub permission_app_ops: Arc<dyn PackageInstallPermissionAppOpsSource>,
    /// Current SELinuxMMAC label source.
    pub seinfo: Arc<dyn PackageSeInfoSource>,
    /// Native-library extraction and Incremental effect participant.
    pub native_libraries: Arc<dyn PackageInstallNativeLibraryEffects>,
    /// Storage AppData participant used after Package publication.
    pub storage: PackageStorageInstallParticipant,
    /// Package-owned post-install broadcast fact builder.
    pub post_commit_facts: Arc<dyn PackageInstallPostCommitFactsSource>,
    /// Permission's recoverable durable-write failure owner.
    pub permission_failure_sink: Arc<dyn PackageInstallPermissionPersistenceFailureSink>,
}

/// Production PackageManager implementation of ordinary `InstallingSession` execution.
///
/// This object is built only from the one `PackageInstallSessionAuthorityHandoff`.  It holds no
/// PackageInstaller session graph or copied Package snapshot: all Package mutation goes through
/// the handoff's `mInstallLock`/mutation-lock authority, and all completion remains on its exact
/// `PackageHandler`.
pub struct NativePackageInstallTransactionExecutor {
    snapshot_authority: PackageSnapshotAuthority,
    abi_environment: Arc<crate::native_package_state::abi::PackageAbiEnvironment>,
    package_handler: PackageInstallHandlerExecutor,
    data_app_root: Arc<dyn PackageInstallDataAppRootSource>,
    platform_facts: Arc<dyn PackageInstallPlatformFactsSource>,
    domain_set_ids: Arc<dyn PackageInstallDomainSetIdSource>,
    domain_settings: Arc<dyn PackageDomainVerificationSettingsParticipant>,
    permission: PackagePermissionInstallParticipant,
    permission_readiness: Arc<dyn PackageInstallPermissionReadinessSource>,
    permission_app_ops: Arc<dyn PackageInstallPermissionAppOpsSource>,
    seinfo: Arc<dyn PackageSeInfoSource>,
    native_libraries: Arc<dyn PackageInstallNativeLibraryEffects>,
    storage: PackageStorageInstallParticipant,
    post_commit_facts: Arc<dyn PackageInstallPostCommitFactsSource>,
    permission_failure_sink: Arc<dyn PackageInstallPermissionPersistenceFailureSink>,
    // This is Package's one in-process transaction discriminator, paired with the snapshot
    // generation in every Permission receipt.  It is not a session registry and resets only
    // with the Package process, just like the corresponding unpersisted Java in-flight token.
    next_transaction_token: AtomicU64,
}

/// Builds the real ordinary-install executor from Package's one-time authority handoff.
///
/// Integration calls this as the closure supplied to
/// [`compose_package_installer_package_effects`].  Construction itself does not claim readiness:
/// all external producers are rechecked before queueing and again at the Package mutation edge.
pub fn build_native_package_install_transaction_executor(
    handoff: PackageInstallSessionAuthorityHandoff,
    dependencies: NativePackageInstallTransactionExecutorDependencies,
) -> Result<Arc<dyn PackageInstallTransactionExecutor>, String> {
    let NativePackageInstallTransactionExecutorDependencies {
        data_app_root,
        platform_facts,
        domain_set_ids,
        domain_settings,
        permission,
        permission_readiness,
        permission_app_ops,
        seinfo,
        native_libraries,
        storage,
        post_commit_facts,
        permission_failure_sink,
    } = dependencies;
    Ok(Arc::new(NativePackageInstallTransactionExecutor {
        snapshot_authority: handoff.snapshot_authority(),
        abi_environment: handoff.abi_environment(),
        package_handler: handoff.package_handler(),
        data_app_root,
        platform_facts,
        domain_set_ids,
        domain_settings,
        permission,
        permission_readiness,
        permission_app_ops,
        seinfo,
        native_libraries,
        storage,
        post_commit_facts,
        permission_failure_sink,
        next_transaction_token: AtomicU64::new(0),
    }))
}

#[derive(Debug)]
enum PackageInstallTransactionFailure {
    Reported { code: i32, message: String },
    Original(CallbackFailure),
}

impl PackageInstallTransactionFailure {
    fn internal(message: impl Into<String>) -> Self {
        Self::Reported {
            code: INSTALL_FAILED_INTERNAL_ERROR,
            message: message.into(),
        }
    }

    fn session_invalid(message: impl Into<String>) -> Self {
        Self::Reported {
            code: INSTALL_FAILED_SESSION_INVALID,
            message: message.into(),
        }
    }

    fn from_install(error: InstallError) -> Self {
        if let Some(original) = error.original_failure() {
            return Self::Original(original.clone());
        }
        let code = match error.kind() {
            InstallErrorKind::InvalidPackage | InstallErrorKind::BadSharedLibraryCertificate => {
                INSTALL_FAILED_INVALID_APK
            }
            InstallErrorKind::DeprecatedSdk => INSTALL_FAILED_DEPRECATED_SDK_VERSION,
            InstallErrorKind::OlderSdk => INSTALL_FAILED_OLDER_SDK,
            InstallErrorKind::TestOnly => INSTALL_FAILED_TEST_ONLY,
            InstallErrorKind::InvalidSession => INSTALL_FAILED_SESSION_INVALID,
            InstallErrorKind::AlreadyExists => INSTALL_FAILED_ALREADY_EXISTS,
            InstallErrorKind::PermissionModelDowngrade => INSTALL_FAILED_PERMISSION_MODEL_DOWNGRADE,
            InstallErrorKind::VersionDowngrade => INSTALL_FAILED_VERSION_DOWNGRADE,
            InstallErrorKind::UpdateIncompatible => INSTALL_FAILED_UPDATE_INCOMPATIBLE,
            InstallErrorKind::SharedUserIncompatible => INSTALL_FAILED_SHARED_USER_INCOMPATIBLE,
            InstallErrorKind::DuplicatePackage => INSTALL_FAILED_DUPLICATE_PACKAGE,
            InstallErrorKind::MissingSharedLibrary => INSTALL_FAILED_MISSING_SHARED_LIBRARY,
            InstallErrorKind::PersistentPackage
            | InstallErrorKind::WrongInstalledVersion
            | InstallErrorKind::AppIdExhausted
            | InstallErrorKind::InvalidState
            | InstallErrorKind::Io => INSTALL_FAILED_INTERNAL_ERROR,
        };
        Self::Reported {
            code,
            message: error.to_string(),
        }
    }
}

impl From<String> for PackageInstallTransactionFailure {
    fn from(message: String) -> Self {
        Self::internal(message)
    }
}

struct PackageInstallDomainSetIdAdapter {
    source: Arc<dyn PackageInstallDomainSetIdSource>,
}

impl crate::native_package_service::PackageDomainSetIdSource for PackageInstallDomainSetIdAdapter {
    fn generate_new_id(&self) -> Result<String, String> {
        self.source.generate_new_id()
    }
}

struct PackageInstallLeaf<'a> {
    session: &'a SessionInstallWork,
    stage_path: PathBuf,
}

struct PublishedPackageInstallCore {
    applied_abis: Vec<AppliedPackageAbi>,
    permission: PersistedPackagePermissionInstallBatch,
    domain: Box<dyn PackageDomainVerificationInstallSettingsTransaction>,
    storage_generation: u64,
    storage_requests: Vec<PostCommitAppDataRequest>,
    incremental_final_paths: BTreeMap<i32, String>,
    post_commit_request: PackageInstallPostCommitFactsRequest,
}

/// Resources belonging to the durable Package prefix, held through retirement
/// of the snapshot guards before their original owner finalization.
/// - original / member / exact journal failure / propagated unchanged after finalization.
/// - applied_abis / member / already committed physical ABI effects / commit, never rollback.
/// - permission / opaque member / same prepared Permission authority / validated memory prefix only.
/// - domain / opaque member / same prepared Domain state / acknowledge original prior prefix.
struct CommittedInstallPrefix {
    original: CallbackFailure,
    applied_abis: Vec<AppliedPackageAbi>,
    permission: PreparedPackagePermissionInstallBatch,
    domain: Box<dyn PackageDomainVerificationInstallSettingsTransaction>,
}
enum PackageInstallCoreFailure {
    Before(PackageInstallTransactionFailure),
    Committed(CommittedInstallPrefix),
}
impl From<PackageInstallTransactionFailure> for PackageInstallCoreFailure {
    fn from(error: PackageInstallTransactionFailure) -> Self { Self::Before(error) }
}
impl From<String> for PackageInstallCoreFailure {
    fn from(error: String) -> Self { Self::Before(PackageInstallTransactionFailure::internal(error)) }
}

fn finish_committed_install_prefix(mut prefix: CommittedInstallPrefix) -> CallbackFailure {
    commit_applied_abis(prefix.applied_abis);
    // Both owners' state precedes Settings' journal in AOSP. Retire their
    // validated prefix outside the Package snapshot/mutation guards, under the
    // existing install lock. No AppData, Incremental or install completion follows.
    if let Err(error) = prefix.permission.keep_committed_prefix() {
        log::error!("Permission durable install prefix failed: {error}");
    }
    if let Err(error) = prefix.domain.acknowledge() {
        match error {
            PackageDomainVerificationInstallFailure::Existing(message) =>
                log::error!("DomainVerification durable install prefix failed: {message}"),
            PackageDomainVerificationInstallFailure::Original(failure) => {
                // The journal remains primary after both required owner finalizations. Retain
                // this actual secondary payload through that primary's diagnostic/release edge.
                prefix.original = native_framework::native_throwable_sdk::suppress_close(
                    prefix.original, failure);
            }
        }
    }
    prefix.original
}

impl NativePackageInstallTransactionExecutor {
    fn ensure_dependencies_ready(&self) -> Result<(), String> {
        self.data_app_root
            .ensure_ready()
            .map_err(|error| format!("Package install Storage layout is not ready: {error}"))?;
        self.platform_facts
            .ensure_ready()
            .map_err(|error| format!("Package install platform facts are not ready: {error}"))?;
        self.domain_set_ids
            .ensure_ready()
            .map_err(|error| format!("Package install Domain ID source is not ready: {error}"))?;
        // This is a read-only liveness check.  The actual Domain prepare receipt is obtained only
        // for the exact unpublished Package candidate below.
        self.domain_settings
            .package_settings_fragments()
            .map_err(|error| {
                format!("Package install Domain settings participant is not ready: {error}")
            })?;
        self.permission_readiness.ensure_ready().map_err(|error| {
            format!("Package install Permission participant is not ready: {error}")
        })?;
        self.permission_app_ops.ensure_ready().map_err(|error| {
            format!("Package install Permission/AppOps source is not ready: {error}")
        })?;
        self
            .seinfo
            .policy_generation()
            .map_err(|error| format!("Package install SELinuxMMAC source is not ready: {error}"))?;
        self.native_libraries.ensure_ready(false).map_err(|error| {
            format!("Package install native-library effects are not ready: {error}")
        })?;
        let storage_generation = self
            .storage
            .ensure_ready()
            .map_err(|error| format!("Package install AppData source is not ready: {error}"))?;
        if storage_generation == 0 {
            return Err("Package install AppData source returned generation zero".to_owned());
        }
        self.post_commit_facts
            .ensure_ready()
            .map_err(|error| format!("Package post-install fact source is not ready: {error}"))?;
        self.permission_failure_sink
            .ensure_ready()
            .map_err(|error| {
                format!("Package install Permission persistence recovery is not ready: {error}")
            })
    }

    fn execute_on_package_handler(
        &self,
        sessions: &SessionSetWork,
        restoring_staged_session: bool,
    ) -> Result<PackageInstallTransaction, PackageInstallTransactionFailure> {
        if !self.package_handler.is_current_thread() {
            return Err(PackageInstallTransactionFailure::internal(
                "ordinary Package install executor escaped the PackageHandler",
            ));
        }
        self.ensure_dependencies_ready()
            .map_err(PackageInstallTransactionFailure::internal)?;
        let leaves = package_install_leaves(sessions, restoring_staged_session)?;
        let requires_incremental = leaves
            .iter()
            .any(|leaf| leaf.session.params.dataLoaderType == DATA_LOADER_INCREMENTAL);
        self.native_libraries
            .ensure_ready(requires_incremental)
            .map_err(|error| {
                PackageInstallTransactionFailure::internal(format!(
                    "Package install native-library effects are not ready for this session set: {error}"
                ))
            })?;
        let volume_uuid = common_install_volume_uuid(&leaves)?;
        let data_app_root = self
            .data_app_root
            .resolve_data_app_root(volume_uuid.as_deref())
            .map_err(|error| {
                PackageInstallTransactionFailure::internal(format!(
                    "Package install Storage data-app root resolution failed: {error}"
                ))
            })?;
        if data_app_root.volume_uuid() != volume_uuid.as_deref() {
            return Err(PackageInstallTransactionFailure::internal(
                "Storage resolved a data-app root for a different Package install volume",
            ));
        }
        if !self
            .data_app_root
            .is_current(&data_app_root)
            .map_err(|error| {
                PackageInstallTransactionFailure::internal(format!(
                    "Package install Storage data-app root currentness failed: {error}"
                ))
            })?
        {
            return Err(PackageInstallTransactionFailure::internal(
                "Package install Storage data-app root became stale before mutation",
            ));
        }
        let storage_generation = self.storage.ensure_ready().map_err(|error| {
            PackageInstallTransactionFailure::internal(format!(
                "Package install AppData source became unavailable: {error}"
            ))
        })?;
        if storage_generation == 0 {
            return Err(PackageInstallTransactionFailure::internal(
                "Package install AppData source returned generation zero",
            ));
        }
        if data_app_root.storage_generation() != storage_generation {
            return Err(PackageInstallTransactionFailure::internal(format!(
                "Storage data-app layout generation {} disagrees with AppData generation {storage_generation}",
                data_app_root.storage_generation()
            )));
        }
        let requires_incremental = leaves
            .iter()
            .any(|leaf| leaf.session.params.dataLoaderType == DATA_LOADER_INCREMENTAL);
        self.native_libraries
            .ensure_ready(requires_incremental)
            .map_err(|error| {
                PackageInstallTransactionFailure::internal(format!(
                    "Package install native-library effects became unavailable: {error}"
                ))
            })?;
        let privacy_safety_label_notifications_enabled = self
            .post_commit_facts
            .capture_privacy_safety_label_notifications_enabled()
            .map_err(|error| {
                PackageInstallTransactionFailure::internal(format!(
                    "Package post-install DeviceConfig fact is unavailable: {error}"
                ))
            })?;

        self.snapshot_authority.with_install_lock(|| {
            // Storage's generation must still name this exact volume at the first Package
            // mutation boundary.  The source is an owner-local projection; it may not perform a
            // Binder lookup while Package holds mInstallLock.
            if !self.data_app_root.is_current(&data_app_root).map_err(|error| {
                PackageInstallTransactionFailure::internal(format!(
                    "Package install Storage data-app root revalidation failed: {error}"
                ))
            })? {
                return Err(PackageInstallTransactionFailure::internal(
                    "Package install Storage data-app root changed before Package mutation",
                ));
            }
            let current_storage_generation = self.storage.ensure_ready().map_err(|error| {
                PackageInstallTransactionFailure::internal(format!(
                    "Package install AppData source revalidation failed: {error}"
                ))
            })?;
            if current_storage_generation != storage_generation {
                return Err(PackageInstallTransactionFailure::internal(format!(
                    "Package install AppData generation changed from {storage_generation} to {current_storage_generation} before mutation"
                )));
            }
            if data_app_root.storage_generation() != current_storage_generation {
                return Err(PackageInstallTransactionFailure::internal(format!(
                    "Storage data-app layout generation {} disagrees with current AppData generation {current_storage_generation}",
                    data_app_root.storage_generation()
                )));
            }
            self.post_commit_facts.ensure_ready().map_err(|error| {
                PackageInstallTransactionFailure::internal(format!(
                    "Package post-install fact source became unavailable: {error}"
                ))
            })?;
            let platform_debuggable = self.platform_facts.platform_debuggable().map_err(|error| {
                PackageInstallTransactionFailure::internal(format!(
                    "Package install platform debuggable fact became unavailable: {error}"
                ))
            })?;
            let published = match self
                .snapshot_authority
                .with_next_install_snapshot_transaction(|transaction| {
                    self.prepare_and_publish(
                        transaction,
                        sessions,
                        &leaves,
                        &data_app_root,
                        current_storage_generation,
                        platform_debuggable,
                        privacy_safety_label_notifications_enabled,
                    )
                }) {
                    Ok(published) => published,
                    Err(PackageInstallCoreFailure::Before(error)) => return Err(error),
                    Err(PackageInstallCoreFailure::Committed(prefix)) => return Err(
                        PackageInstallTransactionFailure::Original(finish_committed_install_prefix(prefix))),
                };
            self.finish_published_transaction(published, sessions)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_and_publish(
        &self,
        transaction: &mut PackageInstallSnapshotTransaction<'_>,
        sessions: &SessionSetWork,
        leaves: &[PackageInstallLeaf<'_>],
        data_app_root: &PackageInstallDataAppRoot,
        storage_generation: u64,
        platform_debuggable: bool,
        privacy_safety_label_notifications_enabled: bool,
    ) -> Result<PublishedPackageInstallCore, PackageInstallCoreFailure> {
        let user_id = leaf_user_id(leaves)?;
        let prepared = {
            let active_manifests = transaction
                .active_manifests()
                .map_err(PackageInstallTransactionFailure::internal)?;
            let disabled_system_manifests = transaction
                .disabled_system_manifests()
                .map_err(PackageInstallTransactionFailure::internal)?;
            let user_state = transaction
                .user_state(user_id)
                .map_err(PackageInstallTransactionFailure::internal)?;
            let installed_manifests =
                InstalledManifestSnapshot::new(active_manifests, disabled_system_manifests);
            leaves
                .iter()
                .map(|leaf| {
                    prepare_install(
                        install_request_from_session(leaf.session, leaf.stage_path.clone())?,
                        transaction.settings(),
                        installed_manifests,
                        user_state,
                        transaction.features(),
                        FRAMEWORK_RES_APK,
                        platform_debuggable,
                    )
                    .map_err(PackageInstallTransactionFailure::from_install)
                })
                .collect::<Result<Vec<_>, _>>()?
        };
        let domain_set_ids = PackageInstallDomainSetIdAdapter {
            source: Arc::clone(&self.domain_set_ids),
        };
        let now_millis = current_wall_clock_millis()?;
        let batch = reconcile_installs(
            prepared,
            transaction.settings(),
            transaction
                .shared_libraries()
                .map_err(PackageInstallTransactionFailure::internal)?,
            &domain_set_ids,
            data_app_root.path(),
            now_millis,
        )
        .map_err(PackageInstallTransactionFailure::from_install)?;
        ensure_batch_matches_leaves(&batch, leaves)?;

        transaction
            .apply_reconciled_metadata(&batch, user_id)
            .map_err(PackageInstallTransactionFailure::internal)?;
        let transaction_token = self.next_transaction_token()?;
        let domain_operations = domain_install_operations(transaction, &batch)?;
        let domain = self
            .domain_settings
            .prepare_package_install_settings_transaction(domain_operations)
            .map_err(|error| {
                match error {
                    PackageDomainVerificationInstallFailure::Existing(message) =>
                        PackageInstallTransactionFailure::internal(format!(
                            "DomainVerification prepare install transaction failed: {message}")),
                    PackageDomainVerificationInstallFailure::Original(failure) =>
                        PackageInstallTransactionFailure::Original(failure),
                }
            })?;
        validate_domain_install_transaction(domain.as_ref(), &batch)?;

        let permission_raw = build_permission_raw_batch(
            transaction,
            sessions,
            leaves,
            &batch,
            transaction.generation(),
            transaction_token,
            self.permission_app_ops.as_ref(),
        )?;
        self.permission_readiness.ensure_ready().map_err(|error| {
            PackageInstallTransactionFailure::internal(format!(
                "Package install Permission participant became unavailable before prepare: {error}"
            ))
        })?;
        let permission = self
            .permission
            .prepare_batch(sessions, permission_raw)
            .map_err(|error| {
                PackageInstallTransactionFailure::internal(format!(
                    "Permission prepare install batch failed: {error}"
                ))
            })?;
        let permission_runtime =
            permission_runtime_info(&batch, permission.package_list_projection())?;
        let seinfo = build_install_seinfo(
            &batch,
            transaction.settings(),
            transaction
                .active_manifests()
                .map_err(PackageInstallTransactionFailure::internal)?,
            self.seinfo.as_ref(),
        )
        .map_err(PackageInstallTransactionFailure::from_install)?;
        let runtime_info = build_install_runtime_info(&batch, &permission_runtime, &seinfo)
            .map_err(PackageInstallTransactionFailure::from_install)?;
        let abi_inputs = install_abi_inputs(leaves, &batch)?;
        let native_library_inspector = CxxNativeLibraryHelper;
        let prepared_abis = prepare_install_abis(
            &batch,
            transaction.settings(),
            &abi_inputs,
            self.abi_environment.as_ref(),
            &native_library_inspector,
        )
        .map_err(PackageInstallTransactionFailure::from_install)?;

        let mut applied_abis = Vec::with_capacity(prepared_abis.len());
        for prepared_abi in prepared_abis {
            let applied = prepared_abi
                .apply(self.native_libraries.effects())
                .map_err(|error| {
                    let code = match error.kind() {
                        PackageAbiErrorKind::IncompatibleAbi => INSTALL_FAILED_NO_MATCHING_ABIS,
                        PackageAbiErrorKind::InvalidApk => INSTALL_FAILED_INVALID_APK,
                        PackageAbiErrorKind::InvalidContract
                        | PackageAbiErrorKind::NativeLibraryEffect
                        | PackageAbiErrorKind::Rollback => INSTALL_FAILED_INTERNAL_ERROR,
                    };
                    PackageInstallTransactionFailure::Reported {
                        code,
                        message: format!("Package ABI apply failed: {error}"),
                    }
                })?;
            applied_abis.push(applied);
        }
        let abi_projections = applied_abis
            .iter()
            .map(|applied| applied.projection().clone())
            .collect::<Vec<_>>();
        transaction
            .apply_reconciled_runtime(&batch, &abi_projections, &runtime_info)
            .map_err(PackageInstallTransactionFailure::internal)?;
        let storage_requests = build_post_commit_app_data_requests(
            transaction,
            &batch,
            &abi_projections,
            &runtime_info,
        )?;
        let post_commit_request = post_commit_facts_request(
            transaction,
            sessions.root_session_id,
            leaves,
            &batch,
            privacy_safety_label_notifications_enabled,
        )?;
        let incremental_final_paths = incremental_final_paths(leaves, &batch)?;

        let commit_outcome = transaction
            .commit_prepared_install_filesystem(
                &batch,
                user_id,
                domain.post_install_settings_fragments(),
            );
        if let Err(error) = commit_outcome {
            if error.is_durable_commit() {
                // Only InstallError::journal can issue this fact, with its same
                // owned original. The transaction already published its live prefix.
                let original = error.original_failure()
                    .expect("durable journal error always retains its original").clone();
                return Err(PackageInstallCoreFailure::Committed(CommittedInstallPrefix {
                    original, applied_abis, permission, domain,
                }));
            }
            return Err(PackageInstallTransactionFailure::from_install(error).into());
        }
        let persisted_permission = match permission.commit() {
            Ok(persisted) => persisted,
            Err(failure) => {
                // The outer Package write is already durable.  Do not let `AppliedPackageAbi`
                // drop and roll back files which now belong to that durable candidate.
                commit_applied_abis(applied_abis);
                let recovery = self
                    .permission_failure_sink
                    .retain_permission_persistence_failure(
                        sessions.root_session_id,
                        transaction.generation(),
                        transaction_token,
                        failure,
                    );
                return Err(PackageInstallTransactionFailure::internal(match recovery {
                    Ok(()) => "Package Settings committed but Permission persistence failed; the exact Permission recovery receipt was retained and install remains fail-closed".to_owned(),
                    Err(error) => format!(
                        "Package Settings committed but Permission persistence failed and its recovery receipt could not be retained: {error}"
                    ),
                }).into());
            }
        };
        if let Err(error) = transaction.publish() {
            // This should be unreachable after the prevalidated durable commit, but Package must
            // fail-stop rather than roll back its now-authoritative code/settings files.
            commit_applied_abis(applied_abis);
            return Err(PackageInstallTransactionFailure::internal(format!(
                "Package durable install could not publish its live snapshot: {error}"
            )).into());
        }
        Ok(PublishedPackageInstallCore {
            applied_abis,
            permission: persisted_permission,
            domain,
            storage_generation,
            storage_requests,
            incremental_final_paths,
            post_commit_request,
        })
    }

    fn finish_published_transaction(
        &self,
        published: PublishedPackageInstallCore,
        sessions: &SessionSetWork,
    ) -> Result<PackageInstallTransaction, PackageInstallTransactionFailure> {
        commit_applied_abis(published.applied_abis);
        // Package files and the live snapshot are already authoritative. Attempt both sibling
        // owner acknowledgements even when the first fails: dropping Permission's committed
        // token merely because Domain failed would strand the installed Package with stale live
        // permission state. Post-install effects remain fail-closed until both owners confirm.
        let mut acknowledgement_errors = Vec::new();
        let mut domain_original = None;
        if let Err(error) = published.domain.acknowledge() {
            match error {
                PackageDomainVerificationInstallFailure::Existing(message) =>
                    acknowledgement_errors.push(format!("DomainVerification acknowledgement failed: {message}")),
                PackageDomainVerificationInstallFailure::Original(failure) => domain_original = Some(failure),
            }
        }
        if let Err(error) = published.permission.acknowledge() {
            for diagnostic in acknowledgement_errors {
                log::error!("{diagnostic}");
            }
            let error = match domain_original {
                Some(domain) => native_framework::native_throwable_sdk::suppress_close(error, domain),
                None => error,
            };
            return Err(PackageInstallTransactionFailure::Original(error));
        }
        if let Some(failure) = domain_original {
            return Err(PackageInstallTransactionFailure::Original(failure));
        }
        if !acknowledgement_errors.is_empty() {
            return Err(PackageInstallTransactionFailure::internal(format!(
                "Package was published but sibling owner acknowledgement failed: {}",
                acknowledgement_errors.join("; ")
            )));
        }
        let incremental =
            PackageIncrementalFinalization::from_sessions(sessions).map_err(|error| {
                PackageInstallTransactionFailure::internal(format!(
                    "Package published an invalid Incremental capability set: {error}"
                ))
            })?;
        let post_commit = PackageInstallPostCommitCoordinator::new(
            self.storage.clone(),
            Arc::clone(&self.native_libraries),
        );
        let request = published.post_commit_request.clone();
        let broadcast_inputs = post_commit
            .finish(
                published.storage_generation,
                &published.storage_requests,
                incremental,
                &published.incremental_final_paths,
                |readiness| {
                    let inputs = self
                        .post_commit_facts
                        .build_post_commit_broadcasts(request.clone(), readiness)?;
                    validate_post_commit_broadcast_inputs(&request, readiness, &inputs)?;
                    Ok(inputs)
                },
            )
            .map_err(|error| {
                PackageInstallTransactionFailure::internal(format!(
                    "Package post-commit AppData/Incremental work failed: {error}"
                ))
            })?;
        let outcomes =
            post_commit_leaf_outcomes(&published.post_commit_request, &broadcast_inputs)?;
        PackageInstallTransaction::new(
            published.post_commit_request.root_session_id,
            outcomes,
            broadcast_inputs,
        )
        .map_err(PackageInstallTransactionFailure::internal)
    }

    fn next_transaction_token(&self) -> Result<u64, PackageInstallTransactionFailure> {
        let previous = self.next_transaction_token.fetch_add(1, Ordering::AcqRel);
        previous
            .checked_add(1)
            .filter(|token| *token != 0)
            .ok_or_else(|| {
                PackageInstallTransactionFailure::internal(
                    "Package install transaction token space is exhausted",
                )
            })
    }
}

impl PackageInstallTransactionExecutor for NativePackageInstallTransactionExecutor {
    fn ensure_ready(&self) -> Result<(), String> {
        self.ensure_dependencies_ready()
    }

    fn execute_session(
        &self,
        sessions: SessionSetWork,
        restoring_staged_session: bool,
        completion: Box<dyn FnOnce(Result<PackageInstallTransaction, (i32, String)>) + Send>,
    ) -> Result<(), CallbackFailure> {
        let result = match self.execute_on_package_handler(&sessions, restoring_staged_session) {
            Ok(transaction) => Ok(transaction),
            Err(PackageInstallTransactionFailure::Reported { code, message }) => Err((code, message)),
            // Original unchecked Throwable/native failure escapes only after the
            // transaction's snapshot/install guards have retired. Do not run
            // install completion, POST_INSTALL or observer callbacks on this exit.
            Err(PackageInstallTransactionFailure::Original(original)) => return Err(original),
        };
        // Sole normal/reported-result completion, still on the exact PackageHandler.
        completion(result);
        Ok(())
    }
}

fn package_install_leaves(
    sessions: &SessionSetWork,
    restoring_staged_session: bool,
) -> Result<Vec<PackageInstallLeaf<'_>>, PackageInstallTransactionFailure> {
    validate_session_set(sessions, restoring_staged_session)
        .map_err(PackageInstallTransactionFailure::session_invalid)?;
    let root = sessions
        .sessions
        .first()
        .expect("validated Package install session set has a root");
    if root.params.multiPackage
        && (root.params.dataLoaderType != DATA_LOADER_NONE
            || root.incremental_finalization.is_some())
    {
        return Err(PackageInstallTransactionFailure::session_invalid(
            "ordinary Package multi-package root carries a DataLoader/Incremental capability",
        ));
    }
    let mut leaves = Vec::with_capacity(sessions.sessions.len());
    for (index, session) in sessions.sessions.iter().enumerate() {
        if session.params.installFlags & INSTALL_APEX != 0 {
            return Err(PackageInstallTransactionFailure::session_invalid(format!(
                "Package APK install executor received APEX-owned session {}",
                session.session_id
            )));
        }
        if !restoring_staged_session
            && (session.params.installFlags & INSTALL_ENABLE_ROLLBACK != 0
                || session.params.installReason == INSTALL_REASON_ROLLBACK)
        {
            return Err(PackageInstallTransactionFailure::session_invalid(format!(
                "ordinary Package install executor received rollback-owned session {}",
                session.session_id
            )));
        }
        if session.params.installFlags & INSTALL_ALL_USERS != 0 {
            return Err(PackageInstallTransactionFailure::session_invalid(format!(
                "ordinary Package install session {} requires the User-owned all-users install target transaction",
                session.session_id
            )));
        }
        if index == 0 && root.params.multiPackage {
            continue;
        }
        let stage_path = verification_stage_path(session)
            .map_err(PackageInstallTransactionFailure::session_invalid)?;
        leaves.push(PackageInstallLeaf {
            session,
            stage_path,
        });
    }
    if leaves.is_empty() {
        return Err(PackageInstallTransactionFailure::session_invalid(
            "ordinary Package install session set has no package leaves",
        ));
    }
    Ok(leaves)
}

fn common_install_volume_uuid(
    leaves: &[PackageInstallLeaf<'_>],
) -> Result<Option<String>, PackageInstallTransactionFailure> {
    let first = leaves.first().ok_or_else(|| {
        PackageInstallTransactionFailure::session_invalid(
            "ordinary Package install has no package leaves",
        )
    })?;
    let volume_uuid = first.session.params.volumeUuid.clone();
    if matches!(volume_uuid.as_deref(), Some("")) {
        return Err(PackageInstallTransactionFailure::session_invalid(
            "ordinary Package install has an empty volume UUID",
        ));
    }
    if leaves.iter().skip(1).any(|leaf| {
        leaf.session.params.volumeUuid != volume_uuid
            || matches!(leaf.session.params.volumeUuid.as_deref(), Some(""))
    }) {
        return Err(PackageInstallTransactionFailure::session_invalid(
            "ordinary multi-package install spans Storage volumes",
        ));
    }
    Ok(volume_uuid)
}

fn leaf_user_id(
    leaves: &[PackageInstallLeaf<'_>],
) -> Result<u32, PackageInstallTransactionFailure> {
    let first = leaves.first().ok_or_else(|| {
        PackageInstallTransactionFailure::session_invalid(
            "ordinary Package install has no package leaves",
        )
    })?;
    let user_id = u32::try_from(first.session.user_id).map_err(|_| {
        PackageInstallTransactionFailure::session_invalid(format!(
            "ordinary Package install has invalid user {}",
            first.session.user_id
        ))
    })?;
    if leaves
        .iter()
        .any(|leaf| leaf.session.user_id != first.session.user_id)
    {
        return Err(PackageInstallTransactionFailure::session_invalid(
            "ordinary multi-package install spans Android users",
        ));
    }
    Ok(user_id)
}

fn install_request_from_session(
    session: &SessionInstallWork,
    stage_code_path: PathBuf,
) -> Result<InstallRequest, PackageInstallTransactionFailure> {
    if matches!(session.params.volumeUuid.as_deref(), Some("")) {
        return Err(PackageInstallTransactionFailure::session_invalid(format!(
            "Package install session {} has an empty volume UUID",
            session.session_id
        )));
    }
    let required_installed_version_code = match session.params.requiredInstalledVersionCode {
        VERSION_CODE_HIGHEST => None,
        value if value < 0 => {
            return Err(PackageInstallTransactionFailure::session_invalid(format!(
                "Package install session {} has invalid required installed version {value}",
                session.session_id
            )))
        }
        value => Some(value),
    };
    let install_flags = session.params.installFlags;
    Ok(InstallRequest {
        stage_code_path,
        volume_uuid: session.params.volumeUuid.clone(),
        user_id: u32::try_from(session.user_id).map_err(|_| {
            PackageInstallTransactionFailure::session_invalid(format!(
                "Package install session {} has invalid user {}",
                session.session_id, session.user_id
            ))
        })?,
        installer_package: session.installer_package.clone(),
        initiating_package: session.initiating_package.clone(),
        update_owner_package: session.update_owner_package.clone(),
        required_installed_version_code,
        flags: InstallFlags {
            replace_existing: install_flags & INSTALL_REPLACE_EXISTING != 0,
            allow_test: install_flags & INSTALL_ALLOW_TEST != 0,
            instant_app: install_flags & INSTALL_INSTANT_APP != 0,
            full_app: install_flags & INSTALL_FULL_APP != 0,
            virtual_preload: install_flags & INSTALL_VIRTUAL_PRELOAD != 0,
            staged: session.params.staged,
            rollback: session.params.installReason == INSTALL_REASON_ROLLBACK,
            request_downgrade: install_flags & INSTALL_REQUEST_DOWNGRADE != 0,
            allow_downgrade: install_flags & INSTALL_ALLOW_DOWNGRADE != 0,
            bypass_low_target_sdk: install_flags & INSTALL_BYPASS_LOW_TARGET_SDK_BLOCK != 0,
            external_storage: session.params.volumeUuid.is_some(),
            from_adb: install_flags & INSTALL_FROM_ADB != 0,
        },
    })
}

fn current_wall_clock_millis() -> Result<i64, PackageInstallTransactionFailure> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| {
            PackageInstallTransactionFailure::internal(format!(
                "Package install wall clock is before the Unix epoch: {error}"
            ))
        })?
        .as_millis();
    i64::try_from(millis).map_err(|_| {
        PackageInstallTransactionFailure::internal(
            "Package install wall clock exceeds Android millisecond range",
        )
    })
}

fn ensure_batch_matches_leaves(
    batch: &ReconciledInstallBatch,
    leaves: &[PackageInstallLeaf<'_>],
) -> Result<(), PackageInstallTransactionFailure> {
    if batch.installs().len() != leaves.len() {
        return Err(PackageInstallTransactionFailure::internal(
            "Package reconcile batch does not cover every PackageInstaller leaf",
        ));
    }
    for (install, leaf) in batch.installs().iter().zip(leaves) {
        if Some(install.package_name()) != leaf.session.package_name.as_deref() {
            return Err(PackageInstallTransactionFailure::internal(format!(
                "Package reconcile changed session {} package identity",
                leaf.session.session_id
            )));
        }
    }
    Ok(())
}

fn domain_install_operations(
    transaction: &PackageInstallSnapshotTransaction<'_>,
    batch: &ReconciledInstallBatch,
) -> Result<Vec<PackageDomainVerificationInstallOperation>, PackageInstallTransactionFailure> {
    batch
        .installs()
        .iter()
        .map(|install| {
            let package_name = install.package_name();
            let new_package = PackageDomainVerificationParsedInstallFacts {
                package: transaction
                    .working_domain_verification_package_facts(package_name)
                    .map_err(PackageInstallTransactionFailure::internal)?,
                version_code: install.manifest().version_code,
                target_sdk_version: install.manifest().target_sdk_version,
            };
            if !install.is_replacing() {
                return Ok(PackageDomainVerificationInstallOperation::NewPackage { new_package });
            }
            let previous = transaction
                .previous_package_install_facts(package_name)
                .map_err(PackageInstallTransactionFailure::internal)?;
            let old_package = PackageDomainVerificationParsedInstallFacts {
                package: transaction
                    .previous_domain_verification_package_facts(package_name)
                    .map_err(PackageInstallTransactionFailure::internal)?,
                version_code: previous.version_code(),
                target_sdk_version: previous.target_sdk_version(),
            };
            Ok(PackageDomainVerificationInstallOperation::UpdatePackage {
                old_package,
                new_package,
            })
        })
        .collect()
}

fn validate_domain_install_transaction(
    domain: &dyn PackageDomainVerificationInstallSettingsTransaction,
    batch: &ReconciledInstallBatch,
) -> Result<(), PackageInstallTransactionFailure> {
    let expected = batch
        .installs()
        .iter()
        .map(|install| install.package_name().to_owned())
        .collect::<Vec<_>>();
    if domain.package_names() != expected.as_slice() {
        return Err(PackageInstallTransactionFailure::internal(format!(
            "DomainVerification prepared install coverage {:?}, expected {expected:?}",
            domain.package_names()
        )));
    }
    if expected.iter().collect::<BTreeSet<_>>().len() != expected.len() {
        return Err(PackageInstallTransactionFailure::internal(
            "Package reconcile batch repeats a DomainVerification package",
        ));
    }
    Ok(())
}

fn is_absolute_normal_path(path: &Path) -> bool {
    let Some(path_text) = path.to_str() else {
        return false;
    };
    if path_text.contains("//") || path_text.contains("/./") || path_text.ends_with("/.") {
        return false;
    }
    let mut components = path.components();
    matches!(components.next(), Some(Component::RootDir))
        && components.next().is_some()
        && components.all(|component| matches!(component, Component::Normal(_)))
}

fn permission_identity(
    package: &PackagePermissionSnapshot,
) -> Result<PermissionPackageIdentity, PackageInstallTransactionFailure> {
    match package.shared_user_name() {
        Some(shared_user_name) => PermissionPackageIdentity::shared(
            package.package_name(),
            package.app_id(),
            shared_user_name,
        ),
        None => PermissionPackageIdentity::package(package.package_name(), package.app_id()),
    }
    .map_err(|error| {
        PackageInstallTransactionFailure::internal(format!(
            "Package Permission identity for {:?} is invalid: {error}",
            package.package_name()
        ))
    })
}

fn permission_uid_member(
    package: &PackagePermissionSnapshot,
) -> PermissionPackageInstallRawUidMemberFacts {
    PermissionPackageInstallRawUidMemberFacts {
        package_name: package.package_name().to_owned(),
        app_id: package.app_id(),
        shared_user_name: package.shared_user_name().map(str::to_owned),
        target_sdk_version: package.target_sdk_version(),
        instant_app: package.instant_app(),
        requested_permissions: package.requested_permissions().to_vec(),
    }
}

fn permission_install_params(
    session: &SessionInstallWork,
    package: &PackagePermissionSnapshot,
    app_ops: &dyn PackageInstallPermissionAppOpsSource,
) -> Result<PermissionInstallParams, PackageInstallTransactionFailure> {
    let requested_permissions = package
        .requested_permissions()
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>();
    if requested_permissions.len() != package.requested_permissions().len() {
        return Err(PackageInstallTransactionFailure::internal(format!(
            "Package {:?} manifest repeats a requested permission",
            package.package_name()
        )));
    }

    let mut permission_states = BTreeMap::new();
    if session.params.installFlags & INSTALL_GRANT_ALL_REQUESTED_PERMISSIONS != 0 {
        for permission_name in &requested_permissions {
            permission_states.insert(permission_name.clone(), PermissionInstallerState::Granted);
        }
    } else {
        for permission_name in &session.params.grantedPermissions {
            insert_permission_installer_state(
                &mut permission_states,
                &requested_permissions,
                permission_name,
                PermissionInstallerState::Granted,
                session.session_id,
            )?;
        }
        for permission_name in &session.params.deniedPermissions {
            insert_permission_installer_state(
                &mut permission_states,
                &requested_permissions,
                permission_name,
                PermissionInstallerState::Denied,
                session.session_id,
            )?;
        }
    }

    let allowlisted_restricted_permissions =
        if session.params.installFlags & INSTALL_ALL_WHITELIST_RESTRICTED_PERMISSIONS != 0 {
            requested_permissions.clone()
        } else {
            session
                .params
                .whitelistedRestrictedPermissions
                .iter()
                .map(|permission_name| {
                    if requested_permissions.contains(permission_name) {
                        Ok(permission_name.clone())
                    } else {
                        Err(PackageInstallTransactionFailure::session_invalid(format!(
                            "Package install session {} allowlists non-requested permission {:?}",
                            session.session_id, permission_name
                        )))
                    }
                })
                .collect::<Result<BTreeSet<_>, _>>()?
        };
    let installer_changeable_app_ops = app_ops
        .installer_changeable_app_ops(package.package_name(), &permission_states)
        .map_err(PackageInstallTransactionFailure::Original)?;
    let expected_app_ops = permission_states
        .iter()
        .filter_map(|(permission_name, state)| {
            (*state != PermissionInstallerState::Default
                && permission_name == USE_FULL_SCREEN_INTENT)
                .then_some(permission_name.clone())
        })
        .collect::<BTreeSet<_>>();
    if installer_changeable_app_ops
        .keys()
        .cloned()
        .collect::<BTreeSet<_>>()
        != expected_app_ops
    {
        return Err(PackageInstallTransactionFailure::internal(format!(
            "Permission/AppOps mappings for {:?} do not exactly cover installer-changeable permissions {expected_app_ops:?}",
            package.package_name()
        )));
    }

    Ok(PermissionInstallParams {
        allowlisted_restricted_permissions,
        permission_states,
        installer_changeable_app_ops,
        auto_revoke_permissions_mode: session.params.autoRevokePermissionsMode,
    })
}

fn insert_permission_installer_state(
    states: &mut BTreeMap<String, PermissionInstallerState>,
    requested_permissions: &BTreeSet<String>,
    permission_name: &str,
    state: PermissionInstallerState,
    session_id: i32,
) -> Result<(), PackageInstallTransactionFailure> {
    if !requested_permissions.contains(permission_name) {
        return Err(PackageInstallTransactionFailure::session_invalid(format!(
            "Package install session {session_id} selects non-requested permission {permission_name:?}"
        )));
    }
    if let Some(previous) = states.get(permission_name) {
        if *previous == state {
            // PackageInstaller stores these as lists, while Permission consumes a map. Preserve
            // API-34's effective state by collapsing a repeated identical entry rather than
            // inventing a second permission transition.
            return Ok(());
        }
        return Err(PackageInstallTransactionFailure::session_invalid(format!(
            "Package install session {session_id} grants and denies {permission_name:?}"
        )));
    }
    states.insert(permission_name.to_owned(), state);
    Ok(())
}

fn permission_user_facts(
    transaction: &PackageInstallSnapshotTransaction<'_>,
    user_id: u32,
    package_name: &str,
    app_id: u32,
    previous_app_id: Option<u32>,
) -> Result<PermissionPackageInstallRawUserFacts, PackageInstallTransactionFailure> {
    let packages = transaction
        .working_permission_packages_for_install(user_id)
        .map_err(PackageInstallTransactionFailure::internal)?;
    let post_commit_package_identities = packages
        .iter()
        .map(permission_identity)
        .collect::<Result<Vec<_>, _>>()?;
    let current_uid_packages = packages
        .iter()
        .filter(|package| package.app_id() == app_id)
        .map(permission_uid_member)
        .collect::<Vec<_>>();
    if !current_uid_packages
        .iter()
        .any(|member| member.package_name == package_name)
    {
        return Err(PackageInstallTransactionFailure::internal(format!(
            "unpublished Package generation omits {:?} from user {user_id} appId {app_id}",
            package_name
        )));
    }
    let previous_uid_survivor_packages = previous_app_id
        .map(|previous_app_id| {
            packages
                .iter()
                .filter(|package| package.app_id() == previous_app_id)
                .map(permission_uid_member)
                .collect()
        })
        .unwrap_or_default();
    Ok(PermissionPackageInstallRawUserFacts {
        user_id,
        current_uid_packages,
        previous_uid_survivor_packages,
        post_commit_package_identities,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_permission_raw_batch(
    transaction: &PackageInstallSnapshotTransaction<'_>,
    _sessions: &SessionSetWork,
    leaves: &[PackageInstallLeaf<'_>],
    batch: &ReconciledInstallBatch,
    package_generation: u64,
    package_transaction_token: u64,
    app_ops: &dyn PackageInstallPermissionAppOpsSource,
) -> Result<PermissionPackageInstallRawBatchRequest, PackageInstallTransactionFailure> {
    if package_generation == 0 || package_transaction_token == 0 {
        return Err(PackageInstallTransactionFailure::internal(
            "Package attempted Permission preparation with a zero generation or transaction token",
        ));
    }
    if batch.installs().len() != leaves.len() {
        return Err(PackageInstallTransactionFailure::internal(
            "Package Permission preparation does not cover the reconciled install batch",
        ));
    }
    let mut expected_package_names = Vec::with_capacity(leaves.len());
    let mut raw_leaves = Vec::with_capacity(leaves.len());
    for (leaf, install) in leaves.iter().zip(batch.installs()) {
        let package_name = install.package_name();
        if leaf.session.package_name.as_deref() != Some(package_name) {
            return Err(PackageInstallTransactionFailure::internal(format!(
                "Package Permission preparation changed session {} package identity",
                leaf.session.session_id
            )));
        }
        let user_id = u32::try_from(leaf.session.user_id).map_err(|_| {
            PackageInstallTransactionFailure::session_invalid(format!(
                "Package Permission session {} has invalid user {}",
                leaf.session.session_id, leaf.session.user_id
            ))
        })?;
        let new_package_generation = transaction
            .working_permission_raw_snapshot_for_install(package_name, user_id)
            .map_err(PackageInstallTransactionFailure::internal)?;
        let new_package = new_package_generation.target_package().ok_or_else(|| {
            PackageInstallTransactionFailure::internal(format!(
                "unpublished Package generation omits Permission target {:?} for user {user_id}",
                package_name
            ))
        })?;
        if new_package.app_id() != install.app_id()
            || new_package.package_name() != package_name
            || new_package.user_id() != user_id
        {
            return Err(PackageInstallTransactionFailure::internal(format!(
                "unpublished Permission target identity disagrees with reconciled {:?}",
                package_name
            )));
        }

        let (kind, previous_package_generation, previous_app_id) = if install.is_replacing() {
            let previous: PackageInstallPreviousPackageFacts = transaction
                .previous_package_install_facts(package_name)
                .map_err(PackageInstallTransactionFailure::internal)?;
            let raw = transaction
                .previous_permission_raw_snapshot_for_install(package_name, user_id)
                .map_err(PackageInstallTransactionFailure::internal)?;
            let old_app_id = transaction
                .previous_package_app_id(package_name)
                .ok_or_else(|| {
                    PackageInstallTransactionFailure::internal(format!(
                        "replacing Package {:?} has no live appId",
                        package_name
                    ))
                })?;
            let previous_app_id = (old_app_id != install.app_id()).then_some(old_app_id);
            let kind = if install.manifest().version_code < previous.version_code() {
                PermissionInstallKind::Downgrade
            } else {
                PermissionInstallKind::Update
            };
            (kind, Some(raw), previous_app_id)
        } else {
            (PermissionInstallKind::NewInstall, None, None)
        };
        let users = vec![permission_user_facts(
            transaction,
            user_id,
            package_name,
            install.app_id(),
            previous_app_id,
        )?];
        let mut install_user_ids = BTreeSet::new();
        install_user_ids.insert(user_id);
        let params = permission_install_params(leaf.session, new_package, app_ops)?;
        expected_package_names.push(package_name.to_owned());
        raw_leaves.push(PermissionPackageInstallRawRequest {
            package_generation,
            package_transaction_token,
            kind,
            new_package_generation,
            previous_package_generation,
            previous_app_id,
            users,
            install_user_ids,
            params,
        });
    }
    if expected_package_names.iter().collect::<BTreeSet<_>>().len() != expected_package_names.len()
    {
        return Err(PackageInstallTransactionFailure::internal(
            "Package Permission preparation repeats a reconciled package",
        ));
    }
    Ok(PermissionPackageInstallRawBatchRequest {
        package_generation,
        package_transaction_token,
        expected_package_names,
        leaves: raw_leaves,
    })
}

fn permission_runtime_info(
    batch: &ReconciledInstallBatch,
    projections: &BTreeMap<String, PermissionPackageListRuntimeProjection>,
) -> Result<Vec<InstallPermissionRuntimeInfo>, PackageInstallTransactionFailure> {
    if projections.len() != batch.installs().len() {
        return Err(PackageInstallTransactionFailure::internal(
            "Permission packages.list projection does not cover the reconciled Package batch",
        ));
    }
    let mut result = Vec::with_capacity(batch.installs().len());
    for install in batch.installs() {
        let projection = projections.get(install.package_name()).ok_or_else(|| {
            PackageInstallTransactionFailure::internal(format!(
                "Permission packages.list projection omits {:?}",
                install.package_name()
            ))
        })?;
        if projection.app_id() != install.app_id() {
            return Err(PackageInstallTransactionFailure::internal(format!(
                "Permission packages.list appId disagrees for {:?}",
                install.package_name()
            )));
        }
        result.push(InstallPermissionRuntimeInfo {
            package_name: install.package_name().to_owned(),
            app_id: projection.app_id(),
            gids: projection.serialized_gids().to_vec(),
        });
    }
    Ok(result)
}

fn install_abi_inputs(
    leaves: &[PackageInstallLeaf<'_>],
    batch: &ReconciledInstallBatch,
) -> Result<Vec<InstallAbiInput>, PackageInstallTransactionFailure> {
    if leaves.len() != batch.installs().len() {
        return Err(PackageInstallTransactionFailure::internal(
            "Package ABI preparation does not cover the reconciled install batch",
        ));
    }
    leaves
        .iter()
        .zip(batch.installs())
        .map(|(leaf, install)| {
            if leaf.session.package_name.as_deref() != Some(install.package_name()) {
                return Err(PackageInstallTransactionFailure::internal(format!(
                    "Package ABI preparation changed session {} package identity",
                    leaf.session.session_id
                )));
            }
            let cpu_abi_override = leaf.session.params.abiOverride.clone();
            if matches!(cpu_abi_override.as_deref(), Some("")) {
                return Err(PackageInstallTransactionFailure::session_invalid(format!(
                    "Package install session {} has an empty ABI override",
                    leaf.session.session_id
                )));
            }
            let is_incremental = leaf.session.params.dataLoaderType == DATA_LOADER_INCREMENTAL;
            if is_incremental != leaf.session.incremental_finalization.is_some() {
                return Err(PackageInstallTransactionFailure::session_invalid(format!(
                    "Package install session {} changed Incremental capability state before ABI selection",
                    leaf.session.session_id
                )));
            }
            Ok(InstallAbiInput {
                package_name: install.package_name().to_owned(),
                prefer_32_bit_abi: install.manifest().use_32bit_abi,
                is_incremental,
                cpu_abi_override,
            })
        })
        .collect()
}

fn build_post_commit_app_data_requests(
    transaction: &PackageInstallSnapshotTransaction<'_>,
    batch: &ReconciledInstallBatch,
    abi: &[PackageAbiProjection],
    runtime_info: &[crate::native_package_state::install::InstallRuntimeInfo],
) -> Result<Vec<PostCommitAppDataRequest>, PackageInstallTransactionFailure> {
    if abi.len() != batch.installs().len() || runtime_info.len() != batch.installs().len() {
        return Err(PackageInstallTransactionFailure::internal(
            "Package AppData facts do not cover the reconciled install batch",
        ));
    }
    let user_ids = transaction.user_ids();
    if user_ids.is_empty() {
        return Err(PackageInstallTransactionFailure::internal(
            "Package install has no authoritative User projection for AppData",
        ));
    }
    let mut requests = Vec::with_capacity(batch.installs().len());
    for install in batch.installs() {
        let package_name = install.package_name();
        let abi = abi
            .iter()
            .find(|projection| projection.final_code_path() == install.final_code_path())
            .ok_or_else(|| {
                PackageInstallTransactionFailure::internal(format!(
                    "Package ABI projection omits final code path for {:?}",
                    package_name
                ))
            })?;
        let runtime_info = runtime_info
            .iter()
            .find(|info| info.package_name == package_name)
            .ok_or_else(|| {
                PackageInstallTransactionFailure::internal(format!(
                    "Package runtime projection omits AppData facts for {:?}",
                    package_name
                ))
            })?;
        let mut installed_users = Vec::new();
        for user_id in &user_ids {
            let packages = transaction
                .working_permission_packages_for_install(*user_id)
                .map_err(PackageInstallTransactionFailure::internal)?;
            if let Some(package) = packages
                .iter()
                .find(|package| package.package_name() == package_name)
            {
                if package.app_id() != install.app_id() {
                    return Err(PackageInstallTransactionFailure::internal(format!(
                        "Package AppData user projection appId disagrees for {:?} user {user_id}",
                        package_name
                    )));
                }
                installed_users.push(InstalledUserAppDataSpec {
                    user_id: *user_id,
                    instant_app: package.instant_app(),
                });
            }
        }
        if installed_users.is_empty() {
            return Err(PackageInstallTransactionFailure::internal(format!(
                "Package AppData user projection has no installed users for {:?}",
                package_name
            )));
        }
        requests.push(PostCommitAppDataRequest {
            package: PackageAppDataSpec {
                volume_uuid: install.volume_uuid().map(str::to_owned),
                package_name: package_name.to_owned(),
                app_id: install.app_id(),
                se_info: runtime_info.seinfo.clone(),
                target_sdk_version: install.manifest().target_sdk_version,
                uses_sdk_libraries: !install.manifest().uses_sdk_libraries.is_empty(),
                native_library_path_32: abi.primary_native_library_path_32().map(Path::to_path_buf),
                no_app_data_storage: install.manifest().no_app_data_storage,
            },
            installed_users,
        });
    }
    Ok(requests)
}

fn post_commit_facts_request(
    transaction: &PackageInstallSnapshotTransaction<'_>,
    root_session_id: i32,
    leaves: &[PackageInstallLeaf<'_>],
    batch: &ReconciledInstallBatch,
    privacy_safety_label_notifications_enabled: bool,
) -> Result<PackageInstallPostCommitFactsRequest, PackageInstallTransactionFailure> {
    let package_generation = transaction.generation();
    if package_generation == 0 || root_session_id <= 0 {
        return Err(PackageInstallTransactionFailure::internal(
            "Package post-install facts have an invalid generation or root session",
        ));
    }
    if leaves.len() != batch.installs().len() {
        return Err(PackageInstallTransactionFailure::internal(
            "Package post-install facts do not cover the reconciled install batch",
        ));
    }
    let mut facts = Vec::with_capacity(leaves.len());
    for (leaf, install) in leaves.iter().zip(batch.installs()) {
        if leaf.session.session_generation == 0
            || leaf.session.package_name.as_deref() != Some(install.package_name())
            || !is_absolute_normal_path(install.final_code_path())
        {
            return Err(PackageInstallTransactionFailure::internal(format!(
                "Package post-install facts are invalid for session {}",
                leaf.session.session_id
            )));
        }
        facts.push(PackageInstallCommittedLeafFacts {
            session_id: leaf.session.session_id,
            session_generation: leaf.session.session_generation,
            user_id: leaf.session.user_id,
            package_name: install.package_name().to_owned(),
            app_id: install.app_id(),
            replacing: install.is_replacing(),
            final_code_path: install.final_code_path().to_path_buf(),
            installer_package: leaf.session.installer_package.clone(),
            data_loader_type: leaf.session.params.dataLoaderType,
            kill_app: leaf.session.params.installFlags & INSTALL_DONT_KILL_APP == 0,
            virtual_preload: leaf.session.params.installFlags & INSTALL_VIRTUAL_PRELOAD != 0,
            transition: transaction
                .post_commit_transition_facts(install.package_name(), install.app_id())
                .map_err(PackageInstallTransactionFailure::internal)?,
        });
    }
    if facts
        .iter()
        .map(|fact| fact.session_id)
        .collect::<BTreeSet<_>>()
        .len()
        != facts.len()
        || facts
            .iter()
            .map(|fact| fact.package_name.as_str())
            .collect::<BTreeSet<_>>()
            .len()
            != facts.len()
    {
        return Err(PackageInstallTransactionFailure::internal(
            "Package post-install facts repeat a session or package",
        ));
    }
    Ok(PackageInstallPostCommitFactsRequest {
        package_generation,
        root_session_id,
        privacy_safety_label_notifications_enabled,
        leaves: facts,
    })
}

fn incremental_final_paths(
    leaves: &[PackageInstallLeaf<'_>],
    batch: &ReconciledInstallBatch,
) -> Result<BTreeMap<i32, String>, PackageInstallTransactionFailure> {
    if leaves.len() != batch.installs().len() {
        return Err(PackageInstallTransactionFailure::internal(
            "Package Incremental final paths do not cover the reconciled install batch",
        ));
    }
    let mut paths = BTreeMap::new();
    for (leaf, install) in leaves.iter().zip(batch.installs()) {
        let incremental = leaf.session.params.dataLoaderType == DATA_LOADER_INCREMENTAL;
        if incremental != leaf.session.incremental_finalization.is_some() {
            return Err(PackageInstallTransactionFailure::session_invalid(format!(
                "Package install session {} changed Incremental finalization capability state",
                leaf.session.session_id
            )));
        }
        if !incremental {
            continue;
        }
        let final_path = install
            .final_code_path()
            .to_str()
            .ok_or_else(|| {
                PackageInstallTransactionFailure::internal(format!(
                    "Package Incremental final path for session {} is not UTF-8",
                    leaf.session.session_id
                ))
            })?
            .to_owned();
        if paths.insert(leaf.session.session_id, final_path).is_some() {
            return Err(PackageInstallTransactionFailure::internal(
                "Package Incremental final paths repeat a session",
            ));
        }
    }
    Ok(paths)
}

fn commit_applied_abis(applied_abis: Vec<AppliedPackageAbi>) {
    for applied_abi in applied_abis {
        let commit = applied_abi.commit();
        for warning in commit.cleanup_warnings {
            log::warn!("Package ABI post-commit cleanup warning: {warning}");
        }
    }
}

fn validate_post_commit_broadcast_inputs(
    request: &PackageInstallPostCommitFactsRequest,
    readiness: PackageInstallPostCommitReadiness,
    inputs: &[PackageInstallPostCommitBroadcastInput],
) -> Result<(), String> {
    if inputs.len() != request.leaves.len() {
        return Err("Package post-install D03 facts do not cover every committed leaf".to_owned());
    }
    for (fact, input) in request.leaves.iter().zip(inputs) {
        if input.readiness != readiness
            || input.leaf.session_id != fact.session_id
            || input.leaf.package_name != fact.package_name
            || input.leaf.app_id != fact.app_id
            || input.leaf.broadcast_app_id != fact.app_id
            || input.installer.installer_package != fact.installer_package
            || input.installer.data_loader_type != fact.data_loader_type
            || input.behavior.no_kill_observer_dispatch.is_some()
        {
            return Err(format!(
                "Package post-install D03 facts disagree with committed session {}",
                fact.session_id
            ));
        }
        let replacing_kind = matches!(
            input.leaf.kind,
            PackageInstallBroadcastKind::Update | PackageInstallBroadcastKind::Downgrade
        );
        if replacing_kind != fact.replacing
            || matches!(
                input.leaf.kind,
                PackageInstallBroadcastKind::SystemPackageRestore
            )
        {
            return Err(format!(
                "ordinary Package install has an invalid D03 broadcast kind for session {}",
                fact.session_id
            ));
        }
        PackageInstallPostCommitBroadcastEvent::new(input.clone())?;
    }
    Ok(())
}

fn post_commit_leaf_outcomes(
    request: &PackageInstallPostCommitFactsRequest,
    inputs: &[PackageInstallPostCommitBroadcastInput],
) -> Result<Vec<PackageInstallLeafOutcome>, PackageInstallTransactionFailure> {
    if inputs.len() != request.leaves.len() {
        return Err(PackageInstallTransactionFailure::internal(
            "Package post-install broadcast inputs do not cover all leaf outcomes",
        ));
    }
    request
        .leaves
        .iter()
        .zip(inputs)
        .map(|(fact, input)| {
            let package_uid = i32::try_from(fact.app_id).map_err(|_| {
                PackageInstallTransactionFailure::internal(format!(
                    "Package appId {} for {:?} exceeds API-34 UID range",
                    fact.app_id, fact.package_name
                ))
            })?;
            Ok(PackageInstallLeafOutcome {
                session_id: fact.session_id,
                user_id: fact.user_id,
                package_name: fact.package_name.clone(),
                package_uid,
                replacing: fact.replacing,
                effective_kill_app: input.behavior.kill_app,
            })
        })
        .collect()
}

/// Concrete PackageHandler/post-install adapter over the real Package transaction executor.
///
/// It is deliberately private to the one composition function below: callers cannot substitute a
/// Handler, D03 callback cell, or transaction executor after the Package handoff has been
/// consumed.
struct PackageInstallSessionAuthorityAdapter {
    package_handler: PackageInstallHandlerExecutor,
    transaction_executor: Arc<dyn PackageInstallTransactionExecutor>,
    post_commit_effects: Arc<PackageInstallPostCommitEffects>,
}

impl PackageInstallSessionAuthorityAdapter {
    fn new(
        package_handler: PackageInstallHandlerExecutor,
        transaction_executor: Arc<dyn PackageInstallTransactionExecutor>,
        post_commit_effects: Arc<PackageInstallPostCommitEffects>,
    ) -> Self {
        Self {
            package_handler,
            transaction_executor,
            post_commit_effects,
        }
    }
}

impl PackageInstallSessionAuthority for PackageInstallSessionAuthorityAdapter {
    fn ensure_ready(&self) -> Result<(), String> {
        self.transaction_executor.ensure_ready()?;
        self.post_commit_effects.ensure_ready()
    }

    fn execute_session(
        &self,
        sessions: SessionSetWork,
        restoring_staged_session: bool,
        completion: PackageInstallAuthorityCompletion,
    ) -> Result<(), String> {
        self.ensure_ready()?;
        let transaction_executor = Arc::clone(&self.transaction_executor);
        let completion_handler = self.package_handler.clone();
        self.package_handler.post_fallible(move || {
            // The queue can remain alive while a late owner attachment disappears. Recheck on
            // PackageHandler before the executor can obtain Package's install/mutation locks.
            if let Err(error) = transaction_executor.ensure_ready() {
                completion(Err((
                    INSTALL_FAILED_INTERNAL_ERROR,
                    format!("Package install transaction became unavailable: {error}"),
                )));
                return Ok(());
            }
            transaction_executor.execute_session(
                sessions,
                restoring_staged_session,
                Box::new(move |result| {
                    // No-kill registration and POST_INSTALL must never run from a Storage,
                    // verifier, or Binder callback thread. Reject before the outer adapter can
                    // touch Package's process-local post-install state.
                    if !completion_handler.is_current_thread() {
                        completion(Err((
                            INSTALL_FAILED_INTERNAL_ERROR,
                            "Package install transaction completion escaped the PackageHandler"
                                .to_owned(),
                        )));
                        return;
                    }
                    completion(result);
                }),
            )
        })
    }

    fn dispatch_post_install(
        &self,
        events: Vec<PackageInstallPostCommitBroadcastEvent>,
    ) -> Result<(), String> {
        if !self.package_handler.is_current_thread() {
            return Err(
                "Package post-install dispatch escaped the PackageHandler transaction".to_owned(),
            );
        }
        self.post_commit_effects.ensure_ready()?;
        self.post_commit_effects.dispatch(&events)
    }
}

/// Production PackageInstaller environment input backed by Package's one live snapshot owner.
///
/// A fresh operation snapshot contains only its immutable Package generation, original Binder
/// caller UID, and an authority handle. Every fact query re-enters Package and rejects a changed
/// generation; neither this adapter nor PackageInstaller receives a registry copy.
pub struct NativePackageInstallerPackageEnvironmentSource {
    source: PackageInstallerSnapshotFactsSource,
}

impl NativePackageInstallerPackageEnvironmentSource {
    /// Consumes Package's exact-once constructor source.
    pub fn new(source: PackageInstallerSnapshotFactsSource) -> Self {
        Self { source }
    }

    /// Creates an operation snapshot bound to the original PackageInstaller Binder caller.
    pub fn fresh_snapshot_for_caller(
        &self,
        calling_uid: i32,
    ) -> Result<Arc<dyn PackageInstallerPackageSnapshot>, String> {
        let snapshot: Arc<dyn PackageInstallerPackageSnapshot> =
            Arc::new(NativePackageInstallerPackageSnapshot {
                facts: self.source.fresh_snapshot_for_caller(calling_uid)?,
            });
        Ok(snapshot)
    }

    /// Creates the Package-side D02 adapter for one committed-session broadcast handoff.
    ///
    /// This deliberately clones only the same live `PackageInstallerSnapshotFactsSource` held by
    /// this environment source. The adapter therefore shares its Package generation receipts and
    /// never receives a registry, a cached HOME target, or a replacement Resources generation.
    /// The caller supplies User's live profile-parent/unlock sources, Role's live HOME
    /// projection, and D03's receipt endpoint; this method does not wire AMS, BroadcastQueue,
    /// or system_server itself.
    pub fn session_commit_broadcast_projection_adapter(
        &self,
        user_environment: Arc<dyn crate::native_package_installer::PackageInstallerUserEnvironmentSource>,
        user_unlock_state: Arc<dyn UserUnlockStateSource>,
        default_home_role: crate::native_role_service::NativeDefaultHomeRoleProjection,
        consumer: Arc<dyn PackageInstallerSessionCommitBroadcastConsumer>,
    ) -> Arc<dyn PackageInstallerActivityManagerEffectsSource> {
        Arc::new(
            NativePackageInstallerSessionCommitBroadcastProjectionAdapter::new(
                self.source.clone(),
                user_environment,
                user_unlock_state,
                default_home_role,
                consumer,
            ),
        )
    }
}

struct NativePackageInstallerPackageSnapshot {
    facts: PackageInstallerSnapshotFacts,
}

impl PackageInstallerPackageSnapshot for NativePackageInstallerPackageSnapshot {
    fn receipt(&self) -> PackageInstallerPackageSnapshotReceipt {
        PackageInstallerPackageSnapshotReceipt::new(self.facts.generation())
            .expect("Package source rejects a zero snapshot generation")
    }

    fn is_caller_verifier(&self, uid: i32) -> Result<bool, String> {
        self.facts.is_caller_verifier(uid)
    }

    fn is_system_app_uid(&self, uid: i32) -> Result<bool, String> {
        self.facts.is_system_app_uid(uid)
    }

    fn packages_for_uid(&self, uid: i32) -> Result<Vec<String>, String> {
        self.facts.packages_for_uid(uid)
    }

    fn package_uid(&self, package_name: &str, user_id: i32) -> Result<i32, String> {
        self.facts.package_uid(package_name, user_id)
    }

    fn package_name_for_uid(&self, uid: i32) -> Result<Option<String>, String> {
        self.facts.package_name_for_uid(uid)
    }

    fn can_query_package(&self, uid: i32, package_name: &str) -> Result<bool, String> {
        self.facts.can_query_package(uid, package_name)
    }

    fn package_target_sdk(&self, package_name: &str, user_id: i32) -> Result<i32, String> {
        self.facts.package_target_sdk(package_name, user_id)
    }

    fn is_valid_constraint_package(
        &self,
        installer_package: &str,
        package_name: &str,
    ) -> Result<bool, String> {
        self.facts
            .is_valid_constraint_package(installer_package, package_name)
    }

    fn installed_package_placement(
        &self,
        package_name: &str,
    ) -> Result<Option<PackageInstallerInstalledPackagePlacement>, String> {
        self.facts
            .installed_package_placement(package_name)
            .map(|placement| {
                placement.map(|placement| PackageInstallerInstalledPackagePlacement {
                    system_app: placement.system_app(),
                    volume_uuid: placement.volume_uuid().map(str::to_owned),
                })
            })
    }

    fn installed_package_validation(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<Option<PackageInstallerInstalledValidationFacts>, String> {
        self.facts
            .installed_package_validation(package_name, user_id)?
            .map(|projection| {
                let (package_lite, signing_details) = projection.into_parts();
                PackageInstallerInstalledValidationFacts::new(
                    self.receipt(),
                    package_lite,
                    signing_details,
                )
            })
            .transpose()
    }
}

struct PackageInstallerCallbackComputer {
    original: crate::native_package_service::PackageInstallerCallbackComputer,
}
impl crate::native_package_installer::PackageInstallerCallbackComputer for PackageInstallerCallbackComputer {
    fn can_query_package(&self, uid: i32, package: Option<&str>)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        self.original.can_query_package(uid, package)
    }
}

impl PackageInstallerPackageEnvironmentSource for NativePackageInstallerPackageEnvironmentSource {
    fn ensure_ready(&self) -> Result<(), String> {
        self.source.ensure_ready()
    }

    fn fresh_snapshot(&self) -> Result<Arc<dyn PackageInstallerPackageSnapshot>, String> {
        let snapshot: Arc<dyn PackageInstallerPackageSnapshot> =
            Arc::new(NativePackageInstallerPackageSnapshot {
                facts: self.source.fresh_snapshot()?,
            });
        Ok(snapshot)
    }

    fn callback_computer(&self) -> Result<Arc<dyn crate::native_package_installer::PackageInstallerCallbackComputer>,
        native_framework::native_handler_runtime::CallbackFailure> {
        Ok(Arc::new(PackageInstallerCallbackComputer { original: self.source.callback_computer()? }))
    }

    fn fresh_snapshot_for_caller(
        &self,
        calling_uid: i32,
    ) -> Result<Arc<dyn PackageInstallerPackageSnapshot>, String> {
        NativePackageInstallerPackageEnvironmentSource::fresh_snapshot_for_caller(self, calling_uid)
    }

    fn is_snapshot_current(
        &self,
        receipt: PackageInstallerPackageSnapshotReceipt,
    ) -> Result<bool, String> {
        self.source.is_generation_current(receipt.generation())
    }
}

struct NativePackageInstallerStagedSessionSourceAdapter {
    source: Arc<dyn PackageInstallerStagedSessionSource>,
}

impl PackageStagedSessionSource for NativePackageInstallerStagedSessionSourceAdapter {
    fn ready_apex_queries(
        &self,
    ) -> Result<Vec<crate::native_package_state::staging::ApexSessionQuery>, String> {
        self.source
            .ready_staged_apex_sessions()?
            .into_iter()
            .map(
                |ReadyStagedApexSession {
                     session_id,
                     child_session_ids,
                 }| {
                    Ok(crate::native_package_state::staging::ApexSessionQuery {
                        session_id,
                        child_session_ids,
                    })
                },
            )
            .collect()
    }
}

struct NativePackageInstallerStagedApexTransitionObserverAdapter {
    notifier: PackageStagedApexObserverNotifier,
}

impl PackageInstallerStagedApexTransitionObserver
    for NativePackageInstallerStagedApexTransitionObserverAdapter
{
    fn on_staged_apex_transition(&self) -> Result<(), String> {
        self.notifier
            .notify_staged_apex_observers()
            .map_err(|error| error.to_string())
    }
}

/// Typed Package publication sink used only by PI's non-retryable construction transaction.
///
/// The adapter borrows the unpublished Package owner, retains no attachment state, and performs
/// no ordering itself. PackageInstaller remains the sole controller of source attachment,
/// payload-free observer registration, and nested Binder handoff order.
pub struct PackageInstallerPackagePublicationAdapter<'a> {
    owner: &'a UnpublishedNativePackageOwner,
}

impl<'a> PackageInstallerPackagePublicationAdapter<'a> {
    /// Borrows the one unpublished Package owner for immediate PI attachment.
    pub fn new(owner: &'a UnpublishedNativePackageOwner) -> Self {
        Self { owner }
    }
}

impl PackageInstallerPackagePublicationSource for PackageInstallerPackagePublicationAdapter<'_> {
    fn attach_staged_session_source(
        &self,
        source: Arc<dyn PackageInstallerStagedSessionSource>,
    ) -> Result<(), String> {
        let source: Arc<dyn PackageStagedSessionSource> =
            Arc::new(NativePackageInstallerStagedSessionSourceAdapter { source });
        self.owner
            .attach_package_installer_staged_session_source(source)
    }

    fn staged_apex_transition_observer(
        &self,
    ) -> Result<Arc<dyn PackageInstallerStagedApexTransitionObserver>, String> {
        let observer: Arc<dyn PackageInstallerStagedApexTransitionObserver> =
            Arc::new(NativePackageInstallerStagedApexTransitionObserverAdapter {
                notifier: self.owner.staged_apex_observer_notifier()?,
            });
        Ok(observer)
    }

    fn attach_package_installer_binder(
        &self,
        binder: Strong<dyn INativePackageInstaller>,
    ) -> Result<(), String> {
        self.owner
            .attach_package_installer_binder(binder.as_binder())
    }
}

struct PackageInstallerNoKillObserverAdapter {
    observer: Arc<dyn PackageInstallerNoKillInstallObserver>,
}

impl PackageSystemDataLoaderNoKillInstallObserver for PackageInstallerNoKillObserverAdapter {
    fn on_package_replaced_received(&self, package_name: &str) -> Result<(), String> {
        self.observer.on_package_replaced_received(package_name)
    }
}

/// The first API-34 `DeletePackageHelper.deletePackageVersionedInternal` stage. It owns no
/// Package or DevicePolicy state and posts failures through the existing PackageHandler.
#[derive(Clone)]
pub struct PackageUninstallProtectedPackagesEndpoint {
    consumer: PackageUninstallProtectedPackagesConsumer,
    package_handler: PackageInstallHandlerExecutor,
}

/// Binds the exact Package owner handoff to the first uninstall stage without creating another
/// queue or retaining a Package snapshot.
pub fn compose_package_uninstall_protected_packages_endpoint(
    handoff: PackageUninstallProtectedPackagesHandoff,
) -> PackageUninstallProtectedPackagesEndpoint {
    let (consumer, package_handler) = handoff.into_parts();
    PackageUninstallProtectedPackagesEndpoint {
        consumer,
        package_handler,
    }
}

/// Unmodified PackageInstaller completion carried into the next AOSP uninstall stage.
#[must_use = "the uninstall continuation must reach either a later failure callback or Package commit"]
pub struct PackageUninstallProtectedPackagesContinuation {
    completion: Box<dyn FnOnce(NativeInstallResult) + Send>,
}

impl PackageUninstallProtectedPackagesContinuation {
    /// Consumes the continuation and transfers the original PackageInstaller completion unchanged
    /// to the next AOSP uninstall stage.
    pub fn into_completion(self) -> Box<dyn FnOnce(NativeInstallResult) + Send> {
        self.completion
    }
}

impl PackageUninstallProtectedPackagesEndpoint {
    /// Verifies Package's construction-time `ProtectedPackages` object remains available.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.consumer.ensure_ready()
    }

    /// Executes only the first AOSP protection check. `Ok(None)` means the failure completion was
    /// accepted by PackageHandler; `Ok(Some(..))` carries the untouched completion into the next
    /// uninstall stage.
    pub fn begin_uninstall(
        &self,
        package_name: &str,
        user_id: i32,
        completion: Box<dyn FnOnce(NativeInstallResult) + Send>,
    ) -> Result<Option<PackageUninstallProtectedPackagesContinuation>, String> {
        let protected = match self
            .consumer
            .is_package_data_protected(user_id, package_name)
        {
            Ok(decision) => decision,
            Err(error) => {
                log::error!(
                    "Package: protected-package check failed closed for {:?} u{}: {}",
                    package_name,
                    user_id,
                    error
                );
                self.post_internal_failure(package_name, completion)?;
                return Ok(None);
            }
        };
        if protected {
            log::warn!(
                "Package: attempted to delete protected package {:?} for user {}",
                package_name,
                user_id
            );
            self.post_internal_failure(package_name, completion)?;
            return Ok(None);
        }
        Ok(Some(PackageUninstallProtectedPackagesContinuation {
            completion,
        }))
    }

    fn post_internal_failure(
        &self,
        package_name: &str,
        completion: Box<dyn FnOnce(NativeInstallResult) + Send>,
    ) -> Result<(), String> {
        let package_name = package_name.to_owned();
        self.package_handler.execute(move || {
            completion(NativeInstallResult {
                sessionId: INVALID_SESSION_ID,
                packageName: Some(package_name),
                status: STATUS_FAILURE,
                legacyStatus: DELETE_FAILED_INTERNAL_ERROR,
                statusMessage: Some("DELETE_FAILED_INTERNAL_ERROR".to_owned()),
                preapproval: false,
                replacing: false,
            });
        })
    }
}

/// Package-owned operations which are not the committed install-session transaction.
///
/// This is deliberately the remainder of PackageInstaller's split Package source rather than a
/// generic effects bag.  The implementation is a live projection of the one Package authority:
/// it may not retain a PackageInstaller session, copy a Package snapshot, create a worker, or
/// turn a missing owner into a successful callback. `uninstall` and `install_existing` must
/// complete only after their matching Package-to-D03 effects have been accepted.
pub trait PackageInstallerPackageDirectEffects: Send + Sync + 'static {
    /// Confirms that every direct Package operation below has its real owner attached.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Verifies an installer-supplied checksum signature against Package's authoritative checksum
    /// records without creating or mutating an install session.
    fn verify_checksum_signature(
        &self,
        checksums: &[NativeChecksum],
        signature: &[u8],
    ) -> Result<(), String>;

    /// Resolves the exact Package checksum result for `request` and delivers it once through
    /// `completion`; a rejected request returns an error rather than fabricating an empty result.
    fn request_checksums(
        &self,
        request: PackageChecksumRequest,
        completion: Box<dyn FnOnce(Vec<NativeApkChecksum>) + Send>,
    ) -> Result<(), PackageChecksumStartError>;

    /// Performs Package's API-34 uninstall transition for the exact caller, version, flags, and
    /// user scope, completing only after its required Package-to-D03 effects are accepted.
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

    /// Performs Package's API-34 install-existing transition using the caller's exact user,
    /// restriction, install-reason, and restricted-permission allowlist facts before completion.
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
}

/// The single production adapter built from PackageManager's direct-effects handoff.
///
/// It deliberately retains the same PMS snapshot/install lock and `PackageHandler` even while the
/// first independently-owned removal participants are still unavailable. This lets system_server
/// compose the exact authority once without converting construction order into false readiness.
pub struct PackageInstallerPackageDirectEffectsAuthority {
    checksum: PackageChecksumEndpoint,
    _snapshot_authority: PackageSnapshotAuthority,
    _package_handler: PackageInstallHandlerExecutor,
    protected_packages: PackageUninstallProtectedPackagesEndpoint,
    locked_task: PackageUninstallLockedTaskAttachment,
    activity_manager: PackageUninstallActivityManagerAttachment,
    permission: PackageUninstallPermissionAttachment,
    uninstall_callbacks: Arc<dyn PackageUninstallPackageCallbacks>,
}

/// Consumes PackageManager's unique direct-operation handoff into the production PackageInstaller
/// source.
///
/// Storage contributes only its existing checksum stage authority here. Ordinary-uninstall
/// Permission/AMS and ATMS are attached to the retained Package-owner cells through their
/// owner-specific APIs; this constructor neither looks them up nor substitutes defaults.
struct PackageInstallerPackageDirectEffectsComposition {
    effects: Arc<dyn PackageInstallerPackageDirectEffects>,
    checksum_storage: PackageChecksumStorageAttachment,
}

fn compose_package_installer_package_direct_effects(
    handoff: PackageInstallerPackageDirectEffectsHandoff,
) -> PackageInstallerPackageDirectEffectsComposition {
    let (
        checksum_handoff,
        snapshot_authority,
        package_handler,
        protected_packages_handoff,
        locked_task,
        activity_manager,
        permission,
        uninstall_callbacks,
    ) = handoff.into_parts();
    let checksum = compose_package_checksum_endpoint(checksum_handoff);
    let effects: Arc<dyn PackageInstallerPackageDirectEffects> =
        Arc::new(PackageInstallerPackageDirectEffectsAuthority {
            checksum: checksum.endpoint,
            _snapshot_authority: snapshot_authority,
            _package_handler: package_handler,
            protected_packages: compose_package_uninstall_protected_packages_endpoint(
                protected_packages_handoff,
            ),
            locked_task,
            activity_manager,
            permission,
            uninstall_callbacks,
        });
    PackageInstallerPackageDirectEffectsComposition {
        effects,
        checksum_storage: checksum.storage_attachment,
    }
}

impl PackageInstallerPackageDirectEffects for PackageInstallerPackageDirectEffectsAuthority {
    fn ensure_ready(&self) -> Result<(), String> {
        self.checksum
            .ensure_storage_ready()
            .map_err(|error| format!("Storage checksum authority is not ready: {error}"))?;
        self.uninstall_callbacks.ensure_ready().map_err(|error| {
            format!("Package pending-kill uninstall callbacks are not ready: {error}")
        })?;
        self.protected_packages
            .ensure_ready()
            .map_err(|error| format!("DevicePolicy uninstall protection is not ready: {error}"))?;
        self.locked_task
            .ensure_ready()
            .map_err(|error| format!("ATMS locked-task uninstall query is not ready: {error}"))?;
        self.activity_manager
            .ensure_ready()
            .map_err(|error| format!("AMS ordinary-uninstall effects are not ready: {error}"))?;
        self.permission.ensure_ready().map_err(|error| {
            format!("Permission ordinary-uninstall effects are not ready: {error}")
        })?;
        Err(
            "PackageInstaller install-existing direct authority is not composed with its real Permission and Storage participants"
                .to_owned(),
        )
    }

    fn verify_checksum_signature(
        &self,
        checksums: &[NativeChecksum],
        signature: &[u8],
    ) -> Result<(), String> {
        self.checksum
            .verify_checksum_signature(checksums, signature)
    }

    fn request_checksums(
        &self,
        request: PackageChecksumRequest,
        completion: Box<dyn FnOnce(Vec<NativeApkChecksum>) + Send>,
    ) -> Result<(), PackageChecksumStartError> {
        self.checksum.request_checksums(request, completion)
    }

    fn uninstall(
        &self,
        _package_name: String,
        _version_code: i64,
        _caller_package: String,
        _flags: i32,
        _user_id: i32,
        _calling_uid: i32,
        _silent: bool,
        _existing_only: bool,
        _completion: Box<dyn FnOnce(NativeInstallResult) + Send>,
    ) -> Result<(), String> {
        self.ensure_ready()?;
        Err(
            "Package ordinary-uninstall mutation authority is not yet bound to the prepared Permission removal receipt"
                .to_owned(),
        )
    }

    fn install_existing(
        &self,
        _package_name: String,
        _install_flags: i32,
        _install_reason: i32,
        _user_id: i32,
        _calling_uid: i32,
        _install_restricted: bool,
        _allowlisted_permissions: Vec<String>,
        _completion: Box<dyn FnOnce(NativeInstallResult) + Send>,
    ) -> Result<(), String> {
        self.ensure_ready()?;
        Err(
            "Package install-existing direct authority is not composed with its real Permission and Storage participants"
                .to_owned(),
        )
    }
}

/// Mandatory live owner inputs for the split PackageInstaller Package-effects source.
///
/// The full `PackageInstallSessionAuthority` is constructed around the transaction executor
/// built from the consumed handoff by the `build_install_transaction_executor` closure passed to
/// [`compose_package_installer_package_effects`].  It is intentionally not an input here: doing
/// so would allow Integration to substitute a transaction created from another PackageHandler,
/// snapshot authority, or ABI environment.
pub struct PackageInstallerPackageEffectsDependencies {
    /// BackupManager's one live restore-at-install endpoint.
    pub backup_restore: Arc<dyn PackageInstallBackupRestore>,
    /// Package's already-attached all-user system-DataLoader removal notifier.
    pub system_data_loader_removal: PackageSystemDataLoaderRemovalNotifier,
    /// The real App Integrity, source-stamp, Settings, and ordinary-verifier endpoints.
    pub integrity_verification: PackageIntegrityVerificationDependencies,
}

/// Exact-once outputs from Package's production PackageInstaller-effects composition.
///
/// Integration retains the five outputs at their existing owners: the first two go directly to
/// `compose_native_package_installer`, StagingManager receives `staged_restore_install`,
/// `post_restore_completion` goes to BackupManager, and D03 attaches its one broadcast endpoint
/// through `post_commit_effects` before any install can be ready. None of these values exposes a
/// Package snapshot or PackageInstaller session registry.
#[must_use = "Integration must retain the split sources and attach the returned POST_INSTALL endpoints exactly once"]
pub struct PackageInstallerPackageEffectsComposition {
    package_effects: Arc<dyn PackageInstallerPackageEffectsSource>,
    verification_effects: Arc<dyn PackageInstallerVerificationEffectsSource>,
    app_integrity_completion: Arc<dyn crate::native_app_integrity::AppIntegrityPackageInstallerEffects>,
    staged_restore_install: PackageStagedRestoreInstallEndpoint,
    post_restore_completion: Arc<dyn PackageInstallPostRestoreCompletion>,
    post_commit_effects: Arc<PackageInstallPostCommitEffects>,
    checksum_storage: PackageChecksumStorageAttachment,
}

impl PackageInstallerPackageEffectsComposition {
    /// Returns Package's production source for the `package_effects` composer slot.
    pub fn package_effects(&self) -> Arc<dyn PackageInstallerPackageEffectsSource> {
        Arc::clone(&self.package_effects)
    }

    /// Returns the same Package-owned pending-verification authority for the verifier slot.
    pub fn verification_effects(&self) -> Arc<dyn PackageInstallerVerificationEffectsSource> {
        Arc::clone(&self.verification_effects)
    }

    /// Returns App Integrity's late `PackageManagerInternal` completion attachment for the exact
    /// same PackageHandler pending-ID namespace used by `verification_effects`.
    pub fn app_integrity_completion(
        &self,
    ) -> Arc<dyn crate::native_app_integrity::AppIntegrityPackageInstallerEffects> {
        Arc::clone(&self.app_integrity_completion)
    }

    /// Returns StagingManager's narrow APK install endpoint over this exact Package authority.
    ///
    /// The caller must pass the executable APK-only projection of the restored staged atomic set:
    /// API-34 `PackageInstallerSession.createInstallingSession` completes staged APEX members at
    /// the Staging/apexd owner and never sends them to `InstallingSession`. This endpoint neither
    /// repeats that APEX state nor manufactures an APEX completion. It preserves the staged bit
    /// explicitly when it enters the same PackageHandler transaction used by ordinary installs.
    pub fn staged_restore_install(&self) -> PackageStagedRestoreInstallEndpoint {
        self.staged_restore_install.clone()
    }

    /// Returns BackupManager's narrow `finishPackageInstall` endpoint for this PackageHandler.
    pub fn post_restore_completion(&self) -> Arc<dyn PackageInstallPostRestoreCompletion> {
        Arc::clone(&self.post_restore_completion)
    }

    /// Returns the one D03 post-install attachment cell for this Package authority.
    pub fn post_commit_effects(&self) -> Arc<PackageInstallPostCommitEffects> {
        Arc::clone(&self.post_commit_effects)
    }

    /// One-way Package-owned attachment installed with Storage's same live stage authority after
    /// StorageManager starts and before PackageInstaller systemReady.
    pub fn checksum_storage_attachment(&self) -> PackageChecksumStorageAttachment {
        self.checksum_storage.clone()
    }
}

/// Consumes Package's one install-authority handoff and creates the split production source used
/// by `compose_native_package_installer`.
///
/// This is the only construction path which binds the PackageInstaller package slot, Integrity
/// verification slot, Backup `finishPackageInstall` gate, no-kill observer registrar, and D03
/// callback endpoint to the same PackageManager instance.  It performs no readiness shortcut:
/// the returned package source stays fail-closed until every supplied direct owner, the built
/// install authority, D03 post-commit effects, and system-DataLoader removal effects are ready.
///
/// The builder receives the handoff by value exactly once.  It must construct one
/// [`PackageInstallTransactionExecutor`] over its exact snapshot authority and ABI environment.
/// This adapter retains the matching PackageHandler and D03 post-install endpoint itself. A
/// builder error is terminal for this handoff; callers must not take a replacement handoff or
/// retry with a second Package transaction authority.
pub fn compose_package_installer_package_effects<F>(
    install_handoff: PackageInstallSessionAuthorityHandoff,
    direct_handoff: PackageInstallerPackageDirectEffectsHandoff,
    dependencies: PackageInstallerPackageEffectsDependencies,
    build_install_transaction_executor: F,
) -> Result<PackageInstallerPackageEffectsComposition, String>
where
    F: FnOnce(
        PackageInstallSessionAuthorityHandoff,
    ) -> Result<Arc<dyn PackageInstallTransactionExecutor>, String>,
{
    let PackageInstallerPackageEffectsDependencies {
        backup_restore,
        system_data_loader_removal,
        integrity_verification,
    } = dependencies;
    let direct = compose_package_installer_package_direct_effects(direct_handoff);

    // Take this before moving the enclosing handoff into the install-authority builder. The
    // handoff itself rejects any second take, so verification and install share Package's one
    // Handler without creating competing pending-ID namespaces.
    let integrity_handoff = install_handoff.take_integrity_verification_handoff()?;
    let post_commit_effects = Arc::new(PackageInstallPostCommitEffects::new(
        install_handoff.package_callbacks(),
    ));
    let no_kill_registrar = install_handoff.no_kill_observer_registrar();
    let pending_kill_registrar = install_handoff.pending_kill_observer_registrar();
    let post_restore_gate = PackageInstallPostRestoreGate::new(install_handoff.package_handler());
    let package_handler = install_handoff.package_handler();
    let transaction_executor = build_install_transaction_executor(install_handoff)?;
    let install_authority: Arc<dyn PackageInstallSessionAuthority> =
        Arc::new(PackageInstallSessionAuthorityAdapter::new(
            package_handler,
            transaction_executor,
            Arc::clone(&post_commit_effects),
        ));
    let verification_authority = Arc::new(PackageIntegrityVerificationAuthority::new(
        integrity_handoff,
        integrity_verification,
    ));

    let install_effects = Arc::new(PackageInstallSessionEffects::new(
        install_authority,
        no_kill_registrar,
        pending_kill_registrar,
        backup_restore,
        post_restore_gate.clone(),
    ));
    let staged_restore_install = PackageStagedRestoreInstallEndpoint {
        install_effects: Arc::clone(&install_effects),
    };
    let adapter = Arc::new(PackageInstallerPackageEffectsAdapter {
        direct_effects: direct.effects,
        system_data_loader_removal,
        post_commit_effects: Arc::clone(&post_commit_effects),
        install_effects,
    });
    let package_effects: Arc<dyn PackageInstallerPackageEffectsSource> = adapter;
    let post_restore_completion: Arc<dyn PackageInstallPostRestoreCompletion> =
        Arc::new(post_restore_gate);

    Ok(PackageInstallerPackageEffectsComposition {
        package_effects,
        verification_effects: verification_authority.as_package_installer_verification_source(),
        app_integrity_completion: verification_authority.as_app_integrity_completion_source(),
        staged_restore_install,
        post_restore_completion,
        post_commit_effects,
        checksum_storage: direct.checksum_storage,
    })
}

/// StagingManager's Package-owned `InstallingSession.installStage` endpoint.
///
/// Cloning this value clones only handles to the one install authority, PackageHandler, no-kill
/// registrar, Backup endpoint, and post-restore gate constructed by
/// [`compose_package_installer_package_effects`]. It owns no session state, queue, cache, or
/// callback registry. A synchronous rejection means Package did not accept the Handler work;
/// an accepted request completes exactly once through `completion` after the existing durable
/// Package transaction and post-install sequence.
#[derive(Clone)]
pub struct PackageStagedRestoreInstallEndpoint {
    install_effects: Arc<PackageInstallSessionEffects>,
}

impl PackageStagedRestoreInstallEndpoint {
    /// Verifies that the exact Package install authority and its mandatory dependencies are live.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.install_effects.ensure_ready()
    }

    /// Installs one restored staged APK session set through Package's existing Handler authority.
    pub fn install_staged_session(
        &self,
        sessions: SessionSetWork,
        no_kill_observers: Vec<PackageInstallerNoKillInstallObserverRegistration>,
        completion: Box<dyn FnOnce(Result<InstallCompletion, (i32, String)>) + Send>,
    ) -> Result<(), String> {
        self.install_effects
            .start_install(sessions, no_kill_observers, true, completion)
    }
}

/// Split Package effects adapter retained by PackageInstaller's production composition.
///
/// It owns neither a queue nor a snapshot. Session installation enters the one authority built
/// from `PackageInstallSessionAuthorityHandoff`; direct operations are lossless calls to their
/// Package owner; and system-DataLoader failure uses the existing PackageHandler notifier.
pub struct PackageInstallerPackageEffectsAdapter {
    direct_effects: Arc<dyn PackageInstallerPackageDirectEffects>,
    system_data_loader_removal: PackageSystemDataLoaderRemovalNotifier,
    post_commit_effects: Arc<PackageInstallPostCommitEffects>,
    install_effects: Arc<PackageInstallSessionEffects>,
}

impl PackageInstallerPackageEffectsSource for PackageInstallerPackageEffectsAdapter {
    fn ensure_ready(&self) -> Result<(), String> {
        self.direct_effects.ensure_ready()?;
        self.install_effects.ensure_ready()?;
        self.post_commit_effects.ensure_ready()?;
        self.system_data_loader_removal.ensure_ready()
    }

    fn verify_checksum_signature(
        &self,
        checksums: &[NativeChecksum],
        signature: &[u8],
    ) -> Result<(), String> {
        self.direct_effects.ensure_ready()?;
        self.direct_effects
            .verify_checksum_signature(checksums, signature)
    }

    fn request_checksums(
        &self,
        request: PackageChecksumRequest,
        completion: Box<dyn FnOnce(Vec<NativeApkChecksum>) + Send>,
    ) -> Result<(), PackageChecksumStartError> {
        self.direct_effects
            .ensure_ready()
            .map_err(PackageChecksumStartError::OwnerUnavailable)?;
        self.direct_effects.request_checksums(request, completion)
    }

    fn install_session(
        &self,
        sessions: SessionSetWork,
        no_kill_observers: Vec<PackageInstallerNoKillInstallObserverRegistration>,
        completion: Box<dyn FnOnce(Result<InstallCompletion, (i32, String)>) + Send>,
    ) -> Result<(), String> {
        // A successful Package mutation cannot be reported until every split Package operation
        // and D03's post-install endpoint are live. This check happens before the authority can
        // mutate its unpublished generation.
        self.ensure_ready()?;
        self.install_effects
            .start_install(sessions, no_kill_observers, false, completion)
    }

    fn on_system_data_loader_unrecoverable(
        &self,
        session: SessionInstallWork,
    ) -> Result<(), String> {
        let package_name = session.package_name.as_deref().ok_or_else(|| {
            format!(
                "system DataLoader failure has no validated Package name for session {}",
                session.session_id
            )
        })?;
        self.system_data_loader_removal.ensure_ready()?;
        self.system_data_loader_removal
            .on_system_data_loader_unrecoverable(package_name)
    }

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
    ) -> Result<(), String> {
        self.direct_effects.ensure_ready()?;
        self.direct_effects.uninstall(
            package_name,
            version_code,
            caller_package,
            flags,
            user_id,
            calling_uid,
            silent,
            existing_only,
            completion,
        )
    }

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
    ) -> Result<(), String> {
        self.direct_effects.ensure_ready()?;
        self.direct_effects.install_existing(
            package_name,
            install_flags,
            install_reason,
            user_id,
            calling_uid,
            install_restricted,
            allowlisted_permissions,
            completion,
        )
    }
}

/// Shared Package-owned session-install half used by both the split production source and the
/// legacy broad decorator below. The only process-local state it retains is the API-34
/// `mRunningInstalls`-equivalent POST_INSTALL gate.
struct PackageInstallSessionEffects {
    install_authority: Arc<dyn PackageInstallSessionAuthority>,
    no_kill_registrar: Arc<dyn PackageInstallNoKillObserverRegistrar>,
    pending_kill_registrar: Arc<dyn PackageInstallPendingKillObserverRegistrar>,
    backup_restore: Arc<dyn PackageInstallBackupRestore>,
    post_restore_gate: PackageInstallPostRestoreGate,
}

impl PackageInstallSessionEffects {
    fn new(
        install_authority: Arc<dyn PackageInstallSessionAuthority>,
        no_kill_registrar: Arc<dyn PackageInstallNoKillObserverRegistrar>,
        pending_kill_registrar: Arc<dyn PackageInstallPendingKillObserverRegistrar>,
        backup_restore: Arc<dyn PackageInstallBackupRestore>,
        post_restore_gate: PackageInstallPostRestoreGate,
    ) -> Self {
        Self {
            install_authority,
            no_kill_registrar,
            pending_kill_registrar,
            backup_restore,
            post_restore_gate,
        }
    }

    fn ensure_ready(&self) -> Result<(), String> {
        self.install_authority.ensure_ready()
    }

    fn start_install(
        &self,
        sessions: SessionSetWork,
        no_kill_observers: Vec<PackageInstallerNoKillInstallObserverRegistration>,
        restoring_staged_session: bool,
        completion: Box<dyn FnOnce(Result<InstallCompletion, (i32, String)>) + Send>,
    ) -> Result<(), String> {
        validate_session_set(&sessions, restoring_staged_session)?;
        validate_no_kill_capabilities(&sessions, &no_kill_observers)?;
        self.install_authority.ensure_ready()?;

        let expected = sessions.clone();
        let authority = Arc::clone(&self.install_authority);
        let execute_authority = Arc::clone(&authority);
        let registrar = Arc::clone(&self.no_kill_registrar);
        let pending_kill_registrar = Arc::clone(&self.pending_kill_registrar);
        let backup_restore = Arc::clone(&self.backup_restore);
        let post_restore_gate = self.post_restore_gate.clone();
        let post_install_completion: PackageInstallAuthorityCompletion = Box::new(move |result| {
            let transaction = match result {
                Ok(transaction) => transaction,
                Err(error) => {
                    completion(Err(error));
                    return;
                }
            };
            let (install_completion, post_commit_events, post_install_leaves) =
                match finish_transaction(
                    &expected,
                    transaction,
                    no_kill_observers,
                    registrar.as_ref(),
                ) {
                    Ok(completion) => completion,
                    Err(message) => {
                        completion(Err((INSTALL_FAILED_INTERNAL_ERROR, message)));
                        return;
                    }
                };

            let pending_kill = match pending_kill_registrar
                .prepare_pending_kill_install_observers(&post_install_leaves)
            {
                Ok(registration) => registration,
                Err(message) => {
                    completion(Err((INSTALL_FAILED_INTERNAL_ERROR, message)));
                    return;
                }
            };

            if let Err(message) = authority.dispatch_post_install(post_commit_events) {
                // A rejected PackageHandler enqueue means D03 never accepted the post-install
                // event. Do not manufacture a successful installed session.
                drop(pending_kill);
                completion(Err((INSTALL_FAILED_INTERNAL_ERROR, message)));
                return;
            }
            match pending_kill {
                Some(registration) => registration.arm(Box::new(move || {
                    completion(Ok(install_completion));
                })),
                None => completion(Ok(install_completion)),
            }
        });
        execute_authority.execute_session(
            sessions,
            restoring_staged_session,
            Box::new(move |result| {
                let transaction = match result {
                    Ok(transaction) => transaction,
                    Err(error) => {
                        post_install_completion(Err(error));
                        return;
                    }
                };
                if restoring_staged_session {
                    post_install_completion(Ok(transaction));
                    return;
                }
                let restore_targets = fresh_install_restore_targets(&transaction);
                if restore_targets.is_empty() {
                    post_install_completion(Ok(transaction));
                    return;
                }
                let session_ids = restore_targets
                    .iter()
                    .map(|target| target.session_id)
                    .collect::<Vec<_>>();
                let tokens = match post_restore_gate.register_pending_installs(
                    transaction,
                    post_install_completion,
                    &session_ids,
                ) {
                    Ok(tokens) => tokens,
                    Err(error) => {
                        log::error!(
                            "PackageManager: failed to register restore-at-install tokens: {error}"
                        );
                        return;
                    }
                };
                for (target, token) in restore_targets.into_iter().zip(tokens) {
                    let user_id = map_backup_restore_user(target.user_id);
                    let backup_accepted = match backup_restore.is_user_ready_for_backup(user_id) {
                        Ok(true) => match backup_restore.restore_at_install(
                            user_id,
                            &target.package_name,
                            token,
                        ) {
                            Ok(PackageInstallBackupRestoreSubmission::Accepted) => true,
                            Ok(PackageInstallBackupRestoreSubmission::UserNotReady) => false,
                            Err(error) => {
                                log::warn!(
                                    "PackageManager: Backup rejected restore-at-install token {token}: {error}"
                                );
                                false
                            }
                        },
                        Ok(false) => false,
                        Err(error) => {
                            log::warn!(
                                "PackageManager: Backup readiness failed for token {token}: {error}"
                            );
                            false
                        }
                    };
                    if !backup_accepted {
                        if let Err(error) = post_restore_gate.finish_package_install(token, false) {
                            post_restore_gate.fail_pending_group(
                                token,
                                format!(
                                    "PackageHandler rejected local POST_INSTALL for token {token}: {error}"
                                ),
                            );
                            break;
                        }
                    }
                }
            }),
        )
    }
}

/// Compatibility broad effects decorator whose install/restore methods are owned by the Package
/// install authority. Split production composition uses
/// [`compose_package_installer_package_effects`] instead; all unrelated effects retain their
/// existing exact owners here.
pub struct PackageOwningInstallerEffects {
    other_effects: Arc<dyn PackageInstallerEffects>,
    verification_authority: Arc<PackageIntegrityVerificationAuthority>,
    install_effects: PackageInstallSessionEffects,
}

impl PackageOwningInstallerEffects {
    /// Composes Package verification/install with its mandatory process-local Backup adapter and
    /// POST_INSTALL gate. `verification_authority` must be the same Package-owned object attached
    /// to PackageInstaller's production verification slot; a second pending-ID map is rejected by
    /// composition rather than delegated through an unrelated effect.
    pub fn new(
        other_effects: Arc<dyn PackageInstallerEffects>,
        verification_authority: Arc<PackageIntegrityVerificationAuthority>,
        install_authority: Arc<dyn PackageInstallSessionAuthority>,
        no_kill_registrar: Arc<dyn PackageInstallNoKillObserverRegistrar>,
        pending_kill_registrar: Arc<dyn PackageInstallPendingKillObserverRegistrar>,
        backup_restore: Arc<dyn PackageInstallBackupRestore>,
        post_restore_gate: PackageInstallPostRestoreGate,
    ) -> Self {
        Self {
            other_effects,
            verification_authority,
            install_effects: PackageInstallSessionEffects::new(
                install_authority,
                no_kill_registrar,
                pending_kill_registrar,
                backup_restore,
                post_restore_gate,
            ),
        }
    }

    fn start_install(
        &self,
        sessions: SessionSetWork,
        no_kill_observers: Vec<PackageInstallerNoKillInstallObserverRegistration>,
        restoring_staged_session: bool,
        completion: Box<dyn FnOnce(Result<InstallCompletion, (i32, String)>) + Send>,
    ) -> Result<(), String> {
        self.install_effects.start_install(
            sessions,
            no_kill_observers,
            restoring_staged_session,
            completion,
        )
    }
}

struct PackageInstallRestoreTarget {
    session_id: i32,
    user_id: i32,
    package_name: String,
}

fn fresh_install_restore_targets(
    transaction: &PackageInstallTransaction,
) -> Vec<PackageInstallRestoreTarget> {
    transaction
        .leaves()
        .iter()
        .filter(|leaf| !leaf.replacing)
        .map(|leaf| PackageInstallRestoreTarget {
            session_id: leaf.session_id,
            user_id: leaf.user_id,
            package_name: leaf.package_name.clone(),
        })
        .collect()
}

fn map_backup_restore_user(user_id: i32) -> i32 {
    if user_id == USER_ALL {
        USER_SYSTEM
    } else {
        user_id
    }
}

fn validate_session_set(
    sessions: &SessionSetWork,
    restoring_staged_session: bool,
) -> Result<(), String> {
    let Some(root) = sessions.sessions.first() else {
        return Err("Package install effect received an empty session set".to_owned());
    };
    if root.session_id != sessions.root_session_id || root.parent_session_id != INVALID_SESSION_ID {
        return Err("Package install effect received a non-root first session".to_owned());
    }
    if root.user_id < 0 {
        return Err("Package install effect received a negative Android user".to_owned());
    }
    let expected_staged = restoring_staged_session;
    let mut seen_ids = BTreeSet::new();
    let mut seen_packages = BTreeSet::new();
    let mut seen_stages = BTreeSet::new();
    let child_ids = root
        .child_session_ids
        .iter()
        .copied()
        .collect::<BTreeSet<_>>();
    if child_ids.len() != root.child_session_ids.len() {
        return Err("Package install root repeats a child session ID".to_owned());
    }
    if root.params.multiPackage != !root.child_session_ids.is_empty() {
        return Err(
            "Package install root multi-package fact disagrees with its child graph".to_owned(),
        );
    }
    if sessions.sessions.len() != root.child_session_ids.len() + 1 {
        return Err(
            "Package install session snapshot does not exactly cover its child graph".to_owned(),
        );
    }

    for (index, session) in sessions.sessions.iter().enumerate() {
        if session.session_id <= 0 {
            return Err("Package install effect received an invalid session ID".to_owned());
        }
        if !seen_ids.insert(session.session_id) {
            return Err(format!(
                "Package install repeats session {}",
                session.session_id
            ));
        }
        if session.user_id != root.user_id {
            return Err("Package install atomic set spans Android users".to_owned());
        }
        if !session.committed
            || !session.sealed
            || session.session_failed
            || session.session_applied
        {
            return Err(format!(
                "Package install session {} is not a committed, sealed, non-terminal generation",
                session.session_id
            ));
        }
        if session.params.staged != expected_staged {
            return Err(format!(
                "Package install session {} changed staged ownership at the effect boundary",
                session.session_id
            ));
        }
        if restoring_staged_session && !session.session_ready {
            return Err(format!(
                "staged restore session {} is not ready after pre-reboot verification",
                session.session_id
            ));
        }
        // `mOriginalInstallerPackageName` is legitimately empty for root/shell and other
        // package-less installers.  Its UID is still an authority fact and may never be the
        // recovered INVALID_UID sentinel at this boundary.
        if session.original_installer_uid < 0 {
            return Err(format!(
                "Package install session {} has an invalid original-installer UID",
                session.session_id
            ));
        }
        if session.installer_uid < 0 {
            return Err(format!(
                "Package install session {} has a negative installer UID",
                session.session_id
            ));
        }
        match session.installer_package.as_deref() {
            Some("") => {
                return Err(format!(
                    "Package install session {} has an empty installer package",
                    session.session_id
                ))
            }
            Some(_) if session.installer_package_uid < 0 => {
                return Err(format!(
                    "Package install session {} has an installer package without a UID",
                    session.session_id
                ))
            }
            None if session.installer_package_uid != INVALID_UID => {
                return Err(format!(
                    "Package install session {} has an installer UID without a package",
                    session.session_id
                ))
            }
            _ => {}
        }
        if !matches!(
            session.params.dataLoaderType,
            DATA_LOADER_NONE | DATA_LOADER_STREAMING | DATA_LOADER_INCREMENTAL
        ) {
            return Err(format!(
                "Package install session {} has unknown DataLoader type {}",
                session.session_id, session.params.dataLoaderType
            ));
        }
        if session.params.dataLoaderType != DATA_LOADER_NONE && !session.data_loader_finished {
            return Err(format!(
                "Package install session {} reached Package before its DataLoader generation completed",
                session.session_id
            ));
        }

        if index == 0 && root.params.multiPackage {
            if root.package_name.is_some() || root.stage.is_some() {
                return Err(
                    "synthetic multi-package root carries package or code authority".to_owned(),
                );
            }
            continue;
        }
        if index > 0
            && (session.parent_session_id != root.session_id
                || !child_ids.contains(&session.session_id)
                || root.child_session_ids[index - 1] != session.session_id
                || session.params.multiPackage
                || !session.child_session_ids.is_empty())
        {
            return Err(format!(
                "Package install child {} disagrees with the root graph",
                session.session_id
            ));
        }
        if !matches!(
            session.params.mode,
            MODE_FULL_INSTALL | MODE_INHERIT_EXISTING
        ) {
            return Err(format!(
                "Package install leaf {} has invalid install mode {}",
                session.session_id, session.params.mode
            ));
        }
        let package_name = session.package_name.as_deref().ok_or_else(|| {
            format!(
                "Package install leaf {} has no validated package name",
                session.session_id
            )
        })?;
        if validate_android_package_name(package_name).is_err()
            || session
                .params
                .appPackageName
                .as_deref()
                .map_or(false, |requested| requested != package_name)
        {
            return Err(format!(
                "Package install leaf {} changed its validated package identity",
                session.session_id
            ));
        }
        if !seen_packages.insert(package_name.to_owned()) {
            return Err(format!(
                "Package install atomic set repeats package {package_name:?}"
            ));
        }
        let stage = session.stage.as_ref().ok_or_else(|| {
            format!(
                "Package install leaf {} has no Storage-owned stage",
                session.session_id
            )
        })?;
        let stage_key = match stage {
            StageLocation::Directory(path) => {
                if !is_absolute_normal_descendant(path) {
                    return Err(format!(
                        "Package install leaf {} has an invalid directory stage",
                        session.session_id
                    ));
                }
                format!("dir:{path}")
            }
            StageLocation::ExternalContainer(cid) => {
                if cid.is_empty() || cid.contains('/') {
                    return Err(format!(
                        "Package install leaf {} has an invalid legacy container identity",
                        session.session_id
                    ));
                }
                format!("cid:{cid}")
            }
        };
        if !seen_stages.insert(stage_key) {
            return Err(format!(
                "Package install leaf {} repeats a Storage-owned code stage",
                session.session_id
            ));
        }
    }
    validate_incremental_capabilities(sessions)?;
    Ok(())
}

fn validate_incremental_capabilities(sessions: &SessionSetWork) -> Result<(), String> {
    for session in &sessions.sessions {
        let incremental = session.params.dataLoaderType == DATA_LOADER_INCREMENTAL;
        if incremental != session.incremental_finalization.is_some() {
            return Err(format!(
                "Package install session {} has an invalid Incremental finalization capability presence",
                session.session_id
            ));
        }
        if let Some(capability) = session.incremental_finalization.as_ref() {
            if !session.data_loader_finished
                || session.data_loader_generation == 0
                || capability.session_id() != session.session_id
                || capability.generation() != session.data_loader_generation
            {
                return Err(format!(
                    "Package install session {} has a stale Incremental finalization capability",
                    session.session_id
                ));
            }
        }
    }
    Ok(())
}

fn is_absolute_normal_descendant(path: &str) -> bool {
    let mut components = Path::new(path).components();
    matches!(components.next(), Some(Component::RootDir))
        && components.next().is_some()
        && components.all(|component| matches!(component, Component::Normal(_)))
}

fn validate_no_kill_capabilities(
    sessions: &SessionSetWork,
    capabilities: &[PackageInstallerNoKillInstallObserverRegistration],
) -> Result<(), String> {
    let expected = sessions
        .sessions
        .iter()
        .filter(|session| {
            session.package_name.is_some()
                && session.params.installFlags & INSTALL_DONT_KILL_APP != 0
        })
        .map(|session| (session.session_id, session))
        .collect::<BTreeMap<_, _>>();
    if expected.len() != capabilities.len() {
        return Err(
            "PackageInstaller no-kill capabilities do not cover the exact requested leaves"
                .to_owned(),
        );
    }
    let mut seen = BTreeSet::new();
    let mut generation = None;
    for capability in capabilities {
        if capability.generation() == 0 {
            return Err(format!(
                "PackageInstaller supplied an invalid no-kill generation for session {}",
                capability.session_id()
            ));
        }
        if !seen.insert(capability.session_id()) {
            return Err(format!(
                "PackageInstaller repeated no-kill capability for session {}",
                capability.session_id()
            ));
        }
        let session = expected.get(&capability.session_id()).ok_or_else(|| {
            format!(
                "PackageInstaller supplied no-kill capability for ineligible session {}",
                capability.session_id()
            )
        })?;
        if capability.user_id() != session.user_id
            || capability.installer_uid() != session.installer_uid
            || capability.original_installer_uid() != session.original_installer_uid
            || Some(capability.package_name()) != session.package_name.as_deref()
        {
            return Err(format!(
                "PackageInstaller no-kill capability changed identity for session {}",
                capability.session_id()
            ));
        }
        match generation {
            None => generation = Some(capability.generation()),
            Some(value) if value == capability.generation() => {}
            Some(_) => {
                return Err(
                    "PackageInstaller mixed no-kill generations in one atomic set".to_owned(),
                )
            }
        }
    }
    Ok(())
}

fn finish_transaction(
    expected: &SessionSetWork,
    transaction: PackageInstallTransaction,
    capabilities: Vec<PackageInstallerNoKillInstallObserverRegistration>,
    registrar: &dyn PackageInstallNoKillObserverRegistrar,
) -> Result<
    (
        InstallCompletion,
        Vec<PackageInstallPostCommitBroadcastEvent>,
        Vec<PackageInstallPostInstallLeaf>,
    ),
    String,
> {
    if transaction.root_session_id != expected.root_session_id {
        return Err("Package install completion changed the root session generation".to_owned());
    }
    let root = expected
        .sessions
        .first()
        .expect("validated install set has a root");
    let expected_leaves = expected
        .sessions
        .iter()
        .filter(|session| !(session.session_id == root.session_id && root.params.multiPackage))
        .collect::<Vec<_>>();
    if expected_leaves.len() != transaction.leaves.len() {
        return Err("Package install completion omitted or added a leaf".to_owned());
    }

    let mut by_id = BTreeMap::new();
    for leaf in &transaction.leaves {
        if leaf.session_id <= 0
            || leaf.user_id < 0
            || leaf.package_name.is_empty()
            || leaf.package_uid < 0
        {
            return Err(format!(
                "Package install completion has invalid facts for session {}",
                leaf.session_id
            ));
        }
        if by_id.insert(leaf.session_id, leaf).is_some() {
            return Err(format!(
                "Package install completion repeats leaf session {}",
                leaf.session_id
            ));
        }
    }

    let mut installed = Vec::with_capacity(expected.sessions.len());
    if root.params.multiPackage {
        installed.push(InstalledSession {
            session_id: root.session_id,
            package_name: None,
            package_uid: INVALID_UID,
            replacing: false,
        });
    }
    let mut post_install = Vec::with_capacity(expected_leaves.len());
    let mut expected_pending = Vec::new();
    for session in expected_leaves {
        let leaf = by_id.remove(&session.session_id).ok_or_else(|| {
            format!(
                "Package install completion omitted session {}",
                session.session_id
            )
        })?;
        if leaf.user_id != session.user_id
            || Some(leaf.package_name.as_str()) != session.package_name.as_deref()
        {
            return Err(format!(
                "Package install completion changed identity for session {}",
                session.session_id
            ));
        }
        installed.push(InstalledSession {
            session_id: leaf.session_id,
            package_name: Some(leaf.package_name.clone()),
            package_uid: leaf.package_uid,
            replacing: leaf.replacing,
        });
        post_install.push(PackageInstallPostInstallLeaf::new(
            leaf.session_id,
            leaf.user_id,
            Some(leaf.package_name.clone()),
            true,
            leaf.replacing,
            leaf.effective_kill_app,
        )?);
        if leaf.replacing
            && !leaf.effective_kill_app
            && session.params.installFlags & INSTALL_DONT_KILL_APP != 0
        {
            expected_pending.push(leaf.session_id);
        }
    }
    if !by_id.is_empty() {
        return Err("Package install completion returned an unknown leaf".to_owned());
    }

    let package_capabilities = capabilities
        .into_iter()
        .map(|capability| {
            let observer: Arc<dyn PackageSystemDataLoaderNoKillInstallObserver> =
                Arc::new(PackageInstallerNoKillObserverAdapter {
                    observer: capability.observer(),
                });
            PackageInstallNoKillObserverCapability::new(
                capability.session_id(),
                capability.user_id(),
                capability.generation(),
                capability.package_name().to_owned(),
                observer,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    let registered =
        registrar.register_no_kill_install_observer(&post_install, package_capabilities)?;
    let pending = registered.registered_leaf_session_ids().to_vec();
    if pending != expected_pending {
        return Err(format!(
            "Package no-kill registrar returned leaf IDs {pending:?}, expected {expected_pending:?}"
        ));
    }
    let events = transaction.into_post_commit_broadcasts(&pending)?;
    Ok((
        InstallCompletion {
            sessions: installed,
            pending_no_kill_observer_session_ids: pending,
        },
        events,
        post_install,
    ))
}

impl PackageInstallerEffects for PackageOwningInstallerEffects {
    fn ensure_ready(&self) -> Result<(), String> {
        self.other_effects.ensure_ready()?;
        self.verification_authority.ensure_ready()?;
        self.install_effects.ensure_ready()
    }

    fn shutdown(&self) -> Result<(), String> {
        self.other_effects.shutdown()
    }
    fn normalize_icon(&self, icon_png: &[u8]) -> Result<Vec<u8>, String> {
        self.other_effects.normalize_icon(icon_png)
    }
    // Package owns the install transaction below, but never a stage path or capability.  Keep
    // every Storage operation as a lossless pass-through so the one composed Storage authority
    // receives the original lease/request and may perform its own identity, allocation, and
    // lifecycle validation.
    fn ensure_stage(&self, request: &StageLeaseRequest) -> Result<StageLeaseReceipt, String> {
        self.other_effects.ensure_stage(request)
    }
    fn discard_stage_receipt(&self, receipt: StageLeaseReceipt) -> Result<(), String> {
        self.other_effects.discard_stage_receipt(receipt)
    }
    fn open_write(
        &self,
        request: StageWriteRequest,
        on_closed: Box<dyn FnOnce(Result<(), String>) + Send>,
    ) -> Result<OpenedStageWrite, String> {
        self.other_effects.open_write(request, on_closed)
    }
    fn stage_file(
        &self,
        request: StageWriteRequest,
        source: &ParcelFileDescriptor,
        sensitive: bool,
    ) -> Result<(), String> {
        self.other_effects.stage_file(request, source, sensitive)
    }
    fn stage_via_hard_link(&self, stage: &StageLease, target: &str) -> Result<(), String> {
        self.other_effects.stage_via_hard_link(stage, target)
    }
    fn open_read(&self, stage: &StageLease, name: &str) -> Result<ParcelFileDescriptor, String> {
        self.other_effects.open_read(stage, name)
    }
    fn list_stage(&self, stage: &StageLease) -> Result<Vec<String>, String> {
        self.other_effects.list_stage(stage)
    }
    fn create_remove_marker(&self, stage: &StageLease, marker_name: &str) -> Result<(), String> {
        self.other_effects.create_remove_marker(stage, marker_name)
    }
    fn remove_path(&self, stage: &StageLease, name: &str) -> Result<(), String> {
        self.other_effects.remove_path(stage, name)
    }
    fn verify_checksum_signature(
        &self,
        checksums: &[NativeChecksum],
        signature: &[u8],
    ) -> Result<(), String> {
        self.other_effects
            .verify_checksum_signature(checksums, signature)
    }
    fn request_checksums(
        &self,
        request: PackageChecksumRequest,
        completion: Box<dyn FnOnce(Vec<NativeApkChecksum>) + Send>,
    ) -> Result<(), PackageChecksumStartError> {
        self.other_effects.request_checksums(request, completion)
    }
    fn reconcile_stages(
        &self,
        volume_uuid: Option<&str>,
        claimed: Vec<StageLeaseRequest>,
    ) -> Result<Vec<StageLeaseReceipt>, String> {
        self.other_effects.reconcile_stages(volume_uuid, claimed)
    }
    fn release_stage_lease(&self, lease: StageLease) -> Result<(), String> {
        self.other_effects.release_stage_lease(lease)
    }
    fn prepare_data_loader(
        &self,
        sessions: SessionSetWork,
        generation: u64,
        progress: Arc<dyn Fn(i32, f32) + Send + Sync>,
        fatal: Arc<dyn Fn(i32, String) + Send + Sync>,
        system_unrecoverable: Arc<dyn Fn(i32) + Send + Sync>,
        completion: Box<dyn FnOnce(DataLoaderPreparationResult) + Send>,
    ) -> Result<(), String> {
        self.other_effects.prepare_data_loader(
            sessions,
            generation,
            progress,
            fatal,
            system_unrecoverable,
            completion,
        )
    }
    fn release_data_loader(
        &self,
        session: SessionInstallWork,
        reason: DataLoaderReleaseReason,
    ) -> Result<(), String> {
        self.other_effects.release_data_loader(session, reason)
    }
    fn incremental_finalization_capability(
        &self,
        session_id: i32,
        generation: u64,
    ) -> Result<Option<IncrementalInstallFinalizationCapability>, String> {
        self.other_effects
            .incremental_finalization_capability(session_id, generation)
    }
    fn on_system_data_loader_unrecoverable(
        &self,
        session: SessionInstallWork,
    ) -> Result<(), String> {
        self.other_effects
            .on_system_data_loader_unrecoverable(session)
    }
    fn verify_session(
        &self,
        sessions: SessionSetWork,
        completion: Box<dyn FnOnce(Result<(), (i32, String)>) + Send>,
    ) -> Result<(), String> {
        self.verification_authority
            .verify_session(sessions, completion)
    }

    fn install_session(
        &self,
        sessions: SessionSetWork,
        no_kill_observers: Vec<PackageInstallerNoKillInstallObserverRegistration>,
        completion: Box<dyn FnOnce(Result<InstallCompletion, (i32, String)>) + Send>,
    ) -> Result<(), String> {
        self.start_install(sessions, no_kill_observers, false, completion)
    }

    fn restore_staged_session(
        &self,
        sessions: SessionSetWork,
        no_kill_observers: Vec<PackageInstallerNoKillInstallObserverRegistration>,
        completion: Box<dyn FnOnce(Result<InstallCompletion, (i32, String)>) + Send>,
    ) -> Result<(), String> {
        self.start_install(sessions, no_kill_observers, true, completion)
    }

    fn request_preapproval(
        &self,
        session: SessionInstallWork,
        details: NativePreapprovalDetails,
        completion: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String> {
        self.other_effects
            .request_preapproval(session, details, completion)
    }
    fn abort_staged_session(&self, session_id: i32, stages: Vec<StageLease>) -> Result<(), String> {
        self.other_effects.abort_staged_session(session_id, stages)
    }
    fn remove_stage(&self, session_id: i32, stage: StageLease) -> Result<(), String> {
        self.other_effects.remove_stage(session_id, stage)
    }
    fn handoff_package_session_committed(
        &self,
        event: PackageSessionCommitEvent,
    ) -> Result<(), String> {
        self.other_effects.handoff_package_session_committed(event)
    }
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
    ) -> Result<(), String> {
        self.other_effects.uninstall(
            package_name,
            version_code,
            caller_package,
            flags,
            user_id,
            calling_uid,
            silent,
            existing_only,
            completion,
        )
    }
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
    ) -> Result<(), String> {
        self.other_effects.install_existing(
            package_name,
            install_flags,
            install_reason,
            user_id,
            calling_uid,
            install_restricted,
            allowlisted_permissions,
            completion,
        )
    }
    fn check_install_constraints(
        &self,
        request_id: u64,
        package_names: Vec<String>,
        constraints: NativeInstallConstraints,
        timeout_millis: i64,
        completion: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String> {
        self.other_effects.check_install_constraints(
            request_id,
            package_names,
            constraints,
            timeout_millis,
            completion,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallSessionParams::NativeInstallSessionParams;
    use crate::native_package_service::install_broadcast_consumer::{
        PackageInstallBroadcastBehavior, PackageInstallBroadcastConfigurationRecipients,
        PackageInstallBroadcastInstallerFacts, PackageInstallBroadcastKind,
        PackageInstallBroadcastLeaf, PackageInstallBroadcastStep,
        PackageInstallBroadcastUserTargets, PackageInstallBroadcastVisibility,
    };
    use std::collections::BTreeMap;

    fn empty_post_restore_state(next_token: i32) -> PackageInstallPostRestoreState {
        PackageInstallPostRestoreState {
            next_token,
            pending: BTreeMap::new(),
        }
    }

    #[test]
    fn post_restore_tokens_are_positive_and_process_local() {
        let mut state = empty_post_restore_state(1);
        let mut reserved = BTreeSet::new();
        let first = state.allocate_token(&reserved).unwrap();
        reserved.insert(first);
        assert_eq!(first, 1);
        assert_eq!(state.allocate_token(&reserved).unwrap(), 2);

        let mut overflowed = empty_post_restore_state(-17);
        assert_eq!(overflowed.allocate_token(&BTreeSet::new()).unwrap(), 1);
    }

    #[test]
    fn post_restore_token_wraps_without_persisted_generation() {
        let mut state = empty_post_restore_state(i32::MAX);
        let mut reserved = BTreeSet::new();
        let last = state.allocate_token(&reserved).unwrap();
        reserved.insert(last);
        assert_eq!(last, i32::MAX);
        assert_eq!(state.next_token, 1);
        assert_eq!(state.allocate_token(&reserved).unwrap(), 1);
    }

    fn leaf(session_id: i32, staged: bool, stage: StageLocation) -> SessionInstallWork {
        SessionInstallWork {
            session_id,
            user_id: 10,
            original_installer_uid: 1_001_234,
            original_installer_package: "com.example.installer".to_owned(),
            installer_uid: 1_001_234,
            installer_package: Some("com.example.installer".to_owned()),
            installer_package_uid: 1_001_234,
            installer_attribution_tag: None,
            initiating_package: Some("com.example.installer".to_owned()),
            originating_package: None,
            update_owner_package: None,
            params: NativeInstallSessionParams {
                mode: MODE_FULL_INSTALL,
                appPackageName: Some("com.example.app".to_owned()),
                staged,
                ..Default::default()
            },
            stage: Some(stage),
            parent_session_id: INVALID_SESSION_ID,
            child_session_ids: Vec::new(),
            created_millis: 1,
            committed_millis: 2,
            committed: true,
            sealed: true,
            session_ready: staged,
            session_applied: false,
            session_failed: false,
            session_error_code: 0,
            session_error_message: String::new(),
            permissions_accepted: true,
            package_name: Some("com.example.app".to_owned()),
            version_code: 1,
            files: Vec::new(),
            checksums: BTreeMap::new(),
            has_app_metadata: false,
            data_loader_finished: false,
            data_loader_generation: 0,
            incremental_finalization: None,
        }
    }

    fn replacement_broadcast_input(
        session_id: i32,
        kill_app: bool,
    ) -> PackageInstallPostCommitBroadcastInput {
        PackageInstallPostCommitBroadcastInput {
            readiness: PackageInstallPostCommitReadiness::new(true, true, true, true).unwrap(),
            leaf: PackageInstallBroadcastLeaf {
                session_id,
                package_name: "com.example.app".to_owned(),
                app_id: 10_123,
                broadcast_app_id: 10_123,
                kind: PackageInstallBroadcastKind::Update,
            },
            installer: PackageInstallBroadcastInstallerFacts {
                installer_package: Some("com.example.installer".to_owned()),
                previous_installer_package: Some("com.example.installer".to_owned()),
                data_loader_type: DATA_LOADER_NONE,
            },
            users: PackageInstallBroadcastUserTargets {
                update_users: vec![10],
                ..Default::default()
            },
            visibility: PackageInstallBroadcastVisibility::default(),
            behavior: PackageInstallBroadcastBehavior {
                static_shared_library: false,
                launched_for_restore: false,
                install_system: false,
                virtual_preload: false,
                all_new_users: false,
                data_removed: false,
                kill_app,
                no_kill_observer_dispatch: None,
            },
            configuration_recipients: PackageInstallBroadcastConfigurationRecipients::default(),
        }
    }

    #[test]
    fn post_commit_event_is_armed_only_from_registered_no_kill_result() {
        let transaction = PackageInstallTransaction::new(
            71,
            vec![PackageInstallLeafOutcome {
                session_id: 71,
                user_id: 10,
                package_name: "com.example.app".to_owned(),
                package_uid: 1_010_123,
                replacing: true,
                effective_kill_app: false,
            }],
            vec![replacement_broadcast_input(71, false)],
        )
        .unwrap();
        let events = transaction.into_post_commit_broadcasts(&[71]).unwrap();
        assert!(matches!(
            events[0].broadcast_envelope().unwrap().steps().first(),
            Some(PackageInstallBroadcastStep::NoKillObserverArmed(dispatch))
                if dispatch.session_id() == 71
        ));
    }

    #[test]
    fn transaction_rejects_requested_kill_disagreement() {
        assert!(PackageInstallTransaction::new(
            72,
            vec![PackageInstallLeafOutcome {
                session_id: 72,
                user_id: 10,
                package_name: "com.example.app".to_owned(),
                package_uid: 1_010_123,
                replacing: true,
                effective_kill_app: false,
            }],
            vec![replacement_broadcast_input(72, true)],
        )
        .err()
        .unwrap()
        .contains("post-commit facts disagree"));
    }

    #[test]
    fn restore_targets_include_only_fresh_leaves_and_map_all_users_to_system() {
        let mut fresh_broadcast = replacement_broadcast_input(74, true);
        fresh_broadcast.leaf.kind = PackageInstallBroadcastKind::NewInstall;
        let transaction = PackageInstallTransaction::new(
            74,
            vec![PackageInstallLeafOutcome {
                session_id: 74,
                user_id: USER_ALL,
                package_name: "com.example.app".to_owned(),
                package_uid: 10_123,
                replacing: false,
                effective_kill_app: true,
            }],
            vec![fresh_broadcast],
        )
        .unwrap();

        let targets = fresh_install_restore_targets(&transaction);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].session_id, 74);
        assert_eq!(map_backup_restore_user(targets[0].user_id), USER_SYSTEM);

        let update = PackageInstallTransaction::new(
            75,
            vec![PackageInstallLeafOutcome {
                session_id: 75,
                user_id: 10,
                package_name: "com.example.app".to_owned(),
                package_uid: 1_010_123,
                replacing: true,
                effective_kill_app: true,
            }],
            vec![replacement_broadcast_input(75, true)],
        )
        .unwrap();
        assert!(fresh_install_restore_targets(&update).is_empty());
    }

    #[test]
    fn install_generation_accepts_storage_owned_directory_and_container_stages() {
        let directory = SessionSetWork {
            root_session_id: 41,
            sessions: vec![leaf(
                41,
                false,
                StageLocation::Directory("/data/app/vmdl41.tmp".to_owned()),
            )],
        };
        assert!(validate_session_set(&directory, false).is_ok());

        let container = SessionSetWork {
            root_session_id: 42,
            sessions: vec![leaf(
                42,
                false,
                StageLocation::ExternalContainer("smdl42.tmp".to_owned()),
            )],
        };
        assert!(validate_session_set(&container, false).is_ok());
    }

    #[test]
    fn install_generation_accepts_package_less_shell_installer_identity() {
        let mut session = leaf(
            43,
            false,
            StageLocation::Directory("/data/app/vmdl43.tmp".to_owned()),
        );
        session.original_installer_uid = 2_000;
        session.original_installer_package.clear();
        session.installer_uid = 2_000;
        session.installer_package = None;
        session.installer_package_uid = INVALID_UID;
        assert!(validate_session_set(
            &SessionSetWork {
                root_session_id: 43,
                sessions: vec![session],
            },
            false,
        )
        .is_ok());
    }

    #[test]
    fn install_generation_rejects_incomplete_data_loader_and_staged_restore() {
        let mut streaming = leaf(
            51,
            false,
            StageLocation::Directory("/data/app/vmdl51.tmp".to_owned()),
        );
        streaming.params.dataLoaderType = DATA_LOADER_STREAMING;
        assert!(validate_session_set(
            &SessionSetWork {
                root_session_id: 51,
                sessions: vec![streaming],
            },
            false,
        )
        .unwrap_err()
        .contains("DataLoader generation"));

        let mut restored = leaf(
            52,
            true,
            StageLocation::Directory("/data/app/vmdl52.tmp".to_owned()),
        );
        restored.session_ready = false;
        assert!(validate_session_set(
            &SessionSetWork {
                root_session_id: 52,
                sessions: vec![restored],
            },
            true,
        )
        .unwrap_err()
        .contains("not ready"));
    }

    #[test]
    fn install_generation_rejects_incremental_without_finalize_capability() {
        let mut incremental = leaf(
            53,
            false,
            StageLocation::Directory("/data/app/vmdl53.tmp".to_owned()),
        );
        incremental.params.dataLoaderType = DATA_LOADER_INCREMENTAL;
        incremental.data_loader_finished = true;
        incremental.data_loader_generation = 7;
        assert!(validate_session_set(
            &SessionSetWork {
                root_session_id: 53,
                sessions: vec![incremental],
            },
            false,
        )
        .unwrap_err()
        .contains("capability presence"));
    }

    #[test]
    fn install_generation_rejects_reordered_multi_package_children() {
        let mut root = leaf(60, false, StageLocation::Directory("/unused".to_owned()));
        root.params.multiPackage = true;
        root.params.mode = 0;
        root.params.appPackageName = None;
        root.package_name = None;
        root.stage = None;
        root.child_session_ids = vec![61, 62];

        let mut first = leaf(
            61,
            false,
            StageLocation::Directory("/data/app/vmdl61.tmp".to_owned()),
        );
        first.parent_session_id = 60;
        let mut second = leaf(
            62,
            false,
            StageLocation::Directory("/data/app/vmdl62.tmp".to_owned()),
        );
        second.parent_session_id = 60;
        let error = validate_session_set(
            &SessionSetWork {
                root_session_id: 60,
                sessions: vec![root, second, first],
            },
            false,
        )
        .unwrap_err();
        assert!(error.contains("root graph"));
    }

    #[test]
    fn install_generation_rejects_duplicate_packages_before_mutation() {
        let mut root = leaf(70, false, StageLocation::Directory("/unused".to_owned()));
        root.params.multiPackage = true;
        root.params.mode = 0;
        root.params.appPackageName = None;
        root.package_name = None;
        root.stage = None;
        root.child_session_ids = vec![71, 72];

        let mut first = leaf(
            71,
            false,
            StageLocation::Directory("/data/app/vmdl71.tmp".to_owned()),
        );
        first.parent_session_id = 70;
        let mut second = leaf(
            72,
            false,
            StageLocation::Directory("/data/app/vmdl72.tmp".to_owned()),
        );
        second.parent_session_id = 70;
        let error = validate_session_set(
            &SessionSetWork {
                root_session_id: 70,
                sessions: vec![root, first, second],
            },
            false,
        )
        .unwrap_err();
        assert!(error.contains("repeats package"));
    }
}
