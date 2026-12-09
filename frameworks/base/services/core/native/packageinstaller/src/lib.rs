// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 PackageInstaller owner: typed Binder, session authority, and persistence.

// Public behavior is specified by the owner-specific AIDL; repeating every
// transaction contract on the Rust transport would obscure the state machine.
#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_package_installer;

/// Original PackageInstallerService stage-name classification, also consumed by PMS scans.
pub fn is_stage_name(name: &str) -> bool {
    (name.starts_with("vmdl") && name.ends_with(".tmp"))
        || (name.starts_with("smdl") && name.ends_with(".tmp"))
        || name.starts_with("smdl2tmp")
}

mod apk_lite;
mod binder_service;
mod gentle_update;
mod persistence;
mod production;
mod state;
mod storage;
mod streaming;
mod system_server;
mod validation;

pub(crate) use binder_service::NativePackageInstallerService;
pub use binder_service::{
    PackageInstallerCallbackTarget,
    OpenedStageWrite,
    PackageChecksumRequest,
    PackageChecksumStartError,
    PackageInstallerEffects,
    PackageInstallerLowStorageSource,
    PackageInstallerNoKillInstallObserver,
    PackageInstallerNoKillInstallObserverRegistration,
    PackageInstallerScheduler,
    PackageInstallerStagedApexTransitionObserver,
    PackageInstallerStagedSessionSource,
    StageWriteControl,
    StageWriteRequest,
    StagedApexTransitionRegistration,
    StagedRestoreBootFacts,
    StagedSessionRestoreBatch,
    StagedSessionRestoreBatchEntry,
    StagedSessionRestoreBatchResult,
    StagedSessionRestoreOutcome,
    StagedSessionRestoreTerminalAction,
    TrustedInstallerPolicy,
};
#[cfg(not(native_services_image))]
pub use binder_service::{PackageInstallerUserPredicate};
#[cfg(not(native_services_image))]
pub use native_framework::native_package_installer_client::{
    NativePackageInstallerClient, NativePackageInstallerSessionClient, RequestChecksumsError,
};
pub use persistence::{SessionSnapshot, SessionStore};
pub use production::{
    NativePackageInstallerPlatformEnvironmentSource,
    PackageInstallerActivityManagerEffectsSource,
    PackageInstallerApexEnvironmentSource,
    PackageInstallerAppOpsEnvironmentSource,
    PackageInstallerConfigurationEnvironmentSource,
    PackageInstallerConstraintEffectsSource,
    PackageInstallerDevicePolicyEnvironmentSource,
    PackageInstallerInstallVolumeResourcesSource,
    PackageInstallerInstallVolumeSettingsSource,
    PackageInstallerInstallVolumeStorageSource,
    PackageInstallerInstallVolumeSystemPropertiesSource,
    PackageInstallerPackageEffectsSource,
    PackageInstallerPackageEnvironmentSource,
    PackageInstallerPermissionEnvironmentSource,
    PackageInstallerPlatformEnvironmentSource,
    PackageInstallerSessionCommitBroadcastConsumer,
    PackageInstallerStagingEffectsSource,
    PackageInstallerSystemConfigEnvironmentSource,
    PackageInstallerUiEffectsSource,
    PackageInstallerUserEnvironmentSource,
    PackageInstallerVerificationEffectsSource,
    PackageInstallerOperationEffects,
    ProductionPackageInstallerEffects,
    ProductionPackageInstallerEnvironment,
};
#[cfg(not(native_services_image))]
pub use production::{
    NativePackageInstallerInstallVolumeSystemPropertiesSource,
    PackageInstallerStreamingEffectsSource,
};
pub use gentle_update::{
    NativeGentleUpdateConstraintEffects, PackageInstallerUidImportanceCallback,
    PackageInstallerUidImportanceRegistration, PackageInstallerUidImportanceSource,
};
pub use state::{
    DataLoaderPreparationResult,
    DataLoaderReleaseReason,
    InstallCompletion,
    InstalledSession,
    PackageInstallerEnvironment,
    PackageInstallerCallbackComputer,
    PackageInstallerInstallVolumeCallerContext,
    PackageInstallerInstalledPackagePlacement,
    PackageInstallerInstalledValidationFacts,
    PackageInstallerPackageSnapshot,
    PackageInstallerPackageSnapshotReceipt,
    PackageInstallerPrivateVolume,
    PackageSessionCommitBroadcastProjection,
    PackageSessionCommitEvent,
    ReadyStagedApexSession,
    SessionInstallWork,
    SessionSetWork,
    StageDirectoryIdentity,
    StageLease,
    StageLeaseReceipt,
    StageLeaseRequest,
    StageLocation,
    INSTALL_APEX,
};
#[cfg(not(native_services_image))]
pub use state::{
    CommitValidation,
    DataLoaderContinuation,
    InstallerWork,
    InstallerWorkResult,
    NativePackageInstallerAuthority,
    PackageSessionCommitBroadcastTarget,
    PackageSessionCommitBroadcastTargetKind,
    SessionEvent,
    SessionEventKind,
    StageLeaseAcquire,
    ValidatedSession,
    MAX_APP_METADATA_BYTES,
};
pub use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallSessionParams::NativeInstallSessionParams;
pub use storage::{
    StageWriteFailure,
    PackageInstallerInheritedFileSource, PackageInstallerInheritedMaterialization,
    PackageInstallerMaterializedInheritedFile, PackageInstallerStorage,
    PackageInstallerValidationFile, PackageInstallerValidationFileIdentity,
    PackageInstallerValidationStorageError,
};
pub use streaming::{
    IncrementalInstallFinalizationCapability,
    IncrementalPerUidReadTimeout,
    IncrementalServiceHandle,
    PackageInstallerResolvedInheritedLink,
    PackageInstallerStreamingAdapter,
    PackageInstallerStreamingStorage,
    PackageInstallerStreamingStorageFile,
    PackageInstallerStreamingStorageInputs,
    PackageInstallerStreamingStorageModeInputs,
};
#[cfg(not(native_services_image))]
pub use streaming::{
    PackageInstallerStreamingCompletion,
    PackageInstallerStreamingExecutor,
    PackageInstallerStreamingFatal,
    PackageInstallerStreamingProgress,
    PackageInstallerSystemDataLoaderUnrecoverable,
};
pub use system_server::{
    compose_native_package_installer_for_boot_restore,
    NativePackageInstallerBootSystemServerDependencies,
    PackageInstallerPackagePublicationSource,
    UnpublishedNativePackageInstallerOwner,
};
#[cfg(not(native_services_image))]
pub use system_server::{
    compose_native_package_installer,
    NativePackageInstallerSystemServerDependencies,
    PackageInstallerPackageOwnerAttachment,
    PackageInstallerStorageSources,
    PACKAGE_INSTALLER_THREAD_NAME,
};
#[cfg(not(native_services_image))]
pub use validation::PackageInstallerSessionValidationError;
