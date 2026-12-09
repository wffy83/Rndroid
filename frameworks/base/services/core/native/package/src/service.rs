// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Rust implementation of AOSP's existing `IPackageManagerNative` Binder contract.
//!
//! The service is intentionally not registered by a process host until every method has an
//! authoritative source. Implemented query paths use an immutable Package owner snapshot; gaps
//! fail the transaction instead of publishing false readiness or silently falling back to Java.

#[cfg(not(native_services_image))]
extern crate self as native_package_service;
#[cfg(not(native_services_image))]
extern crate native_activity_manager_runtime;
#[cfg(not(native_services_image))]
extern crate native_app_hibernation_internal_client;
#[cfg(not(native_services_image))]
extern crate native_package_state;
#[cfg(not(native_services_image))]
extern crate native_permission_client;
#[cfg(not(native_services_image))]
extern crate native_permission_state;
#[cfg(not(native_services_image))]
extern crate native_platform_compat_runtime;
#[cfg(not(native_services_image))]
extern crate native_system_config;
#[cfg(not(native_services_image))]
extern crate native_system_service;
#[cfg(not(native_services_image))]
extern crate native_user_client;
#[cfg(not(native_services_image))]
extern crate native_user_package_install_user_facts;

#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

pub use crate::native_package_state::package_list::JournalFailure;
use crate::native_package_state::settings::CertificateBytes;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod account_consumer;
pub mod activity_manager_consumer;
mod apex;
pub mod app_data;
#[cfg(target_os = "android")]
mod user_app_data;
#[cfg(target_os = "android")]
mod critical_info;
pub mod app_hibernation_consumer;
mod app_standby_consumer;
pub mod appops_consumer;
pub mod backup_projection;
mod changed_packages_tracker;
mod computer;
mod preferred_activity_decision;
#[cfg(target_os = "android")]
mod package_property;
#[cfg(target_os = "android")]
mod enabled_settings;
#[cfg(target_os = "android")]
mod instant_app_installer;
#[cfg(target_os = "android")]
mod pending_broadcasts;
#[cfg(target_os = "android")]
mod local_service;
#[cfg(target_os = "android")]
pub(crate) mod manager_local;
mod module_info;
#[cfg(target_os = "android")]
mod package_observer;
mod resolve_intent_helper;
pub mod storage_local;
#[cfg(target_os = "android")]
mod test_utility_service;
mod usage_stats_consumer;
#[cfg(target_os = "android")]
pub use local_service::ContextResources as PackageContextResources;
#[cfg(target_os = "android")]
pub use local_service::PackageManagerInternalImpl;
pub use local_service::PackageManagerLocalServiceLease;
#[cfg(target_os = "android")]
pub use package_observer::{PackageList, PackageListObserver};
/// References published by the same in-progress PMS construction, not a second owner.
#[cfg(target_os = "android")]
pub struct PackageConstruction {
    internal: Arc<PackageManagerInternalImpl>,
    local: Arc<manager_local::PackageManagerLocalImpl>,
    service_identity: Arc<test_utility_service::PackageManagerServiceIdentity>,
}
#[cfg(target_os = "android")]
pub use module_info::ModuleInfoContextSource;
pub mod compat_consumer;
#[cfg(target_os = "android")]
mod cross_profile_apps_consumer;
#[cfg(target_os = "android")]
mod pre_boot_receiver_query;
#[cfg(target_os = "android")]
pub use pre_boot_receiver_query::NativePreBootPackageAdapter;
pub mod dataloader_consumer;
#[cfg(target_os = "android")]
mod device_policy_profile_broadcast_consumer;
pub mod domain_verification_consumer;
pub mod install_broadcast_consumer;
mod overlay_consumer;
mod package_binder;
mod application_category;
#[cfg(target_os = "android")]
mod resource_ids {
    include!(concat!(env!("OUT_DIR"), "/package_service_resource_ids.rs"));
}
pub mod permission_attribution_consumer;
#[cfg(target_os = "android")]
pub mod launcher_apps_consumer;
pub mod permission_consumer;
pub mod permission_controller_consumer;
#[cfg(target_os = "android")]
mod permission_policy_projection;
mod resource_assets_consumer;
pub mod restrictions_consumer;
mod restrictions_persistence;
pub mod role_consumer;
pub mod role_state_hash_consumer;
mod rollback_health_consumer;
mod sensor_privacy_consumer;
mod settings_persistence;
mod settings_provider_consumer;
mod shutdown;
mod staging_manager_consumer;
#[cfg(target_os = "android")]
mod storage_event_helper;
#[cfg(target_os = "android")]
mod system_application_consumer;
pub mod system_data_loader_removal_consumer;
#[cfg(target_os = "android")]
mod system_ready;
pub mod uninstall_activity_manager_consumer;

pub use crate::native_package_state::user_state::OverlayPaths;
pub use overlay_consumer::{
    PackageOverlayFactsSource,
    PackageOverlayPathsUpdate,
    PackageOverlayPolicyInputs,
    PackageOverlaySystemConfigSource,
    PackageOverlayUserSnapshot,
};
#[cfg(not(native_services_image))]
pub use overlay_consumer::{PackageOverlayPackageFacts, PackageOverlayTargetFacts};
pub use resource_assets_consumer::{PackageResourceAssetFactsSource, PackageResourceAssetQuery};
#[cfg(not(native_services_image))]
pub use resource_assets_consumer::{
    PackageResourceAssetProjection,
    PackageResourceSplitAsset,
    PackageResourceSplitDependency,
};
pub use rollback_health_consumer::{PackageRollbackLoggingParentFactsSource};
#[cfg(not(native_services_image))]
pub use rollback_health_consumer::{PackageRollbackLoggingParent, PackageRollbackLoggingParentProjection};
pub use settings_provider_consumer::{PackageSettingsProviderFactsSource, PackageSettingsProviderPackageFacts};
#[cfg(not(native_services_image))]
pub use settings_provider_consumer::{PackageSettingsProviderUidOwnership};
#[cfg(not(native_services_image))]
pub use staging_manager_consumer::PackageStagingManagerDataIdentity;
#[cfg(target_os = "android")]
#[cfg(not(native_services_image))]
pub use system_application_consumer::{
    PackageSystemApplicationAppDataFacts, PackageSystemApplicationAppDataProjection,
    PackageSystemApplicationJoinKey, PackageSystemApplicationProjection,
};
#[cfg(target_os = "android")]
pub use system_ready::{
    NativePackageSystemReadySettingsOwner, PackageSystemReadyAppsFilterObserver,
    PackageSystemReadyAppsFilterRegistration, PackageSystemReadyAppsFilterSource,
    PackageSystemReadyCarrierAppsSource, PackageSystemReadyCompatApplication,
    PackageSystemReadyDefaultPermissionAuthority, PackageSystemReadySettingsObserver,
    PackageSystemReadySettingsRegistration, PackageSystemReadySettingsSource,
};

#[cfg(target_os = "android")]
pub use package_binder::{
    PackageMetadataQuerySources, PACKAGE_NATIVE_SERVICE_NAME, PACKAGE_SERVICE_NAME,
};
pub use shutdown::{
    NativePackageManagerShutdownEndpoint,
    PackageManagerShutdownDependencies,
    PackageShutdownPersistence,
    PackageWatchdogShutdownEndpoint,
};
#[cfg(not(native_services_image))]
pub use shutdown::{NOTIFY_PACKAGE_USE_REASONS_COUNT};

#[cfg(target_os = "android")]
pub use cross_profile_apps_consumer::{
    NativeCrossProfileAppsPackageAdapter,
    PackageCrossProfileDirectBootMatch,
};
#[cfg(target_os = "android")]
#[cfg(not(native_services_image))]
pub use cross_profile_apps_consumer::{
    PackageCrossProfileBroadcastReceiver,
    PackageCrossProfileResolvedActivity,
};
#[cfg(target_os = "android")]
pub use device_policy_profile_broadcast_consumer::NativeDevicePolicyProfileBroadcastPackageAdapter;
pub use permission_controller_consumer::{PackageRuntimePermissionBackupPackageFacts};
#[cfg(not(native_services_image))]
pub use permission_controller_consumer::{
    PackageRuntimePermissionBackupRequery,
    PackageRuntimePermissionBackupSnapshot,
};
#[cfg(target_os = "android")]
pub use permission_policy_projection::{
    PackagePermissionPolicyBroadcastAction, PackagePermissionPolicyBroadcastDeliveryEndpoint,
    PackagePermissionPolicyDeliveredBroadcast, PackagePermissionPolicyPackageBroadcastObserver,
    PackagePermissionPolicyPackageObserver, PackagePermissionPolicyPackageSnapshot,
    PackagePermissionPolicyProjection, PackageRuntimePermissionGrantSnapshot,
    PackageRuntimePermissionGrantStateConsumer, PackageRuntimePermissionIdentity,
};
#[cfg(target_os = "android")]
pub use restrictions_consumer::PackageRestrictionsSource;
pub use role_consumer::NativeRoleLegacyPackageAdapter;

#[cfg(target_os = "android")]
use activity_manager_consumer::{
    ActivityManagerPackageConsumer, ActivityManagerPermissionGidSource,
    BackupAgentProcessStartPackageFactsSource, BackupAgentSingletonPackageSource,
    ContentProviderPackageFactsSource, PackageExternalStorageServiceFactsSource,
    PackageProcessStartabilitySource,
};
#[cfg(target_os = "android")]
use apex::{ActiveApexInfoSource, ApexContainerInfo, ApexContainerInfoSource};
use apex::{ApexInfo, ApexInfoSource, NativeApexInfoSource};
#[cfg(target_os = "android")]
use app_data::{
    AppDataCleanupUser, AppDataPackage, AppDataPrepareUser, BootAppDataCreateRequest,
    PackageDataOwner, PrepareAppDataReport, STORAGE_CE, STORAGE_DE,
};
use binder::{
    BinderFeatures, DeathRecipient, ExceptionCode, IBinder, Interface, SpIBinder, Status, Strong,
    ThreadState,
};
#[cfg(target_os = "android")]
use dataloader_consumer::PackageDataLoaderResolver;
#[cfg(target_os = "android")]
pub use domain_verification_consumer::PackageDomainVerificationLegacyStatusAdapter;
#[cfg(target_os = "android")]
use domain_verification_consumer::{
    domain_verification_package_facts_from_snapshot, PackageDomainVerificationLifecycleAdapter,
    PackageDomainVerificationLifecycleEvent, PackageDomainVerificationRemovalSettingsTransaction,
};
#[cfg(target_os = "android")]
use install_broadcast_consumer::PackageInstallPackageCallbacks;
#[cfg(target_os = "android")]
use crate::native_activity_manager_runtime::user_controller::UserControllerAuthority;
use native_framework::native_binder_process::{
    calling_work_source_uid, BinderTransactionContext, UNSET_WORK_SOURCE_UID,
};
use native_framework::native_handler_runtime::{CallbackFailure, Handler};
#[cfg(target_os = "android")]
use native_framework::native_handler_runtime::{HandlerExecutor, MessageOptions, TypedEventDispatcher, TypedHandler};
#[cfg(target_os = "android")]
use native_framework::native_package_parsing::{
    CurrentSigner as PackageParsingCurrentSigner, PackageLite as PackageParsingPackageLite,
    PackageLiteSplit as PackageParsingPackageLiteSplit,
    PastSigningCertificate as PackageParsingPastSigningCertificate,
    SignatureSchemeVersion as PackageParsingSignatureSchemeVersion,
    SigningDetails as PackageParsingSigningDetails,
};
use crate::native_package_state::abi::PackageAbiEnvironment;
#[cfg(target_os = "android")]
use crate::native_package_state::abi::{BootRuntimeAbiFacts, PackageAbiProjection};
use crate::native_package_state::apps_filter::AppsFilterState;
use crate::native_package_state::features::FeatureRegistry;
#[cfg(target_os = "android")]
use crate::native_package_state::install::{
    apply_reconciled_working_metadata, apply_reconciled_working_runtime,
    commit_prepared_install_filesystem_with_domain_verification, InstallCommitOutcome, InstallError,
    InstallRuntimeInfo, PreparedFilesystemCommitInputs, ReconciledInstallBatch,
};
use crate::native_package_state::manifest::{
    ManifestPermissionDefinition, PackageManifest, PackageManifestRegistry,
};
pub use crate::native_package_state::manifest::ManifestRequestedPermissions;
use crate::native_package_state::package_list::{
    AppIdName, InstallSource, PackageRecord, PackageRegistry, PER_USER_RANGE,
};
#[cfg(target_os = "android")]
use crate::native_package_state::resilient::ReadOutcome;
use crate::native_package_state::resources::{FrameworkPackageConfig, FrameworkResources};
use crate::native_package_state::settings::PackageSettingsRegistry;
pub use crate::native_package_state::settings::{
    PackageDomainSetIdSource, PackageDomainVerificationSettingsFragments,
    PackageLegacyPermissionRecord,
};
/// Permission-owned physical-file grant record, reused without a Package-specific codec.
#[cfg(target_os = "android")]
pub use native_permission_persistence::RuntimePermissionRecord;

/// Original readLegacyPermissionStateTEMP projection from the restored Settings authority.
#[cfg(target_os = "android")]
#[derive(Clone, Debug)]
pub struct PackageLegacyUidPermissionState {
    /// Original PackageSetting name, including a nullable parsed-package setting.
    pub package_name: String,
    /// Same PackageSetting/shared-user appId.
    pub app_id: u32,
    /// Real UserManager user, including pre-created users.
    pub user_id: u32,
    /// Original per-package installPermissionsFixed bit.
    pub install_permissions_fixed: bool,
    /// Original per-user LegacyPermissionState missing marker.
    pub missing: bool,
    /// Complete legacy grant/flags read by the Settings owner.
    pub permissions: Vec<RuntimePermissionRecord>,
}

/// PermissionManager's original writeLegacyPermissionsTEMP projection, not a second registry.
pub trait PackageLegacyPermissionsSource: Send + Sync {
    /// Reads one of the two original registries under Permission's own lock.
    fn legacy_permissions(&self, trees: bool)
        -> Result<Vec<PackageLegacyPermissionRecord>, String>;
}
use crate::native_package_state::staging::ApexSessionQuery;
use crate::native_package_state::uid_state::{app_id, is_sdk_sandbox_uid, UidOwnerRegistry};
use crate::native_package_state::user_state::{PackageUserStateRegistry, PackageUserStates};
use crate::native_package_state::visibility::{
    PackageQueryCaller, PackageVisibility, PackageVisibilityState,
};
#[cfg(target_os = "android")]
use crate::native_package_state::{
    boot::{can_reuse_cached_scan_identity, prepare_package_boot, read_package_user_states, PackageBootConfig},
    package_boot_facts::{
        current_build_fingerprint,
        current_package_partitions_fingerprint as mounted_package_partitions_fingerprint,
        is_file_encrypted,
    },
    removal::{
        commit_removal_filesystem, reconcile_removal, ReconciledRemoval, RemovalFilesystemCommit,
        RemovalFilesystemState, RemovalFlags, RemovalKind, RemovalRequest,
    },
    scanner::{ActiveApex, BootScanner},
    selinux_mmac::{LiveSelinuxMmacPolicy, PackageSeInfoSource},
    shared_libraries::{SharedLibraryConfigLoad, SharedLibraryKind, SharedLibraryRegistry},
};
#[cfg(target_os = "android")]
use crate::native_system_service::{SystemServerInitFuture, SystemServerInitThreadPoolError};
#[cfg(target_os = "android")]
use crate::native_platform_compat_runtime::ExplicitIntentFilterCompatSource;
use crate::native_user_client::{
    UserDataPreparerPackageLock, UserDataPreparerPackageLockGuard, UserIntentFilter,
    UserPackageEffects, UserPackageLock, UserPackageLockGuard, UserSystemPackage,
};
#[cfg(target_os = "android")]
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::INativePackageManager::INativePackageManager;
#[cfg(target_os = "android")]
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::INativePackagePermissionController::INativePackagePermissionController;
use packagemanager_aidl::aidl::android::content::pm::ApexStagedEvent::ApexStagedEvent;
use packagemanager_aidl::aidl::android::content::pm::IPackageManagerNative::{
    BnPackageManagerNative, IPackageManagerNative,
};
use packagemanager_aidl::aidl::android::content::pm::IStagedApexObserver::IStagedApexObserver;
use packagemanager_aidl::aidl::android::content::pm::StagedApexInfo::StagedApexInfo;
use parking_lot::{ReentrantMutex, ReentrantMutexGuard};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::path::{Component, Path};
#[cfg(target_os = "android")]
use std::path::PathBuf;
#[cfg(target_os = "android")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
#[cfg(target_os = "android")]
use std::time::{SystemTime, UNIX_EPOCH};
#[cfg(target_os = "android")]
use system_data_loader_removal_consumer::{
    PackageSystemDataLoaderRemovalPackageCallbacks,
    SYSTEM_DATA_LOADER_UNRECOVERABLE_EXIT_REASON, SYSTEM_DATA_LOADER_UNRECOVERABLE_REASON,
};
#[cfg(target_os = "android")]
use uninstall_activity_manager_consumer::{
    PackageInternalRemovalDevicePolicyAttachment, PackageInternalRemovalDevicePolicySource,
    PackageUninstallActivityManagerAttachment, PackageUninstallActivityManagerEffects,
    PackageUninstallBroadcastEnvelope, PackageUninstallBroadcastFacts, PackageUninstallKillRequest,
    PackageUninstallKind,
    PackageUninstallLockedTaskAttachment, PackageUninstallLockedTaskSource,
    PackageUninstallPackageCallbacks, PackageUninstallPermissionAttachment,
    PackageUninstallPermissionEffects, PackageUninstallPermissionPostRemovalProjection,
    PackageUninstallPermissionPreRemovalProjection, PACKAGE_UNINSTALL_USER_ALL,
};

#[cfg(target_os = "android")]
static PACKAGE_BOOT_PREFLIGHT_CREATED: AtomicBool = AtomicBool::new(false);

/// Returns apexd's authoritative active-APEX snapshot for SystemServer boot consumers.
///
/// PlatformCompat and Package scanning consume the same mount topology in AOSP. Keeping this
/// query on Package's existing apexd bridge avoids a second `/apex` directory heuristic in the
/// shared process host while still leaving apexd as the mature C++ authority.
#[cfg(target_os = "android")]
pub fn active_apex_infos() -> Result<Vec<crate::native_package_state::scanner::ActiveApex>, String> {
    NativeApexInfoSource.active_apex_infos()
}

/// SystemServer boot token retaining Package's APEX facts. System resources are constructed by
/// their original owner, not Package. OverlayConfig's system branch is separate from Zygote.
#[cfg(target_os = "android")]
pub struct PackageBootPreflight {
    active_apexes: Vec<ActiveApex>,
}

#[cfg(target_os = "android")]
impl PackageBootPreflight {
    /// Reads authoritative apexd facts for Package's original scan.
    /// Package performs no framework APK loading, idmap creation, or private asset construction.
    pub fn prepare() -> Result<Self, String> {
        if PACKAGE_BOOT_PREFLIGHT_CREATED
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err("Package boot preflight was already created".to_owned());
        }
        let result = (|| {
            let active_apexes = active_apex_infos()?;
            Ok(Self { active_apexes })
        })();
        if result.is_err() {
            PACKAGE_BOOT_PREFLIGHT_CREATED.store(false, Ordering::Release);
        }
        result
    }

    /// Read-only active APEX topology used by the eventual Package scan.
    pub fn active_apexes(&self) -> &[ActiveApex] {
        &self.active_apexes
    }
}

/// Restores one coherent Package snapshot from an existing Android data image.
///
/// Absent global settings or a missing/stale derived `packages.list` enters the same in-owner boot
/// transaction before any Binder is created: scan, appId/signing reconciliation, SELinux/AppData
/// derivation, and durable Settings publication. The original readLPw boolean is separate from
/// its retained partial Settings: recursion may exhaust candidates without meaning first boot.
///
/// Preflight supplies apexd facts only. Production Package and User resource readers borrow
/// the original shared system Resources/AssetManager rather than constructing private views.
/// Their AssetManager owner is preloaded by Native Zygote. The distinct system
/// OverlayConfig branch consumes Package scan facts, not that token's Zygote scanner result.
#[cfg(target_os = "android")]
#[allow(clippy::too_many_arguments)]
fn restore_existing_android_snapshot(
    user_ids: &[u32],
    boot_preflight: &PackageBootPreflight,
    framework_config: FrameworkPackageConfig,
    settings_read: ReadOutcome<PackageSettingsRegistry>,
    read_succeeded: bool,
    user_states: BTreeMap<u32, PackageUserStateRegistry>,
    shared_libraries: SharedLibraryRegistry,
    domain_fragments: &PackageDomainVerificationSettingsFragments,
    domain_set_ids: &dyn PackageDomainSetIdSource,
    seinfo: &LiveSelinuxMmacPolicy,
    boot_cleanup: &PackageBootSystemPackageCleanup,
) -> Result<PackageSnapshot, PackageConstructionFailure> {
    validate_boot_user_ids(user_ids)?;
    // PackageManagerService assigns mFirstBoot from Settings.readLPw's result before
    // any derived packages.list repair or OTA scan. Keep that boot fact on the same
    // Package authority; a successful repair must not relabel an existing boot.
    let first_boot = !read_succeeded;
    // This is the one boot-time source of AOSP's `mPackageNameToApexModuleName`.  It remains a
    // local construction value until it is atomically published inside `PackageSnapshot`; the
    // preflight token and every later consumer retain no parallel APEX-name cache.
    let apex_containers = NativeApexInfoSource.all_apex_container_infos()?;
    let (apex_package_name_to_module_name, active_apex_manifests) =
        scan_apex_container_package_facts(&apex_containers, boot_preflight.active_apexes())?;
    let mut snapshot = restore_existing_android_snapshot_with_bootstrap(
        boot_preflight.active_apexes(),
        &apex_package_name_to_module_name,
        &active_apex_manifests,
        user_ids,
        framework_config,
        settings_read,
        read_succeeded,
        user_states,
        shared_libraries,
        domain_fragments,
        domain_set_ids,
        seinfo,
        boot_cleanup,
    )?
    .with_first_boot(first_boot);
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
        "Package manifest authority is unavailable for OverlayConfig completion".to_owned()
    })?;
    snapshot.overlay_configurations = Some(overlay_consumer::complete_overlay_configurations(
        &snapshot.settings,
        manifests,
        snapshot.package_apex_facts.as_ref().ok_or_else(|| {
            "Package APK-in-APEX scan facts are unavailable for OverlayConfig".to_owned()
        })?,
        boot_preflight.active_apexes(),
    )?);
    Ok(snapshot)
}

#[cfg(target_os = "android")]
fn recover_android_package_settings(
    domain_verification: &dyn PackageDomainVerificationSettingsParticipant,
) -> Result<crate::native_package_state::settings::SettingsReadResult, PackageConstructionFailure> {
    use crate::native_package_state::settings::{PackageVersionInfo, SettingsReadEvent, SettingsReadFailure, SettingsReadSession};
    SettingsReadSession::with_platform_shared_users().read_resilient(
        "/data/system",
        || {
            // This producer carries a Native boot-property diagnostic, not a Java CF or a
            // file/parser IOException. Retain that same typed error without reclassification.
            let diagnostic = |error: crate::native_package_state::package_boot_facts::PackageBootFactsError|
                SettingsReadFailure::unchecked(CallbackFailure::new(error));
            Ok(PackageVersionInfo { sdk_version: 34, database_version: 3,
                build_fingerprint: Some(current_build_fingerprint().map_err(diagnostic)?),
                partition_fingerprint: Some(mounted_package_partitions_fingerprint().map_err(diagnostic)?) })
        },
        || domain_verification.generate_new_id_for_settings(),
        |section, start, reader| match section {
            SettingsReadEvent::Domain => domain_verification.read_package_settings_section(start, reader),
            SettingsReadEvent::LegacyDomain => domain_verification.read_legacy_settings_section(start, reader),
            SettingsReadEvent::PackageDomain(package) => domain_verification.read_legacy_package_settings_section(
                &package, start, reader),
        },
    ).map_err(|error| PackageConstructionFailure::Original(error.failure))
}

#[cfg(target_os = "android")]
fn register_scanned_shared_libraries(
    registry: SharedLibraryRegistry,
    settings: &PackageSettingsRegistry,
    manifests: &PackageManifestRegistry,
    disabled_system_manifests: &PackageManifestRegistry,
    scan_order: &[String],
) -> Result<SharedLibraryRegistry, String> {
    registry
        .with_installed(settings, manifests, disabled_system_manifests, scan_order)
        .map_err(|error| format!("register scanned Package shared libraries: {error}"))
}

#[cfg(target_os = "android")]
#[allow(clippy::too_many_arguments)]
fn restore_existing_android_snapshot_with_bootstrap(
    active_apexes: &[ActiveApex],
    apex_package_name_to_module_name: &BTreeMap<String, String>,
    active_apex_manifests: &PackageManifestRegistry,
    user_ids: &[u32],
    framework_config: FrameworkPackageConfig,
    settings_read: ReadOutcome<PackageSettingsRegistry>,
    read_succeeded: bool,
    mut user_states: BTreeMap<u32, PackageUserStateRegistry>,
    shared_libraries: SharedLibraryRegistry,
    domain_fragments: &PackageDomainVerificationSettingsFragments,
    domain_set_ids: &dyn PackageDomainSetIdSource,
    seinfo: &LiveSelinuxMmacPolicy,
    boot_cleanup: &PackageBootSystemPackageCleanup,
) -> Result<PackageSnapshot, PackageConstructionFailure> {
    const SYSTEM_DIR: &str = "/data/system";
    const FRAMEWORK_RES_APK: &str = "/system/framework/framework-res.apk";

    for discarded in &settings_read.discarded {
        log::warn!(
            "discarded corrupt Package settings {:?}: {}",
            discarded.source,
            discarded.error
        );
    }
    let package_list_path = std::path::Path::new(SYSTEM_DIR).join("packages.list");
    if !read_succeeded || !package_list_path.is_file() {
        return initialize_android_snapshot(
            active_apexes,
            apex_package_name_to_module_name,
            active_apex_manifests,
            user_ids,
            framework_config,
            settings_read,
            read_succeeded,
            user_states,
            shared_libraries,
            None,
            domain_fragments,
            domain_set_ids,
            seinfo,
            boot_cleanup,
        );
    }
    let ReadOutcome {
        value,
        source,
        discarded,
    } = settings_read;
    let mut settings = value.ok_or_else(|| "Package readLPw omitted its Settings object".to_owned())?;
    let permission_upgrade_from_pre_r = settings.permission_upgrade_from_pre_r()?;
    if existing_partition_requires_scan(&settings)? {
        // PMS compares PackagePartitions.FINGERPRINT before InitAppsHelper scans. A changed
        // partition set selects the existing Package OTA reconciliation transaction; it does
        // not validate an old snapshot, relabel a first boot, or rewrite version facts alone.
        return initialize_android_snapshot(
            active_apexes,
            apex_package_name_to_module_name,
            active_apex_manifests,
            user_ids,
            framework_config,
            ReadOutcome {
                value: Some(settings),
                source,
                discarded,
            },
            read_succeeded,
            user_states,
            shared_libraries,
            None,
            domain_fragments,
            domain_set_ids,
            seinfo,
            boot_cleanup,
        );
    }

    let packages = match PackageRegistry::load(&package_list_path) {
        Ok(packages) => packages,
        Err(error) => {
            log::warn!(
                "Package derived packages.list is unreadable; rebuilding from authoritative Settings after Permission attach: {error}"
            );
            return initialize_android_snapshot(
                active_apexes,
                apex_package_name_to_module_name,
                active_apex_manifests,
                user_ids,
                framework_config,
                ReadOutcome {
                    value: Some(settings),
                    source,
                    discarded,
                },
                read_succeeded,
                user_states,
                shared_libraries,
                None,
                domain_fragments,
                domain_set_ids,
                seinfo,
                boot_cleanup,
            );
        }
    };

    let scan = BootScanner::android(active_apexes)
        .map_err(|error| format!("Package boot scan plan failed: {error}"))?
        .scan(FRAMEWORK_RES_APK);
    // InstallPackageHelper reports each PackageManagerException at its scan slot and keeps
    // scanning system candidates. Preserve that warning even if this scan later needs a
    // durable Settings reconciliation or framework-res proves missing.
    for failure in scan.failures() {
        native_framework::native_log_output::warning(
            native_framework::native_log_output::SYSTEM,
            "PackageManager",
            &format!(
                "Failed to scan {}: {}",
                failure.path().display(),
                failure.message()
            ),
        );
    }
    let reconciliation = scan.reconcile(&settings);
    // The derived-file fast path is safe only on AOSP's exact SigningDetails cache hit.
    // A changed APK timestamp, absent signer, old signature database or incomplete scan must
    // enter the original Package Settings transaction, not publish a stale signer/manifest.
    let uncached = scan.packages().iter().any(|package| {
        settings
            .package(&package.manifest().package_name)
            .map_or(true, |setting| {
                !can_reuse_cached_scan_identity(package, setting, &settings)
            })
    });
    if !scan.failures().is_empty()
        || !reconciliation.is_existing_boot_complete(&settings)
        || uncached
    {
        return initialize_android_snapshot(
            active_apexes,
            apex_package_name_to_module_name,
            active_apex_manifests,
            user_ids,
            framework_config,
            ReadOutcome {
                value: Some(settings),
                source,
                discarded,
            },
            read_succeeded,
            user_states,
            shared_libraries,
            Some(scan),
            domain_fragments,
            domain_set_ids,
            seinfo,
            boot_cleanup,
        );
    }

    let (permission_boot_scan_order, package_apex_facts, apk_in_apex_scan_result) =
        final_package_boot_scan_facts(&scan, &reconciliation, apex_package_name_to_module_name)?;
    let labels = seinfo
        .labels(&settings, reconciliation.active_manifests())
        .map_err(|error| error.to_string())?;

    if let Err(error) = validate_package_registry(
        &packages,
        &settings,
        reconciliation.active_manifests(),
        &labels,
    ) {
        log::warn!(
            "Package derived packages.list is stale; rebuilding from authoritative Settings after Permission attach: {error}"
        );
        return initialize_android_snapshot(
            active_apexes,
            apex_package_name_to_module_name,
            active_apex_manifests,
            user_ids,
            framework_config,
            ReadOutcome {
                value: Some(settings),
                source,
                discarded,
            },
            read_succeeded,
            user_states,
            shared_libraries,
            Some(scan),
            domain_fragments,
            domain_set_ids,
            seinfo,
            boot_cleanup,
        );
    }

    let system_config = crate::native_system_config::android_system_config()
        .map_err(|error| format!("SystemConfig load failed: {error}"))?;
    let manifests = reconciliation.active_manifests().clone();
    // ScanPackageUtils -> Settings.updatePackageSetting refreshes these fields even when the
    // code path/version is unchanged. Old persisted declarations are not a readiness gate.
    for name in &permission_boot_scan_order {
        let manifest = manifests
            .package(name)
            .ok_or_else(|| format!("Package scan order references missing manifest {name:?}"))?;
        settings
            .update_package_library_dependencies(
                name,
                manifest
                    .uses_sdk_libraries
                    .iter()
                    .map(|library| {
                        crate::native_package_state::settings::VersionedLibrarySetting::new(
                            &library.name,
                            library.version,
                        )
                    })
                    .collect(),
                manifest
                    .uses_static_libraries
                    .iter()
                    .map(|library| {
                        crate::native_package_state::settings::VersionedLibrarySetting::new(
                            &library.name,
                            library.version,
                        )
                    })
                    .collect(),
            )
            .map_err(|error| format!("Package scanned library settings for {name:?}: {error}"))?;
    }
    let apps_filter = AppsFilterState::build(
        &packages,
        &settings,
        &manifests,
        framework_config.apps_filter_config(),
    )
    .map_err(|error| format!("Package visibility construction failed: {error}"))?;

    let mut uid_owners = UidOwnerRegistry::default();
    if let Some(sdk_sandbox) = packages.package("com.android.sdksandbox") {
        let uid = i32::try_from(sdk_sandbox.uid)
            .map_err(|_| "SDK Sandbox package UID exceeds Android's signed range".to_owned())?;
        uid_owners
            .set_sdk_sandbox_package("com.android.sdksandbox", uid)
            .map_err(|error| format!("SDK Sandbox Package identity failed: {error}"))?;
    }

    let mut shared_libraries = register_scanned_shared_libraries(
        shared_libraries,
        &settings,
        &manifests,
        reconciliation.disabled_system_manifests(),
        &permission_boot_scan_order,
    )?;
    shared_libraries
        .update_boot_shared_libraries(
            &permission_boot_scan_order,
            &mut settings,
            user_ids,
            &mut user_states,
        )
        .map_err(|error| format!("update boot Package shared libraries: {error}"))?;
    let app_data_boot_plan =
        prepare_boot_core_app_data(&settings, &manifests, &labels, &user_states)?;

    // Transfer, without rereading or copying, the registries consumed by scan and AppData.
    let mut recovered_user_states = PackageUserStates::default();
    for (user_id, restrictions) in user_states {
        recovered_user_states.insert(user_id, restrictions);
    }

    PackageSnapshot::with_settings(packages, settings, system_config.features().clone())
        .with_runtime_state(recovered_user_states, uid_owners)
        .with_visibility_policy(manifests, apps_filter, PackageVisibilityState::default())
        .with_disabled_system_manifests(reconciliation.disabled_system_manifests().clone())
        .with_shared_libraries(shared_libraries)
        .with_framework_package_config(framework_config)
        .with_active_apex_manifests(active_apex_manifests.clone())
        .with_package_apex_facts(package_apex_facts)
        .with_apk_in_apex_scan_result(apk_in_apex_scan_result)
        .with_permission_upgrade_from_pre_r(permission_upgrade_from_pre_r)
        .with_device_upgrading(false)
        .with_permission_boot_scan_order(permission_boot_scan_order)?
        .with_app_data_boot_plan(app_data_boot_plan)
        .with_boot_resolved_packages()
        .map_err(Into::into)
}

/// Original PMS Handler runnable for prepareSystemPackageCleanUp, not an uninstall transaction.
#[cfg(target_os = "android")]
#[derive(Clone)]
struct PackageBootSystemPackageCleanup {
    preferred_activities: preferred_activity_decision::PackagePreferredActivities,
    background_handler: HandlerExecutor,
    domain: Arc<dyn PackageDomainVerificationSettingsParticipant>,
    permission: Arc<dyn uninstall_activity_manager_consumer::PackageBootSystemPackagePermissionEffects>,
    live_user_ids: Arc<dyn Fn() -> Result<Vec<u32>, CallbackFailure> + Send + Sync>,
}

#[cfg(target_os = "android")]
impl PackageBootSystemPackageCleanup {
    fn diagnostic(message: String) -> CallbackFailure {
        // Existing String-only Package/Installer boundaries are diagnostics, not reconstructed
        // Java exceptions. Actual typed Permission/User failures are propagated unchanged.
        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
    }

    fn post(&self, setting: crate::native_package_state::settings::PackageSettingRecord) {
        let cleanup = self.clone();
        // Handler.post's false result on a quitting Looper is ignored by original PMS.
        let _ = self.preferred_activities.package_handler
            .execute_fallible(move || cleanup.run(setting));
    }

    fn run(&self, deleted: crate::native_package_state::settings::PackageSettingRecord)
        -> Result<(), CallbackFailure> {
        let authority = &self.preferred_activities.authority;
        authority.install_lock.with_lock(|| {
            let name = deleted.name();
            let (ce_inodes, real_name) = {
                let state = authority.snapshot.read()
                    .map_err(|_| Self::diagnostic("Package snapshot read lock poisoned".to_owned()))?;
                // This boot branch captures ps.getPkg()==null; scanner only queues it after all
                // same-name candidates failed. Do not invent ordinary uninstall side effects.
                if state.manifests.as_ref().and_then(|manifests| manifests.package(name)).is_some() {
                    return Err(Self::diagnostic(format!("Boot system cleanup {name:?} unexpectedly has an active parsed package; removePackageLI callbacks are not implemented for this branch")));
                }
                let inodes: BTreeMap<_, _> = state.user_states.user_ids().map(|user_id|
                    (user_id, state.user_states.state(user_id, name).map_or(0, |user| user.ce_data_inode))).collect();
                (inodes, state.settings.boot_package_real_name(name))
            };
            let users = (self.live_user_ids)()?;
            let cleanup_users: Vec<_> = users.into_iter().map(|user_id| app_data::AppDataCleanupUser {
                user_id, ce_data_inode: ce_inodes.get(&user_id).copied().unwrap_or(0),
            }).collect();
            let report = app_data::PackageDataOwner::native().destroy_boot_system_package_data(
                deleted.volume_uuid(), name, &cleanup_users,
            ).map_err(CallbackFailure::new)?;
            Self::log_app_data_issues(report);
            // Pure ART profiles/dex tracking are excluded by D02 SCOPE, not missing Android
            // app storage, Domain, Settings, permissions or Keystore behavior.
            let (freed_app_id, changed_users) = authority.mutation_lock.with_lock(|| {
                self.domain.clear_package_for_boot_removal(name).map_err(Self::diagnostic)?;
                let (freed, shared_uid_packages) = {
                    let mut state = authority.snapshot.write()
                        .map_err(|_| Self::diagnostic("Package snapshot write lock poisoned".to_owned()))?;
                    state.settings.remove_boot_package_key_sets(name);
                    state.on_computer_state_changed();
                    // UpdateOwnership deny-list entries are contributed by successfully scanned
                    // packages. This old nullable package was never added in this boot's owner.
                    let mut next_settings = state.settings.clone();
                    let (_, freed) = next_settings.remove_boot_system_package(name).ok_or_else(||
                        Self::diagnostic(format!("Boot cleanup lost old system setting {name:?}")))?;
                    let manifests = state.manifests.as_ref().ok_or_else(||
                        Self::diagnostic("Package manifest authority unavailable during boot cleanup".to_owned()))?;
                    let apps_filter = state.apps_filter.as_ref().ok_or_else(||
                        Self::diagnostic("AppsFilter unavailable during boot cleanup".to_owned()))?
                        .rebuild_after_package_mutation(&state.packages, &next_settings, manifests,
                            Some(deleted.app_id())).map_err(|error| Self::diagnostic(error.to_string()))?;
                    state.apps_filter = Some(Arc::new(apps_filter));
                    state.on_computer_state_changed();
                    let _ = state.settings.remove_boot_system_package(name);
                    let user_ids: Vec<_> = state.user_states.user_ids().collect();
                    for user_id in user_ids {
                        if let Some(restrictions) = state.user_states.registry_mut(user_id) {
                            restrictions.remove_state(name);
                        }
                    }
                    state.generation = state.generation.wrapping_add(1).max(1);
                    state.on_computer_state_changed();
                    let mut shared = Vec::new();
                    if deleted.has_shared_user() {
                        for package_name in state.settings.active_package_names_for_app_id_in_membership_order(deleted.app_id()) {
                            if let Some(package) = package_permission_snapshot(&state, &package_name, 0, false)
                                .map_err(Self::diagnostic)? {
                                shared.push(package);
                            }
                        }
                    }
                    (freed, shared)
                };
                // Original callback remains synchronous under mLock, but not under the Rust
                // snapshot lock: Permission's forEachPackage queries this same live Computer.
                self.permission.on_package_uninstalled(
                    uninstall_activity_manager_consumer::PackageBootSystemPackageRemovalFacts {
                        package_name: name.to_owned(), app_id: deleted.app_id(),
                        system_package: deleted.is_system(), deleted_package: None,
                        shared_uid_packages, user_id: -1,
                    })?;
                let mut state = authority.snapshot.write()
                    .map_err(|_| Self::diagnostic("Package snapshot write lock poisoned".to_owned()))?;
                Self::convert_shared_user_if_eligible(&mut state, deleted.app_id())?;
                let users: Vec<_> = state.user_states.user_ids().collect();
                let mut changed_users = Vec::new();
                let mut previously_removed = false;
                for user_id in users {
                    let Some(restrictions) = state.user_states.registry_mut(user_id) else { continue; };
                    let resolver_present = restrictions.has_preferred_activity_resolver();
                    previously_removed |= restrictions.clear_boot_package_preferred_activities(name);
                    // Settings' removed-filter list spans the whole SparseArray traversal.
                    if resolver_present && previously_removed { changed_users.push(user_id); }
                }
                state.settings.remove_boot_package_rename(real_name.as_deref());
                state.on_computer_state_changed();
                Ok::<_, CallbackFailure>((freed.then_some(deleted.app_id()), changed_users))
            })?;
            if !changed_users.is_empty() {
                // The original one Computer is selected after mLock is released, while the
                // caller still holds mInstallLock. Home/Role and broadcasts never run in mLock.
                let computer = authority.computer_snapshots.unfiltered(authority)
                    .map_err(Self::diagnostic)?;
                for &user_id in changed_users.iter().rev() {
                    self.preferred_activities.update_default_home_not_locked(&computer, user_id)?;
                }
                // removePackageDataLIF posts USER_ALL once; unlike the public clear-preferred
                // API, its writeSettings=false branch does not schedule a restrictions write.
                self.preferred_activities.post_preferred_activity_changed(-1);
            }
            if let Some(app_id) = freed_app_id {
                let users = self.live_user_ids.clone();
                // Queued after the real Settings/Permission slot, not folded into destroy data.
                let _ = self.background_handler.execute_fallible(move || {
                    let report = app_data::PackageDataOwner::native()
                        .clear_boot_removed_app_id_keystore(app_id, &(users)()?)
                        .map_err(CallbackFailure::new)?;
                    Self::log_app_data_issues(report);
                    Ok(())
                });
            }
            Ok(())
        })
    }

    fn log_app_data_issues(report: app_data::RemovalCleanupReport) {
        for issue in report.issues {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "PackageManager",
                &format!("Boot package data cleanup {:?} user {:?}: {}", issue.operation, issue.user_id, issue.message));
        }
    }

    fn convert_shared_user_if_eligible(state: &mut PackageSnapshot, app_id: u32)
        -> Result<(), CallbackFailure> {
        if state.settings.shared_user_name(app_id).is_none() { return Ok(()); }
        let active: Vec<_> = state.settings.packages().filter(|(_, setting)| setting.app_id() == app_id)
            .map(|(name, _)| name.to_owned()).collect();
        if active.len() != 1 { return Ok(()); }
        let leaving = |manifest: &PackageManifest| manifest.shared_user_max_sdk_version != 0
            && manifest.shared_user_max_sdk_version < 34;
        if !state.manifests.as_ref().and_then(|manifests| manifests.package(&active[0])).map_or(false, leaving) {
            return Ok(());
        }
        let disabled: Vec<_> = state.settings.disabled_system_packages()
            .filter(|(_, setting)| setting.app_id() == app_id).map(|(name, _)| name.to_owned()).collect();
        if disabled.len() > 1 || (disabled.len() == 1 && !state.disabled_system_manifests.as_ref()
            .and_then(|manifests| manifests.package(&disabled[0])).map_or(false, leaving)) { return Ok(()); }
        let build_type = rustutils::system_properties::read("ro.build.type")
            .map_err(|error| Self::diagnostic(error.to_string()))?;
        if build_type.as_deref() != Some("userdebug") { return Ok(()); }
        let strategy = rustutils::system_properties::read("persist.debug.pm.shared_uid_migration_strategy")
            .map_err(|error| Self::diagnostic(error.to_string()))?
            .and_then(|value| value.parse::<i32>().ok()).unwrap_or(1);
        if strategy != 2 { return Ok(()); }
        state.settings.convert_boot_shared_user(app_id);
        // packages.list is derived; reconstruct only its UID name index from the same live rows.
        let mut packages = PackageRegistry::default();
        for (_, record) in state.packages.packages() {
            packages.upsert(record.clone()).map_err(|error| Self::diagnostic(error.to_string()))?;
        }
        for (app_id, name) in state.settings.shared_users() { packages.set_shared_uid_name(app_id, name); }
        state.packages = packages;
        state.on_computer_state_changed();
        Ok(())
    }
}

#[cfg(target_os = "android")]
#[allow(clippy::too_many_arguments)]
fn initialize_android_snapshot(
    active_apexes: &[ActiveApex],
    apex_package_name_to_module_name: &BTreeMap<String, String>,
    active_apex_manifests: &PackageManifestRegistry,
    user_ids: &[u32],
    framework_config: FrameworkPackageConfig,
    settings_read: ReadOutcome<PackageSettingsRegistry>,
    read_succeeded: bool,
    user_states: BTreeMap<u32, PackageUserStateRegistry>,
    shared_libraries: SharedLibraryRegistry,
    completed_scan: Option<crate::native_package_state::scanner::BootScanReport>,
    domain_fragments: &PackageDomainVerificationSettingsFragments,
    domain_set_ids: &dyn PackageDomainSetIdSource,
    seinfo: &LiveSelinuxMmacPolicy,
    boot_cleanup: &PackageBootSystemPackageCleanup,
) -> Result<PackageSnapshot, PackageConstructionFailure> {
    const SYSTEM_DIR: &str = "/data/system";
    const FRAMEWORK_RES_APK: &str = "/system/framework/framework-res.apk";

    if !read_succeeded {
        if let Err(error) = app_data::PackageDataOwner::native().set_first_boot() {
            // PackageManagerService warns and continues when Installer.setFirstBoot fails.
            log::warn!("{error}");
        }
    }
    let now_millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| format!("Package boot wall clock precedes Unix epoch: {error}"))?
        .as_millis()
        .try_into()
        .map_err(|_| "Package boot wall clock exceeds Android i64 milliseconds".to_owned())?;
    let config = PackageBootConfig::android(
        SYSTEM_DIR,
        user_ids.to_vec(),
        current_build_fingerprint()
            .map_err(|error| format!("Build fingerprint query failed: {error}"))?,
        mounted_package_partitions_fingerprint()
            .map_err(|error| format!("PackagePartitions fingerprint query failed: {error}"))?,
        now_millis,
    );
    // Derived-file repair or APK-in-APEX recovery retains the already completed scan, including
    // its original parse failures and signing facts. Only paths that have not scanned create
    // the scanner; reconciliation must not reopen APKs to produce a different boot generation.
    let first_scan = completed_scan.is_none();
    let scan = match completed_scan {
        Some(scan) => scan,
        None => BootScanner::android(active_apexes)
            .map_err(|error| format!("Package boot scan plan failed: {error}"))?
            .scan(FRAMEWORK_RES_APK),
    };
    if first_scan {
        for failure in scan.failures() {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM,
                "PackageManager",
                &format!(
                    "Failed to scan {}: {}",
                    failure.path().display(),
                    failure.message()
                ),
            );
        }
    }
    let mut prepared =
        prepare_package_boot(config, scan, domain_set_ids, settings_read, read_succeeded, user_states,
            &native_framework::native_incremental_manager::is_incremental_path)
            .map_err(|error| format!("Package first-boot recovery/scan failed: {error}"))?;
    // PMS finishes scan/library processing before fixAppsDataOnBoot and writeSettingsLPrTEMP.
    // Inspect the same prepared state here; commit serializes it without rebuilding the scan.
    let reconciliation = prepared.scan_report().reconcile(prepared.settings());
    if !prepared.is_scan_reconciled() {
        return Err("prepared Package boot transaction does not reconcile to its scan".to_owned().into());
    }
    for name in prepared.pending_system_package_removals() {
        let setting = prepared.settings().package(name)
            .ok_or_else(|| format!("boot cleanup lost captured system setting {name:?}"))?;
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager",
            &format!("System package {name} no longer exists; its data will be wiped"));
        boot_cleanup.post(setting.clone());
    }
    let (permission_boot_scan_order, package_apex_facts, apk_in_apex_scan_result) =
        final_package_boot_scan_facts(
            prepared.scan_report(),
            &reconciliation,
            apex_package_name_to_module_name,
        )?;
    let mut shared_libraries = register_scanned_shared_libraries(
        shared_libraries,
        prepared.settings(),
        prepared.manifests(),
        reconciliation.disabled_system_manifests(),
        &permission_boot_scan_order,
    )?;
    prepared
        .update_shared_libraries(&mut shared_libraries, &permission_boot_scan_order)
        .map_err(|error| format!("update boot Package shared libraries: {error}"))?;
    let labels = seinfo
        .labels(prepared.settings(), prepared.manifests())
        .map_err(|error| error.to_string())?;
    let app_data_boot_plan = prepare_boot_core_app_data(
        prepared.settings(),
        prepared.manifests(),
        &labels,
        prepared.user_states(),
    )?;
    let boot = prepared
        .commit_reported_with_domain_verification(domain_fragments, |error| {
            // The filesystem boundary supplies an actual IOException, not an inferred class
            // for an opaque callback failure. Retain its Throwable through Slog's real cause.
            let message: Vec<u16> = error.to_string().to_utf16_vec();
            let failure = native_throwable_sdk::io_message(Some(&message));
            if native_throwable_sdk::catch_membership(&failure)
                != Some(native_throwable_sdk::CatchMembership::IOException) {
                return Err(failure); // IOException construction itself failed.
            }
            let cause = native_throwable_sdk::retained_cause(&failure)
                .expect("new IOException has the original immutable cause operations");
            unsafe { native_framework::native_log_wtf::wtf_exception(
                native_framework::native_log_wtf::SYSTEM, "PackageManager",
                "Unable to write package manager settings, current changes will be lost at reboot",
                cause) }.map(|_| ()).map_err(|error| error.into_callback_failure())
        }).map_err(PackageConstructionFailure::Original)?;
    let permission_upgrade_from_pre_r = boot.permission_upgrade_from_pre_r();
    let boot_global_settings_write_failed = !boot.global_settings_written;
    let device_upgrading = boot.mode == crate::native_package_state::boot::PackageBootMode::Ota;
    for diagnostic in &boot.diagnostics {
        native_framework::native_log_output::warning(
            native_framework::native_log_output::SYSTEM,
            "PackageManager",
            &format!("Package boot reconciliation: {diagnostic}"),
        );
    }
    for warning in &boot.user_persistence_warnings {
        native_framework::native_log_output::warning(
            native_framework::native_log_output::SYSTEM,
            "PackageManager",
            &format!("Package restrictions persistence: {warning}"),
        );
    }
    if let Some(error) = &boot.settings_reserve_copy_error {
        log::warn!("Package settings reserve copy: {error}");
    }
    if let Some(error) = &boot.settings_integrity_error {
        log::warn!("Package settings integrity: {error}");
    }

    let mut packages = PackageRegistry::default();
    for (name, setting) in boot.settings.packages_in_array_map_order() {
        let Some(manifest) = boot.manifests.package(name) else { continue; };
        let data_dir = if name == "android" {
            "/data/system".to_owned()
        } else if manifest.default_to_device_protected_storage {
            format!("/data/user_de/0/{name}")
        } else {
            format!("/data/user/0/{name}")
        };
        let install_source = if setting.is_system() {
            InstallSource::System
        } else if setting.is_product() {
            InstallSource::Product
        } else {
            setting
                .installer_package()
                .filter(|value| !value.is_empty())
                .map(|value| InstallSource::Package(value.to_owned()))
                .unwrap_or(InstallSource::None)
        };
        packages
            .upsert(PackageRecord {
                name: name.to_owned(),
                uid: setting.app_id(),
                debuggable: manifest.debuggable,
                data_dir,
                seinfo: labels
                    .get(name)
                    .ok_or_else(|| format!("Package SELinuxMMAC omitted {name:?}"))?
                    .clone(),
                // Permission completes this derived field before Package Binder publication.
                gids: Vec::new(),
                profileable_from_shell: manifest.profileable_from_shell,
                version_code: manifest.version_code,
                profileable: manifest.profileable,
                install_source,
            })
            .map_err(|error| format!("derive packages.list record for {name:?}: {error}"))?;
    }
    for (app_id, name) in boot.settings.shared_users() {
        packages.set_shared_uid_name(app_id, name);
    }

    let system_config = crate::native_system_config::android_system_config()
        .map_err(|error| format!("SystemConfig load failed: {error}"))?;
    let apps_filter = AppsFilterState::build(
        &packages,
        &boot.settings,
        &boot.manifests,
        framework_config.apps_filter_config(),
    )
    .map_err(|error| format!("Package visibility construction failed: {error}"))?;
    let mut uid_owners = UidOwnerRegistry::default();
    if let Some(sdk_sandbox) = packages.package("com.android.sdksandbox") {
        uid_owners
            .set_sdk_sandbox_package(
                "com.android.sdksandbox",
                i32::try_from(sdk_sandbox.uid)
                    .map_err(|_| "SDK Sandbox package UID exceeds Android range".to_owned())?,
            )
            .map_err(|error| format!("SDK Sandbox Package identity failed: {error}"))?;
    }

    let mut snapshot = PackageSnapshot::with_settings(packages, boot.settings, system_config.features().clone())
        .with_runtime_state(boot.user_states, uid_owners)
        .with_visibility_policy(
            boot.manifests,
            apps_filter,
            PackageVisibilityState::default(),
        )
        .with_disabled_system_manifests(reconciliation.disabled_system_manifests().clone())
        .with_shared_libraries(shared_libraries)
        .with_framework_package_config(framework_config)
        .with_active_apex_manifests(active_apex_manifests.clone())
        .with_package_apex_facts(package_apex_facts)
        .with_apk_in_apex_scan_result(apk_in_apex_scan_result)
        .with_permission_upgrade_from_pre_r(permission_upgrade_from_pre_r)
        .with_device_upgrading(device_upgrading)
        .with_permission_boot_scan_order(permission_boot_scan_order)?
        .with_app_data_boot_plan(app_data_boot_plan)
        .with_boot_resolved_packages()?;
    snapshot.boot_global_settings_write_failed = boot_global_settings_write_failed;
    Ok(snapshot)
}

#[cfg(target_os = "android")]
#[derive(Clone, Debug)]
struct PackageAppDataBootPlan {
    preparation_generation: u64,
    storage_flags: i32,
    file_encrypted: bool,
    deferred_packages: Vec<String>,
    core_package_preparations: BTreeMap<String, PackageCoreAppDataPreparation>,
}

#[cfg(target_os = "android")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PackageCoreAppDataPreparation {
    no_app_data_storage: bool,
    prepared: bool,
}

#[cfg(target_os = "android")]
fn prepare_boot_core_app_data(
    settings: &PackageSettingsRegistry,
    manifests: &PackageManifestRegistry,
    labels: &BTreeMap<String, String>,
    user_states: &BTreeMap<u32, PackageUserStateRegistry>,
) -> Result<PackageAppDataBootPlan, PackageConstructionFailure> {
    let file_encrypted = is_file_encrypted()
        .map_err(PackageConstructionFailure::Original)?;
    let storage_flags = if file_encrypted {
        STORAGE_DE
    } else {
        STORAGE_DE | STORAGE_CE
    };
    let user = [AppDataPrepareUser {
        user_id: 0,
        storage_flags,
        instant_app: false,
    }];
    let data = PackageDataOwner::native();
    if let Err(error) = data.cleanup_invalid_package_dirs(None, 0, storage_flags) {
        // AppDataHelper logs cleanupInvalidPackageDirs failure and continues reconciliation.
        log::warn!("boot AppData invalid-directory cleanup failed: {error}");
    }
    reconcile_boot_app_data_directories(settings, manifests, user_states, storage_flags, &data);
    let mut deferred_packages = Vec::new();
    let mut core_package_preparations = BTreeMap::new();
    for (name, setting) in settings.packages_in_array_map_order() {
        let Some(manifest) = manifests.package(name) else { continue; };
        if !manifest.core_app {
            // AppDataHelper records every non-core package and rechecks its installed state in the
            // deferred SystemServerInitThreadPool task.
            deferred_packages.push(name.to_owned());
            continue;
        }
        if user_states
            .get(&0)
            .map(|states| states.state(name))
            .map_or(false, |state| !state.installed)
        {
            continue;
        }
        let package = AppDataPackage {
            volume_uuid: setting.volume_uuid().map(str::to_owned),
            package_name: name.to_owned(),
            app_id: setting.app_id(),
            seinfo: labels
                .get(name)
                .ok_or_else(|| format!("boot AppData package {name:?} has no seinfo"))?
                .clone(),
            target_sdk_version: manifest.target_sdk_version,
            uses_sdk_libraries: !manifest.uses_sdk_libraries.is_empty(),
            native_library_path_32: None,
            no_app_data_storage: manifest.no_app_data_storage,
        };
        let mut report = data
            .reconcile_package_data(&package, &user)
            .map_err(|error| format!("boot core AppData contract failed: {error}"))?;
        if setting.is_system() && !file_encrypted {
            let target = if manifest.default_to_device_protected_storage {
                STORAGE_DE
            } else {
                STORAGE_CE
            };
            if let Err(error) =
                data.migrate_app_data(package.volume_uuid.as_deref(), name, 0, target)
            {
                // maybeMigrateAppDataLIF still performs the second create because installd may
                // have moved only part of the package data before reporting failure.
                log::warn!("boot core AppData migrate {name:?}: {error}");
            }
            let second = data
                .reconcile_package_data(&package, &user)
                .map_err(|error| format!("boot core AppData retry contract failed: {error}"))?;
            report.ce_data_inodes.extend(second.ce_data_inodes);
            report.issues.extend(second.issues);
        }
        core_package_preparations.insert(
            name.to_owned(),
            PackageCoreAppDataPreparation {
                no_app_data_storage: manifest.no_app_data_storage,
                prepared: manifest.no_app_data_storage || report.ce_data_inodes.contains_key(&0),
            },
        );
        for issue in report.issues {
            // AppDataHelper logs create/recovery failure and continues Package construction.
            log::warn!(
                "boot core AppData {:?} for {:?} user {:?}: {}",
                issue.operation,
                name,
                issue.user_id,
                issue.message
            );
        }
    }
    Ok(PackageAppDataBootPlan {
        preparation_generation: 0,
        storage_flags,
        file_encrypted,
        deferred_packages,
        core_package_preparations,
    })
}

#[cfg(target_os = "android")]
fn reconcile_boot_app_data_directories(
    settings: &PackageSettingsRegistry,
    manifests: &PackageManifestRegistry,
    user_states: &BTreeMap<u32, PackageUserStateRegistry>,
    storage_flags: i32,
    data: &app_data::PackageDataOwner,
) {
    for (directory, flag) in [
        ("/data/user_de/0", STORAGE_DE),
        ("/data/user/0", STORAGE_CE),
    ] {
        if storage_flags & flag == 0 {
            continue;
        }
        let entries = match std::fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                log::warn!("boot AppData cannot enumerate {directory:?}: {error}");
                continue;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    log::warn!("boot AppData cannot inspect an entry in {directory:?}: {error}");
                    continue;
                }
            };
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                // installd's preceding cleanup owns structurally invalid directory names.
                log::warn!("boot AppData found a non-UTF-8 entry in {directory:?}");
                continue;
            };
            let valid = settings
                .package(&name)
                .map_or(false, |setting| setting.volume_uuid().is_none())
                && manifests
                    .package(&name)
                    .map_or(false, |manifest| !manifest.no_app_data_storage)
                && user_states
                    .get(&0)
                    .map(|states| states.state(&name))
                    .map_or(true, |state| state.installed);
            if valid {
                continue;
            }
            if let Err(error) = data.destroy_invalid_package_data(None, &name, 0, flag) {
                // reconcileAppsDataLI logs each failed cleanup and keeps constructing Package.
                log::warn!(
                    "boot AppData failed to destroy invalid {directory:?} entry {name:?}: {error}"
                );
            }
        }
    }
}

/// Raw active-APEX provenance retained for a scanned APK-in-APEX.
///
/// Permission consumes these as Package facts for the `module` protection flag; it must not
/// rediscover `/apex`, infer updates from paths, or turn them into a grant decision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageApexFacts {
    module_name: String,
    factory: bool,
    active_changed: bool,
}

impl PackageApexFacts {
    /// Active apexd module containing this APK.
    pub fn module_name(&self) -> &str {
        &self.module_name
    }

    /// Whether apexd selected the factory APEX image.
    pub fn factory(&self) -> bool {
        self.factory
    }

    /// Whether the active APEX is a data/update APEX rather than its factory image.
    pub fn updated(&self) -> bool {
        !self.factory
    }

    /// Whether apexd reports this active APEX changed during the current boot.
    pub fn active_changed(&self) -> bool {
        self.active_changed
    }
}

/// Immutable result of AOSP's APEX-container and APK-in-APEX boot scans.
///
/// This is the native equivalent of the `ApexManager` maps used by
/// `getApkInApexInstallError` and `getApksInApex`: `mPackageNameToApexModuleName` is populated
/// from parsed APEX containers, `mApksInApex` retains successful APK registrations in scan
/// order, and `mErrorWithApkInApex` records the final reported error for each active module.
/// These maps are published only as one field of a [`PackageSnapshot`].
#[derive(Clone, Debug, Eq, PartialEq)]
struct PackageApkInApexScanResult {
    package_name_to_apex_module_name: BTreeMap<String, String>,
    apks_in_apex: BTreeMap<String, Vec<String>>,
    error_with_apk_in_apex: BTreeMap<String, String>,
}

impl PackageApkInApexScanResult {
    fn complete(
        package_name_to_apex_module_name: BTreeMap<String, String>,
        apks_in_apex: BTreeMap<String, Vec<String>>,
        error_with_apk_in_apex: BTreeMap<String, String>,
    ) -> Result<Self, String> {
        for (package_name, module_name) in &package_name_to_apex_module_name {
            if package_name.is_empty() || module_name.is_empty() {
                return Err(
                    "Package APEX container scan produced an empty package or module name"
                        .to_owned(),
                );
            }
        }
        for (module_name, package_names) in &apks_in_apex {
            if module_name.is_empty()
                || package_names
                    .iter()
                    .any(|package_name| package_name.is_empty())
            {
                return Err(
                    "Package APK-in-APEX scan produced an empty module or package name".to_owned(),
                );
            }
        }
        if error_with_apk_in_apex
            .keys()
            .any(|module_name| module_name.is_empty())
        {
            return Err("Package APK-in-APEX scan produced an empty module name".to_owned());
        }
        Ok(Self {
            package_name_to_apex_module_name,
            apks_in_apex,
            error_with_apk_in_apex,
        })
    }

    /// Mirrors `ApexManager.getApkInApexInstallError` after its `mLock` has selected one
    /// completed scan state.  An unknown APEX container package is an ordinary `None`; an absent
    /// module error is likewise an ordinary `None`.
    fn install_error(&self, apex_package_name: &str) -> Option<String> {
        self.package_name_to_apex_module_name
            .get(apex_package_name)
            .and_then(|module_name| self.error_with_apk_in_apex.get(module_name))
            .cloned()
    }

    /// Mirrors `ApexManager.getApksInApex` after its `mLock` has selected one completed scan
    /// state. The vector preserves each successful `registerApkInApex` append, including any
    /// duplicate package names; callers receive an owned copy because the snapshot lock is not
    /// retained across the StagingManager boundary.
    fn apks_in_apex(&self, apex_package_name: &str) -> Vec<String> {
        self.package_name_to_apex_module_name
            .get(apex_package_name)
            .and_then(|module_name| self.apks_in_apex.get(module_name))
            .cloned()
            .unwrap_or_default()
    }
}

/// DefaultAppProvider.getDefaultBrowser/getRoleHolder for the original System Context.
/// The stateless provider's Context dependency is passed by its owner consumer; the Context
/// retains the one RoleManager instance. No Package/Role snapshot is held over this call.
pub fn default_browser_package(
    context: &native_framework::native_context_impl::NativeApplicationContext,
    user_id: u32,
) -> binder::Result<Option<String>> {
    // Resolve the Context service before clearing identity, including original missing-service
    // diagnostics. Role itself checks the user and permissions under the cleared identity.
    let Some(role) = context.role_manager()? else { return Ok(None); };
    let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
    let user_id = i32::try_from(user_id).map_err(|_| {
        binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_ARGUMENT,
            Some("userId exceeds Android signed range"),
        )
    })?;
    Ok(role
        .role_holders_as_user("android.app.role.BROWSER", user_id)?
        .into_iter()
        .next())
}

/// Package's AOSP `KnownPackages` identifiers relevant to Permission grant evaluation.
///
/// These are identity queries only. Package does not inspect a Permission protection level or
/// decide whether any of these identities receives a grant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageKnownPackage {
    /// The platform package (`android`).
    System,
    /// The PackageInstaller package selected by PackageManager.
    Installer,
    /// The permission-controller package selected by PackageManager.
    PermissionController,
    /// The package-verifier package selected by PackageManager.
    Verifier,
    /// The setup-wizard package selected by PackageManager.
    SetupWizard,
    /// The system text-classifier package selected by PackageManager.
    SystemTextClassifier,
    /// The device-configurator package selected by PackageManager.
    Configurator,
    /// The incident-report approver package selected by PackageManager.
    IncidentReportApprover,
    /// The app-prediction service package selected by PackageManager.
    AppPredictor,
    /// The companion-device manager package selected by PackageManager.
    Companion,
    /// The retail-demo package selected by PackageManager.
    RetailDemo,
    /// The recents component package selected by PackageManager.
    Recents,
}

/// One immutable Package-owned collection of the AOSP `KnownPackages` results.
///
/// Entries remain in the fixed `KnownPackages` identifier order rather than a name-sorted map.
/// The Permission owner may convert these raw identities during one operation, but must not
/// retain them across a subsequent Package snapshot read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageKnownPackagesRaw {
    entries: Vec<(PackageKnownPackage, Vec<String>)>,
}

impl PackageKnownPackagesRaw {
    /// Returns the Package-resolved names for one AOSP `KnownPackages` identifier.
    pub fn names(&self, known_package: PackageKnownPackage) -> Result<&[String], String> {
        self.entries
            .iter()
            .find_map(|(kind, names)| (*kind == known_package).then_some(names.as_slice()))
            .ok_or_else(|| {
                format!(
                    "Package KnownPackages raw projection omitted required identifier {known_package:?}"
                )
            })
    }

    /// Exposes all identity results in fixed AOSP identifier order for a one-call adapter.
    pub fn entries(&self) -> &[(PackageKnownPackage, Vec<String>)] {
        &self.entries
    }
}

/// Raw signing details for one Package or shared-user identity.
///
/// The Permission owner uses this to perform the AOSP signature/capability comparison. Package
/// merely forwards the persisted lineage and never converts it into a grant outcome.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSigningFacts {
    signing_scheme_version: i32,
    current_signing_certificates: Vec<CertificateBytes>,
    past_signing_certificates: Vec<CertificateBytes>,
    past_signing_certificate_flags: Vec<u32>,
}

impl PackageSigningFacts {
    /// APK signing scheme version persisted by PackageManager.
    pub fn signing_scheme_version(&self) -> i32 {
        self.signing_scheme_version
    }

    /// Current signing certificates in PackageManager's persisted order.
    pub fn current_signing_certificates(&self) -> &[CertificateBytes] {
        &self.current_signing_certificates
    }

    /// Past signing certificates in PackageManager's persisted lineage order.
    pub fn past_signing_certificates(&self) -> &[CertificateBytes] {
        &self.past_signing_certificates
    }

    /// Capability flags paired with the persisted past signing certificates.
    pub fn past_signing_certificate_flags(&self) -> &[u32] {
        &self.past_signing_certificate_flags
    }
}

/// Scans every APEX container returned by `IApexService.getAllPackages`, matching the source of
/// `ApexManager.notifyScanResult`'s `mPackageNameToApexModuleName` map.
///
/// This runs only during Package boot construction.  The resulting map is copied into the
/// immutable Package snapshot; later StagingManager reads never call apexd or decode a path.
#[cfg(target_os = "android")]
fn scan_apex_container_package_facts(
    containers: &[ApexContainerInfo],
    active_apexes: &[ActiveApex],
) -> Result<(BTreeMap<String, String>, PackageManifestRegistry), String> {
    let mut active_modules = BTreeSet::new();
    for active in active_apexes {
        if !active_modules.insert(active.module_name().to_owned()) {
            return Err(format!(
                "Package boot received duplicate active APEX module {:?}",
                active.module_name()
            ));
        }
    }

    // `scanApexPackages` sorts factory APEX parse results ahead of data APEX results before
    // `notifyScanResultLocked` repeatedly calls ArrayMap.put.  Preserve that overwrite order
    // rather than treating a duplicate container package name as a new Native-only ambiguity.
    let mut ordered_containers = containers.iter().collect::<Vec<_>>();
    ordered_containers.sort_by_key(|container| !container.is_factory);

    let mut mapped_active_modules = BTreeSet::new();
    let mut package_name_to_module_name = BTreeMap::new();
    let mut active_manifests = PackageManifestRegistry::default();
    for container in ordered_containers {
        if container.module_name.is_empty() || !container.module_path.is_absolute() {
            return Err(format!(
                "apexservice returned invalid APEX container {:?} at {}",
                container.module_name,
                container.module_path.display()
            ));
        }
        let manifest = PackageManifest::scan(
            &container.module_path,
            "/system/framework/framework-res.apk",
        )
        .map_err(|error| {
            format!(
                "Package failed to scan APEX container {} for module {:?}: {error}",
                container.module_path.display(),
                container.module_name
            )
        })?;
        let package_name = manifest.package_name.clone();
        package_name_to_module_name.insert(package_name, container.module_name.clone());
        if container.is_active {
            if !active_modules.contains(&container.module_name) {
                return Err(format!(
                    "apexservice marked module {:?} active but Package active scan topology omitted it",
                    container.module_name
                ));
            }
            if !mapped_active_modules.insert(container.module_name.clone()) {
                return Err(format!(
                    "Package APEX scan found multiple active containers for module {:?}",
                    container.module_name
                ));
            }
            active_manifests.insert(manifest).map_err(|error| {
                format!(
                    "Package APEX scan found duplicate active package identity for module {:?}: {error}",
                    container.module_name
                )
            })?;
        }
    }
    for active_module in &active_modules {
        if !mapped_active_modules.contains(active_module) {
            return Err(format!(
                "Package APEX container scan omitted active module {active_module:?}"
            ));
        }
    }
    Ok((package_name_to_module_name, active_manifests))
}

/// Preserves the successful `scanPackageTracedLI` encounter order, active-APEX provenance, and
/// `registerApkInApex` membership after reconciliation selected each active setting's exact code
/// path. The name-indexed manifest snapshot cannot substitute for those facts.
#[cfg(target_os = "android")]
fn final_package_boot_scan_facts(
    scan: &crate::native_package_state::scanner::BootScanReport,
    reconciliation: &crate::native_package_state::scanner::BootReconciliation,
    apex_package_name_to_module_name: &BTreeMap<String, String>,
) -> Result<
    (
        Vec<String>,
        BTreeMap<String, PackageApexFacts>,
        PackageApkInApexScanResult,
    ),
    String,
> {
    let active = reconciliation.active_manifests();
    let mut seen = BTreeSet::new();
    let mut order = Vec::with_capacity(active.len());
    let mut apex_facts = BTreeMap::new();
    let mut apks_in_apex = BTreeMap::new();
    for scanned in scan.packages() {
        let manifest = scanned.manifest();
        let Some(selected) = active.package(&manifest.package_name) else {
            continue;
        };
        if selected.base_apk_path != manifest.base_apk_path {
            continue;
        }
        if !seen.insert(manifest.package_name.clone()) {
            return Err(format!(
                "Package boot reconciliation selected duplicate final scan package {:?}",
                manifest.package_name
            ));
        }
        order.push(manifest.package_name.clone());
        if let Some(module_name) = scanned.candidate().apex_module_name() {
            // `InstallPackageHelper` calls `registerApkInApex` after accepting each package.
            // This loop already follows the final accepted scan encounter order, so append the
            // member without sorting or de-duplicating it.
            apks_in_apex
                .entry(module_name.to_owned())
                .or_insert_with(Vec::new)
                .push(manifest.package_name.clone());
            let previous = apex_facts.insert(
                manifest.package_name.clone(),
                PackageApexFacts {
                    module_name: module_name.to_owned(),
                    factory: scanned.candidate().apex_is_factory(),
                    active_changed: scanned.candidate().apex_active_changed(),
                },
            );
            if previous.is_some() {
                return Err(format!(
                    "Package boot reconciliation selected duplicate active-APEX facts for {:?}",
                    manifest.package_name
                ));
            }
        }
    }
    if order.len() != active.len() {
        let missing = active
            .packages()
            .map(|(name, _)| name)
            .filter(|name| !seen.contains(*name))
            .collect::<Vec<_>>();
        return Err(format!(
            "Package boot reconciliation has active manifests absent from its final scan order: {}",
            missing.join(", ")
        ));
    }
    // `reportErrorWithApkInApex` iterates the scan results in boot scan order and overwrites the
    // prior diagnostic for a module.  The scanner marks only its APK candidate parse failure as
    // reportable; directory/enumeration failures are not falsely promoted into this map.
    let mut error_with_apk_in_apex = BTreeMap::new();
    for failure in scan.failures() {
        if let Some(module_name) = failure.apk_in_apex_module_name() {
            error_with_apk_in_apex.insert(module_name.to_owned(), failure.message().to_owned());
        }
    }
    let apk_in_apex_scan_result = PackageApkInApexScanResult::complete(
        apex_package_name_to_module_name.clone(),
        apks_in_apex,
        error_with_apk_in_apex,
    )?;
    Ok((order, apex_facts, apk_in_apex_scan_result))
}

#[cfg(target_os = "android")]
fn validate_boot_user_ids(user_ids: &[u32]) -> Result<(), String> {
    if user_ids.is_empty() {
        return Err("Package restore requires the authoritative UserManager user set".to_owned());
    }
    let mut seen = BTreeSet::new();
    for user_id in user_ids {
        if *user_id > i32::MAX as u32 / PER_USER_RANGE {
            return Err(format!(
                "UserManager supplied user ID {user_id} whose Android UID range is not representable"
            ));
        }
        if !seen.insert(*user_id) {
            return Err(format!("UserManager supplied duplicate user ID {user_id}"));
        }
    }
    if !seen.contains(&0) {
        return Err("UserManager user set omits mandatory system user 0".to_owned());
    }
    Ok(())
}

#[cfg(target_os = "android")]
fn existing_partition_requires_scan(settings: &PackageSettingsRegistry) -> Result<bool, String> {
    let persisted = settings
        .internal_version()
        .and_then(|version| version.partition_fingerprint)
        .filter(|fingerprint| !fingerprint.is_empty())
        .ok_or_else(|| {
            "Package settings have no internal-volume PackagePartitions fingerprint; full first-boot/OTA reconciliation is required"
                .to_owned()
        })?;
    let mounted = mounted_package_partitions_fingerprint()
        .map_err(|error| format!("PackagePartitions fingerprint query failed: {error}"))?;
    if persisted != mounted {
        log::info!("Package partition fingerprint changed ({persisted} -> {mounted}); entering Package OTA reconciliation");
    }
    Ok(persisted != mounted)
}

#[cfg(target_os = "android")]
fn validate_package_registry(
    packages: &PackageRegistry,
    settings: &PackageSettingsRegistry,
    manifests: &PackageManifestRegistry,
    labels: &BTreeMap<String, String>,
) -> Result<(), String> {
    if packages.is_empty() {
        return Err("/data/system/packages.list has no package records".to_owned());
    }
    if packages.len() != settings.len() {
        return Err(format!(
            "packages.list has {} records for {} active Package settings",
            packages.len(),
            settings.len()
        ));
    }
    for (package_name, record) in packages.packages() {
        let setting = settings.package(package_name).ok_or_else(|| {
            format!("packages.list record {package_name:?} has no active Package settings record")
        })?;
        let manifest = manifests.package(package_name).ok_or_else(|| {
            format!(
                "packages.list record {package_name:?} has no reconciled active package manifest"
            )
        })?;
        if record.uid != setting.app_id() {
            return Err(format!(
                "packages.list record {package_name:?} UID {} disagrees with Package appId {}",
                record.uid,
                setting.app_id()
            ));
        }
        let expected_data_dir = if package_name == "android" {
            "/data/system".to_owned()
        } else if manifest.default_to_device_protected_storage {
            format!("/data/user_de/0/{package_name}")
        } else {
            format!("/data/user/0/{package_name}")
        };
        if record.data_dir != expected_data_dir {
            return Err(format!(
                "packages.list record {package_name:?} data directory {:?} disagrees with {:?}",
                record.data_dir, expected_data_dir
            ));
        }
        if record.debuggable != manifest.debuggable
            || record.profileable_from_shell != manifest.profileable_from_shell
            || record.profileable != manifest.profileable
        {
            return Err(format!(
                "packages.list record {package_name:?} debug/profile flags disagree with its manifest"
            ));
        }
        if record.version_code != manifest.version_code {
            return Err(format!(
                "packages.list record {package_name:?} version {} disagrees with manifest version {}",
                record.version_code,
                manifest.version_code
            ));
        }
        if record.target_sdk_version() != Some(manifest.target_sdk_version) {
            return Err(format!(
                "packages.list record {package_name:?} SELinux target SDK disagrees with its manifest"
            ));
        }
        let label = labels.get(package_name).ok_or_else(|| {
            format!("Package SELinuxMMAC omitted active package {package_name:?}")
        })?;
        if &record.seinfo != label {
            return Err(format!(
                "packages.list record {package_name:?} SELinux label {:?} disagrees with current policy {:?}",
                record.seinfo, label
            ));
        }
        let expected_install_source = if setting.is_system() {
            InstallSource::System
        } else if setting.is_product() {
            InstallSource::Product
        } else {
            setting
                .installer_package()
                .filter(|value| !value.is_empty())
                .map(|value| InstallSource::Package(value.to_owned()))
                .unwrap_or(InstallSource::None)
        };
        if record.install_source != expected_install_source {
            return Err(format!(
                "packages.list record {package_name:?} install source disagrees with Package settings"
            ));
        }
    }
    if packages.package("android").is_none() {
        return Err("packages.list omits the mandatory framework android package".to_owned());
    }
    Ok(())
}

/// PackageManagerService's process-local mutation monitor.
///
/// Android's `mLock`/`mPackages` monitor is reentrant and is also supplied to
/// UserManagerService. Keeping this capability Package-owned prevents User from inventing a
/// second outer lock while retaining Java-monitor recursion where AOSP relies on it.
#[derive(Clone, Default)]
pub struct PackageMutationLock {
    inner: Arc<ReentrantMutex<()>>,
}

impl PackageMutationLock {
    /// Allocates the single Package mutation monitor before User boot-state restoration.
    ///
    /// This opaque capability is the only Package state the host may pass into the preceding User
    /// phase; it is later consumed unchanged by `PackageSystemServerCoreInputs`.
    pub fn for_system_server_boot() -> Self {
        Self::default()
    }

    /// Acquires PackageManager's reentrant owner monitor. Cross-owner adapters wrap this opaque
    /// guard so User obtains the exact PMS lock before its own registry write lock.
    #[inline(never)]
    pub fn acquire(&self) -> PackageMutationGuard<'_> {
        PackageMutationGuard {
            _guard: self.inner.lock(),
        }
    }

    /// Executes one Package mutation critical section. Nested calls on the same thread are legal,
    /// matching Java's `synchronized` monitor.
    pub fn with_lock<R>(&self, action: impl FnOnce() -> R) -> R {
        let _guard = self.acquire();
        action()
    }
}

/// Opaque guard for PackageManager's real mutation monitor.
pub struct PackageMutationGuard<'a> {
    _guard: ReentrantMutexGuard<'a, ()>,
}

impl UserPackageLockGuard for PackageMutationGuard<'_> {}

impl UserPackageLock for PackageMutationLock {
    fn acquire_user_mutation(&self) -> Result<Box<dyn UserPackageLockGuard + '_>, String> {
        Ok(Box::new(self.acquire()))
    }
}

/// PackageManagerService's process-local install transaction lock.
///
/// API-34 holds `mInstallLock` across `DeletePackageHelper`'s freezer, AppData work, durable
/// state transition, and Permission cleanup, while the shorter `mLock` guards each individual
/// Package snapshot mutation.  This private capability retains that order without exposing an
/// install API or a second Package authority to another owner.
#[derive(Clone, Default)]
struct PackageInstallLock {
    inner: Arc<ReentrantMutex<()>>,
}

impl PackageInstallLock {
    #[inline(never)]
    fn acquire(&self) -> PackageInstallGuard<'_> {
        PackageInstallGuard {
            _guard: self.inner.lock(),
        }
    }

    fn with_lock<R>(&self, action: impl FnOnce() -> R) -> R {
        let _guard = self.acquire();
        action()
    }
}

struct PackageInstallGuard<'a> {
    _guard: ReentrantMutexGuard<'a, ()>,
}

/// Narrow capability for UserDataPreparer's API-34 whole-batch `mInstallLock` scope.
///
/// The system_server composition layer may adapt this value to User's client-side lock trait. It
/// exposes no Package snapshot, install mutation, or installd operation, and therefore cannot
/// become a second Package authority.
#[derive(Clone)]
pub struct PackageUserDataInstallLock {
    snapshot: Weak<RwLock<PackageSnapshot>>,
    install_lock: PackageInstallLock,
}

impl PackageUserDataInstallLock {
    /// Acquires the exact PMS install lock before User enumerates volumes and retains it through
    /// Storage prepare/destroy, serial checks, installd, recovery, and batch completion.
    pub fn acquire(
        &self,
        user_id: i32,
        storage_flags: i32,
    ) -> Result<PackageUserDataInstallGuard<'_>, String> {
        if user_id < 0 {
            return Err(format!(
                "UserDataPreparer requested Package install lock for negative user {user_id}"
            ));
        }
        if storage_flags == 0 || storage_flags & !(app_data::STORAGE_DE | app_data::STORAGE_CE) != 0
        {
            return Err(format!(
                "UserDataPreparer requested Package install lock with invalid storage flags 0x{storage_flags:x}"
            ));
        }
        let snapshot = self.snapshot.upgrade().ok_or_else(|| {
            "Package authority was released before UserDataPreparer batch".to_owned()
        })?;
        Ok(PackageUserDataInstallGuard {
            _snapshot: snapshot,
            _guard: self.install_lock.acquire(),
        })
    }
}

/// Opaque whole-batch lock guard retained by UserDataPreparer until its completion callback.
pub struct PackageUserDataInstallGuard<'a> {
    _snapshot: Arc<RwLock<PackageSnapshot>>,
    _guard: PackageInstallGuard<'a>,
}

impl UserDataPreparerPackageLockGuard for PackageUserDataInstallGuard<'_> {}

impl UserDataPreparerPackageLock for PackageUserDataInstallLock {
    fn acquire_user_data_preparer_batch(
        &self,
        user_id: i32,
        storage_flags: i32,
    ) -> Result<Box<dyn UserDataPreparerPackageLockGuard + '_>, String> {
        self.acquire(user_id, storage_flags)
            .map(|guard| Box::new(guard) as Box<dyn UserDataPreparerPackageLockGuard + '_>)
    }
}

/// Immutable state consumed by `IPackageManagerNative` transactions.
#[derive(Clone, Debug)]
pub struct PackageSnapshot {
    state: Arc<PackageSnapshotState>,
    // PMS.sSnapshotPendingVersion is independent of provider/install generations. Copies of
    // live state retain this original owner signal; a published replacement must inherit it.
    // Snapped Computer consumers retain a separate captured version and immutable payload.
    computer_pending_version: Arc<std::sync::atomic::AtomicI32>,
    // Computer snapshots have their own ActivityInfo edge and share the
    // remaining package state. Snapping this field cannot detach the registries.
    #[cfg(target_os = "android")]
    instant_app_installer: Option<instant_app_installer::InstantAppInstallerFields>,
}

/// Data of one Package generation. The original owner lock serializes mutation.
#[derive(Clone, Debug)]
pub struct PackageSnapshotState {
    // Monotonic identity for every ProviderInfo-visible Package/user-state publication. Facts
    // carrying this value are assembled under one read lock and must not be combined with facts
    // from another generation.
    generation: u64,
    packages: PackageRegistry,
    settings: PackageSettingsRegistry,
    features: FeatureRegistry,
    user_states: PackageUserStates,
    uid_owners: UidOwnerRegistry,
    manifests: Option<PackageManifestRegistry>,
    // One ComponentResolver provider graph per immutable Package snapshot. User-state
    // changes share it; component registration/removal uses copy-on-write on publication.
    // Queries never rebuild this graph: doing so would promote shadowed authorities.
    provider_registry: Option<Arc<activity_manager_consumer::ProviderRegistry>>,
    disabled_system_manifests: Option<PackageManifestRegistry>,
    // Complete built-in/APK provider graph reconciled with this exact Settings/manifest
    // generation. Partial snapshots leave it absent and install/removal fail closed.
    shared_libraries: Option<SharedLibraryRegistry>,
    // Settings, users and other unrelated state publications retain the same
    // AppsFilter generation. Its runtime edits detach only under the Package lock.
    apps_filter: Option<Arc<AppsFilterState>>,
    // ParsingPackageUtils' process-wide compatibility switch, captured with the Package
    // generation used to generate ApplicationInfo. This is not a persisted package setting.
    compatibility_mode_enabled: bool,
    visibility_state: PackageVisibilityState,
    // Framework resources (with the same immutable preflight idmaps) are Package-owned inputs
    // for PMS KnownPackages resolution. Partial/test snapshots intentionally leave this absent.
    framework_package_config: Option<FrameworkPackageConfig>,
    // Same immutable FallbackCategoryProvider data across every PMS Computer generation.
    fallback_application_categories: Arc<BTreeMap<String, i32>>,
    // Exact active-APEX provenance chosen by the successful Package scan/reconciliation pass.
    // `None` means this is a partial snapshot and Permission must fail closed.
    package_apex_facts: Option<BTreeMap<String, PackageApexFacts>>,
    // Active APEX container manifests parsed by Package's real boot scan. ComputerEngine keeps
    // these packages in its active package map and exposes them only when MATCH_APEX is set.
    // Keeping the parsed facts in this snapshot avoids a later apexd query or path rescan.
    active_apex_manifests: Option<PackageManifestRegistry>,
    // Complete APEX-container mapping, ordered registered APK members, and APK-in-APEX errors
    // from this exact Package boot scan. `None` means StagingManager must reject readiness rather
    // than query apexd or infer a module from a path after Package publication.
    apk_in_apex_scan_result: Option<PackageApkInApexScanResult>,
    // Runtime-permission restore's one boot-only interpretation of the persisted internal-volume
    // SDK/database version. Partial snapshots leave it absent and Permission fails closed.
    permission_upgrade_from_pre_r: Option<bool>,
    // PackageManagerService's persisted partition-fingerprint upgrade result. Role reads this
    // together with the current test-only mock-upgrade property; partial snapshots must not
    // silently become a non-upgrade device.
    device_upgrading: Option<bool>,
    // Assigned once from Settings.readLPw before scan/repair, then retained by this Package
    // owner for SystemServer's original mFirstBoot -> WMS showBootMsgs path.
    first_boot: Option<bool>,
    // Result of the selected full-reconcile writeLPr only. Its packages.list continuation is
    // delayed until Permission's GID source is attached; independent writes are not gated.
    #[cfg(target_os = "android")]
    boot_global_settings_write_failed: bool,
    // `BootScanReport::packages()` order after reconciliation selected the active settings path.
    // This deliberately is not derivable from the BTreeMap manifest snapshot: Permission's
    // declaration/shared-UID reconciliation observes the original scan order.
    permission_boot_scan_order: Option<Vec<String>>,
    // API-34 resolves `mRequiredVerifierPackages` exactly once after the boot scan. The names
    // remain Package-owned and stable across later immutable Package generations; PackageInstaller
    // uses them only through a generation-bound `Computer` projection.
    required_verifier_packages: Option<Vec<String>>,
    // PMS constructor identities, not queries to be re-resolved after an install or a
    // component enabled-state change. The outer Option distinguishes incomplete snapshots
    // from the original nullable SetupWizard result.
    required_installer_package: Option<String>,
    required_permission_controller_package: Option<String>,
    setup_wizard_package: Option<Option<String>>,
    // Resource-selected PMS constructor fields. Names, not live PackageInfo results:
    // KnownPackages filters them against each subsequent Computer snapshot.
    configured_known_packages: Option<PackageKnownPackagesRaw>,
    // PMS.mServicesExtensionPackageName is resolved once after the boot scan and retained
    // across later Computer generations. CacheQuotaStrategy reads this constructor identity,
    // not a live KnownPackages filter or an inferred service package.
    services_extension_package: Option<String>,
    // Same PMS resolver identity across Computer generations; updates follow package commit,
    // not enabled-state changes, user queries or package-removal fallback guesses.
    resolver_identity: Option<resolve_intent_helper::ResolverIdentity>,
    // Build/install-produced Native application artifacts attached to this exact Package
    // generation.  `None` is deliberately distinct from an empty map: it means Integration did
    // not supply the product artifact inventory and no application launch/bind projection may be
    // exposed. Entries remain Package-owned and are revalidated against Settings/manifest ABI,
    // path, and version facts on every projection.
    native_application_artifacts: Option<BTreeMap<String, NativeApplicationArtifact>>,
    // Complete system-process OverlayConfig facts built from the boot partition parse plus the
    // authoritative post-scan manifests for legacy static-fallback partitions.
    overlay_configurations: Option<BTreeMap<String, overlay_consumer::PackageOverlayConfiguration>>,
    // The non-core package names selected by AppDataHelper's synchronous user-zero
    // reconciliation. The host may only move this owner task onto the existing
    // SystemServerInitThreadPool; Package never creates a replacement executor.
    #[cfg(target_os = "android")]
    app_data_boot_plan: Option<PackageAppDataBootPlan>,
}

impl std::ops::Deref for PackageSnapshot {
    type Target = PackageSnapshotState;

    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl std::ops::DerefMut for PackageSnapshot {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.state)
    }
}

/// One build/install-produced Native application artifact bound to Package scan facts.
///
/// This is the narrow input contract from the product build/install owner. Package does not
/// derive any field from a package name, UID, path hash, or registry default. `package_code_path`
/// and `package_version_code` bind the artifact to the exact scanned `PackageSetting`/manifest;
/// `runtime_executable_path`, `selected_isa`, `canonical_image_path`, and `image_id` are later
/// transported unchanged in the same immutable Package generation used for `ApplicationInfo`
/// facts. The runtime host is shared Framework code, distinct from the package component image;
/// Package rejects the Native process launcher, which remains the process-spawn owner's input.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeApplicationArtifact {
    package_name: String,
    package_code_path: String,
    package_version_code: i64,
    runtime_executable_path: String,
    canonical_image_path: String,
    selected_isa: String,
    image_id: [u8; 32],
}

impl NativeApplicationArtifact {
    /// Constructs one explicit product/install attachment record.
    pub fn new(
        package_name: impl Into<String>,
        package_code_path: impl Into<String>,
        package_version_code: i64,
        runtime_executable_path: impl Into<String>,
        canonical_image_path: impl Into<String>,
        selected_isa: impl Into<String>,
        image_id: [u8; 32],
    ) -> Result<Self, String> {
        let artifact = Self {
            package_name: package_name.into(),
            package_code_path: package_code_path.into(),
            package_version_code,
            runtime_executable_path: runtime_executable_path.into(),
            canonical_image_path: canonical_image_path.into(),
            selected_isa: selected_isa.into(),
            image_id,
        };
        artifact.validate_shape()?;
        Ok(artifact)
    }

    fn validate_shape(&self) -> Result<(), String> {
        if self.package_name.is_empty()
            || self.package_name.as_bytes().contains(&0)
            || self.selected_isa.is_empty()
            || self.selected_isa.as_bytes().contains(&0)
            || self.selected_isa.contains('/')
            || self.image_id.iter().all(|byte| *byte == 0)
        {
            return Err(
                "Native application artifact has an invalid package, ISA, or image ID".to_owned(),
            );
        }
        if !canonical_absolute_path(&self.package_code_path)
            || !canonical_absolute_path(&self.runtime_executable_path)
            || !canonical_absolute_path(&self.canonical_image_path)
            || !read_only_system_image_path(&self.canonical_image_path)
            || self.canonical_image_path == self.runtime_executable_path
            || native_process_launcher_path(&self.runtime_executable_path)
        {
            return Err(
                "Native application artifact paths are not canonical, independent installed paths"
                    .to_owned(),
            );
        }
        Ok(())
    }

    /// Manifest package name owning this artifact.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Exact PackageSetting code path to which the build/install output was associated.
    pub fn package_code_path(&self) -> &str {
        &self.package_code_path
    }

    /// Exact long version code of the scanned package build.
    pub fn package_version_code(&self) -> i64 {
        self.package_version_code
    }

    /// Shared Framework process host installed by the product build/install owner.
    pub fn runtime_executable_path(&self) -> &str {
        &self.runtime_executable_path
    }

    /// Canonical installed path of the independently loadable application image.
    pub fn canonical_image_path(&self) -> &str {
        &self.canonical_image_path
    }

    /// Exact instruction set selected for this image.
    pub fn selected_isa(&self) -> &str {
        &self.selected_isa
    }

    /// Nonzero build-produced immutable image identity.
    pub fn image_id(&self) -> [u8; 32] {
        self.image_id
    }
}

fn canonical_absolute_path(value: &str) -> bool {
    if value.is_empty() || value.as_bytes().contains(&0) {
        return false;
    }
    let mut components = Path::new(value).components();
    matches!(components.next(), Some(Component::RootDir))
        && components.all(|component| matches!(component, Component::Normal(_)))
}

fn read_only_system_image_path(value: &str) -> bool {
    [
        "/system",
        "/system_ext",
        "/product",
        "/vendor",
        "/odm",
        "/apex",
    ]
    .iter()
    .any(|root| {
        value
            .strip_prefix(root)
            .map_or(false, |suffix| suffix.starts_with('/') && suffix.len() > 1)
    })
}

fn native_process_launcher_path(value: &str) -> bool {
    matches!(
        Path::new(value).file_name().and_then(|name| name.to_str()),
        Some("native_process_launcher")
            | Some("native_process_launcher32")
            | Some("native_process_launcher64")
    )
}

fn validate_native_application_artifact(
    snapshot: &PackageSnapshot,
    abi_environment: &PackageAbiEnvironment,
    artifact: &NativeApplicationArtifact,
) -> Result<(), String> {
    artifact.validate_shape()?;
    let package_name = artifact.package_name();
    let setting = snapshot.settings.package(package_name).ok_or_else(|| {
        format!("Native application artifact references unknown package {package_name:?}")
    })?;
    let package = snapshot.packages.package(package_name).ok_or_else(|| {
        format!("Native application artifact package {package_name:?} has no runtime record")
    })?;
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
        "Package manifest authority is unavailable for Native artifact attachment".to_owned()
    })?;
    let manifest = manifests.package(package_name).ok_or_else(|| {
        format!("Native application artifact package {package_name:?} has no scanned manifest")
    })?;
    if package.app_id() != setting.app_id() {
        return Err(format!(
            "Native application artifact package {package_name:?} has inconsistent appId facts"
        ));
    }
    if !snapshot.user_states.user_ids().any(|user_id| {
        snapshot
            .user_states
            .state(user_id, package_name)
            .map(|state| state.installed)
            .unwrap_or(false)
    }) {
        return Err(format!(
            "Native application artifact package {package_name:?} is not installed for any user"
        ));
    }
    if artifact.package_code_path() != setting.code_path()
        || artifact.package_version_code() != setting.version_code()
        || artifact.package_version_code() != manifest.version_code
    {
        return Err(format!(
            "Native application artifact package/build association is stale for {package_name:?}"
        ));
    }
    let selected = abi_environment
        .process_instruction_set(setting.primary_cpu_abi())
        .map_err(|error| {
            format!(
                "Native application artifact package {package_name:?} has invalid selected ABI: {error}"
            )
        })?;
    if artifact.selected_isa() != selected.instruction_set() {
        return Err(format!(
            "Native application artifact ISA {:?} disagrees with Package-selected ISA {:?} for {package_name:?}",
            artifact.selected_isa(),
            selected.instruction_set()
        ));
    }
    Ok(())
}

#[cfg(target_os = "android")]
fn validate_installed_native_application_artifact_files(
    artifact: &NativeApplicationArtifact,
) -> Result<(), String> {
    let runtime_executable = Path::new(artifact.runtime_executable_path());
    let image = Path::new(artifact.canonical_image_path());
    for (label, path) in [
        ("Framework process host", runtime_executable),
        ("image", image),
    ] {
        let canonical = std::fs::canonicalize(path).map_err(|error| {
            format!(
                "Native application {} artifact {} is not installed: {error}",
                label,
                path.display()
            )
        })?;
        if canonical != path {
            return Err(format!(
                "Native application {label} artifact {} is not its canonical installed path ({})",
                path.display(),
                canonical.display()
            ));
        }
        let metadata = std::fs::metadata(path).map_err(|error| {
            format!(
                "Native application {label} artifact {} metadata failed: {error}",
                path.display()
            )
        })?;
        if !metadata.is_file() {
            return Err(format!(
                "Native application {label} artifact {} is not a regular file",
                path.display()
            ));
        }
    }
    // A process-host DSO is loaded, not executed. Keep canonical/regular-file validation above;
    // ProcessList validates ELF ISA and the specialized child reports actual loader failures.
    Ok(())
}

enum CoreQueryCaller {
    Trusted {
        user_id: u32,
        bypass_uninstalled_filter: bool,
    },
    Filtered(PackageQueryCaller),
}

impl CoreQueryCaller {
    fn bypasses_uninstalled_filter(&self) -> bool {
        match self {
            Self::Trusted {
                bypass_uninstalled_filter,
                ..
            } => *bypass_uninstalled_filter,
            Self::Filtered(caller) => caller.bypasses_uninstalled_filter(),
        }
    }

    fn is_instant_app(&self) -> bool {
        matches!(self, Self::Filtered(caller) if caller.is_instant_app())
    }
}

struct ObserverRegistration {
    id: u64,
    observer: Strong<dyn IStagedApexObserver>,
    binder: SpIBinder,
    death_recipient: Option<DeathRecipient>,
}

/// Package's only view of PackageInstaller's staged-session authority.
///
/// The production Integration adapter delegates every call to PackageInstaller's live Weak
/// source. It must not retain a session graph or parse PackageInstaller persistence.
pub trait PackageStagedSessionSource: Send + Sync {
    /// Returns a fresh projection of ready staged roots containing APEX. The source fails closed
    /// until PackageInstaller has completed its authoritative restore and reconciliation.
    fn ready_apex_queries(&self) -> Result<Vec<ApexSessionQuery>, String>;
}

/// One retained Binder handle for PackageManager's `getPackageInstaller()` facade edge.
///
/// PackageInstaller owns the concrete typed Binder and every transaction behind it. Package
/// retains only the exact Binder object returned by PackageInstaller's one release method, so the
/// eventual PackageManager facade can hand that same object to callers without registering a
/// second service, inventing PackageInstaller state, or translating individual installer RPCs.
#[derive(Clone)]
pub struct PackageInstallerBinderHandoff {
    binder: Arc<Mutex<Option<SpIBinder>>>,
}

impl PackageInstallerBinderHandoff {
    fn new() -> Self {
        Self {
            binder: Arc::new(Mutex::new(None)),
        }
    }

    /// Retains PackageInstaller's one real Binder exactly once.
    ///
    /// Integration obtains this value only from
    /// `UnpublishedNativePackageInstallerOwner::release_binder_for_package()`, converts its
    /// typed `Strong<dyn INativePackageInstaller>` to `SpIBinder`, and calls this method before
    /// PackageManager publication. Package deliberately cannot construct, replace, or transact
    /// on the Binder.
    pub fn attach(&self, binder: SpIBinder) -> Result<(), String> {
        let mut slot = self
            .binder
            .lock()
            .map_err(|_| "PackageInstaller Binder handoff lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err("PackageInstaller Binder was handed to Package more than once".to_owned());
        }
        *slot = Some(binder);
        Ok(())
    }

    /// Returns the exact retained PackageInstaller Binder for the PackageManager facade.
    ///
    /// This operation merely clones the Binder strong reference. It clears no identity, creates
    /// no proxy, and does not turn Package into an installer transaction authority.
    pub fn binder(&self) -> Result<SpIBinder, String> {
        self.binder
            .lock()
            .map_err(|_| "PackageInstaller Binder handoff lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "PackageInstaller Binder has not been handed to Package".to_owned())
    }

    fn is_attached(&self) -> Result<bool, String> {
        Ok(self
            .binder
            .lock()
            .map_err(|_| "PackageInstaller Binder handoff lock poisoned".to_owned())?
            .is_some())
    }
}

/// DomainVerification's process-local participant in Package Settings persistence.
///
/// Package owns the outer `packages.xml` parser and atomic write; the participant alone decodes,
/// snapshots, and prepares Domain state. Integration adapts this trait to the concrete Domain
/// owner so this crate has no dependency on the DomainVerification server crate.
pub trait PackageDomainVerificationSettingsParticipant: Send + Sync {
    /// Original readPackageLPw header allocation through the same live Domain authority.
    #[cfg(target_os = "android")]
    fn generate_new_id_for_settings(&self)
        -> Result<String, crate::native_package_state::settings::SettingsReadFailure>;
    /// Original readSettings callback, advancing the same cursor on its modern start tag.
    #[cfg(target_os = "android")]
    fn read_package_settings_section(&self, start: &native_framework::native_xml::Element,
        reader: &mut native_framework::native_xml::ResolvedReader)
        -> Result<(), crate::native_package_state::settings::SettingsReadFailure>;
    /// Original readLegacySettings callback on the same legacy start tag/cursor.
    #[cfg(target_os = "android")]
    fn read_legacy_settings_section(&self, start: &native_framework::native_xml::Element,
        reader: &mut native_framework::native_xml::ResolvedReader)
        -> Result<(), crate::native_package_state::settings::SettingsReadFailure>;
    /// Original completed IntentFilterVerificationInfo belongs to the same Domain owner.
    #[cfg(target_os = "android")]
    fn read_legacy_package_settings_section(&self, package: &str,
        start: &native_framework::native_xml::Element,
        reader: &mut native_framework::native_xml::ResolvedReader)
        -> Result<(), crate::native_package_state::settings::SettingsReadFailure>;
    /// Installs exactly one fragment set recovered by Package's resilient settings read.
    /// The PMS boot reader holds mInstallLock then its mutation monitor across this callback;
    /// Domain may take its own state lock but must not call back into Package during restoration.
    fn read_package_settings_fragments(
        &self,
        fragments: PackageDomainVerificationSettingsFragments,
    ) -> Result<(), String>;

    /// Returns a fresh immutable owner snapshot for Package's next outer settings transaction.
    fn package_settings_fragments(
        &self,
    ) -> Result<PackageDomainVerificationSettingsFragments, String>;

    /// Original boot `clearPackage`: immediately removes Domain state and schedules Settings.
    /// Called under PMS mLock without a durable-delete transaction or a publication gate.
    fn clear_package_for_boot_removal(&self, package_name: &str) -> Result<(), String>;

    /// Prepares DomainVerification's post-delete participant fragments without changing live
    /// Domain state. Package calls this only from its serialized full-removal transaction while
    /// holding the PMS mutation monitor and snapshot write lock, then either acknowledges the
    /// opaque token after the matching outer `packages.xml` commit or drops it when that commit
    /// fails.
    fn prepare_package_removal_settings_transaction(
        &self,
        package_name: &str,
    ) -> Result<Box<dyn PackageDomainVerificationRemovalSettingsTransaction>, String>;

    /// Prepares DomainVerification's sibling fragments for one complete atomic install batch.
    /// The default deliberately blocks install until Integration adapts the frozen Domain
    /// prepare/ack token; removal-only participants must not silently reuse a live snapshot.
    fn prepare_package_install_settings_transaction(
        &self,
        _operations: Vec<PackageDomainVerificationInstallOperation>,
    ) -> Result<Box<dyn PackageDomainVerificationInstallSettingsTransaction>, PackageDomainVerificationInstallFailure> {
        Err(PackageDomainVerificationInstallFailure::Existing(
            "DomainVerification Package install settings participant is not attached".to_owned()))
    }
}

/// Existing Package participant diagnostics or the original unchecked owner failure.
#[derive(Debug)]
pub enum PackageDomainVerificationInstallFailure {
    /// Existing native participant diagnostic, retained as a reported install failure.
    Existing(String),
    /// Same original producer payload, retained through required sibling finalization.
    Original(CallbackFailure),
}
impl std::fmt::Display for PackageDomainVerificationInstallFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Existing(value) => value.fmt(f), Self::Original(value) => value.fmt(f) }
    }
}
impl std::error::Error for PackageDomainVerificationInstallFailure {}

/// Package-authoritative parsed generation supplied to DomainVerification install preparation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageDomainVerificationParsedInstallFacts {
    /// Parsed manifest hosts and auto-verify declarations from Package's candidate generation.
    pub package: domain_verification_consumer::PackageDomainVerificationPackageFacts,
    /// Long version code of the same candidate package generation.
    pub version_code: i64,
    /// Target SDK version of the same candidate package generation.
    pub target_sdk_version: i32,
}

/// One new/update transition in Package's complete atomic install batch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageDomainVerificationInstallOperation {
    /// Adds a package which has no participant in the live pre-install generation.
    NewPackage {
        /// Parsed facts from the candidate Package generation.
        new_package: PackageDomainVerificationParsedInstallFacts,
    },
    /// Replaces one existing package participant in the same atomic install batch.
    UpdatePackage {
        /// Parsed facts from the live Package generation before the update.
        old_package: PackageDomainVerificationParsedInstallFacts,
        /// Parsed facts from the candidate Package generation after the update.
        new_package: PackageDomainVerificationParsedInstallFacts,
    },
}

/// Opaque DomainVerification participant token for a Package install settings commit.
#[must_use = "Package must commit these fragments and acknowledge, or drop after commit failure"]
pub trait PackageDomainVerificationInstallSettingsTransaction: Send {
    /// Package names whose DomainVerification fragments participate in this install commit.
    fn package_names(&self) -> &[String];
    /// Sibling settings fragments to persist in the matching outer `packages.xml` commit.
    fn post_install_settings_fragments(&self) -> &PackageDomainVerificationSettingsFragments;
    /// Publishes the prepared DomainVerification state after Package persistence succeeds.
    fn acknowledge(self: Box<Self>) -> Result<(), PackageDomainVerificationInstallFailure>;
}

struct StagingInner {
    sessions: Mutex<Option<Arc<dyn PackageStagedSessionSource>>>,
    apex: Arc<dyn ApexInfoSource>,
    observers: Mutex<Vec<ObserverRegistration>>,
    next_observer_id: Mutex<u64>,
}

/// PackageManagerNative's staged-APEX facade over the live PackageInstaller authority.
#[derive(Clone)]
pub struct StagingAuthority {
    inner: Arc<StagingInner>,
}

impl StagingAuthority {
    /// Creates an unattached production consumer backed by apexd's existing C++ Binder.
    pub fn native() -> Self {
        Self::new(Arc::new(NativeApexInfoSource))
    }

    /// Creates an unattached consumer around an apexd source.
    fn new(apex: Arc<dyn ApexInfoSource>) -> Self {
        Self {
            inner: Arc::new(StagingInner {
                sessions: Mutex::new(None),
                apex,
                observers: Mutex::new(Vec::new()),
                next_observer_id: Mutex::new(0),
            }),
        }
    }

    /// Attaches PackageInstaller's live, read-only authority exactly once.
    pub fn attach(&self, source: Arc<dyn PackageStagedSessionSource>) -> Result<(), String> {
        let mut slot =
            self.inner.sessions.lock().map_err(|_| {
                "PackageInstaller staged-session attachment lock poisoned".to_owned()
            })?;
        if slot.is_some() {
            return Err(
                "PackageInstaller staged-session source was attached more than once".to_owned(),
            );
        }
        *slot = Some(source);
        Ok(())
    }

    fn is_attached(&self) -> Result<bool, String> {
        Ok(self
            .inner
            .sessions
            .lock()
            .map_err(|_| "PackageInstaller staged-session attachment lock poisoned".to_owned())?
            .is_some())
    }

    fn session_source(&self) -> Result<Arc<dyn PackageStagedSessionSource>, String> {
        self.inner
            .sessions
            .lock()
            .map_err(|_| "PackageInstaller staged-session attachment lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "PackageInstaller staged-session source is not attached".to_owned())
    }

    fn queries(&self) -> binder::Result<Vec<ApexSessionQuery>> {
        self.session_source()
            .map_err(|error| remote_error(&error))?
            .ready_apex_queries()
            .map_err(|error| remote_error(&error))
    }

    fn infos_for_query(
        &self,
        query: &crate::native_package_state::staging::ApexSessionQuery,
    ) -> binder::Result<Vec<ApexInfo>> {
        let mut unique = Vec::<ApexInfo>::new();
        for info in self
            .inner
            .apex
            .staged_apex_infos(query)
            .map_err(|error| remote_error(&error))?
        {
            if let Some(existing) = unique
                .iter_mut()
                .find(|existing| existing.module_name == info.module_name)
            {
                *existing = info;
            } else {
                unique.push(info);
            }
        }
        Ok(unique)
    }

    fn module_names(&self) -> binder::Result<Vec<String>> {
        let mut result = Vec::new();
        for query in self.queries()? {
            result.extend(
                self.infos_for_query(&query)?
                    .into_iter()
                    .map(|info| info.module_name),
            );
        }
        Ok(result)
    }

    fn info(&self, module_name: &str) -> binder::Result<Option<StagedApexInfo>> {
        for query in self.queries()? {
            if let Some(info) = self
                .infos_for_query(&query)?
                .into_iter()
                .find(|info| info.module_name == module_name)
            {
                return Ok(Some(StagedApexInfo {
                    r#moduleName: info.module_name,
                    r#diskImagePath: info.module_path,
                    r#versionCode: info.version_code,
                    r#versionName: info.version_name,
                    r#hasClassPathJars: info.has_class_path_jars,
                }));
            }
        }
        Ok(None)
    }

    fn register(&self, observer: &Strong<dyn IStagedApexObserver>) -> binder::Result<()> {
        let id = {
            let mut next = self
                .inner
                .next_observer_id
                .lock()
                .map_err(|_| remote_error("staged observer ID lock poisoned"))?;
            *next = next
                .checked_add(1)
                .ok_or_else(|| remote_error("staged observer ID exhausted"))?;
            *next
        };
        let mut observer_binder = observer.as_binder();
        let weak: Weak<StagingInner> = Arc::downgrade(&self.inner);
        let mut recipient = DeathRecipient::new(move || {
            if let Some(inner) = weak.upgrade() {
                if let Ok(mut observers) = inner.observers.lock() {
                    observers.retain(|registration| registration.id != id);
                }
            }
        });
        let death_recipient = if observer_binder.is_remote() {
            // AOSP logs link failure but still records the observer.
            observer_binder
                .link_to_death(&mut recipient)
                .ok()
                .map(|_| recipient)
        } else {
            None
        };
        self.inner
            .observers
            .lock()
            .map_err(|_| remote_error("staged observer lock poisoned"))?
            .push(ObserverRegistration {
                id,
                observer: observer.clone(),
                binder: observer_binder,
                death_recipient,
            });
        Ok(())
    }

    fn unregister(&self, observer: &Strong<dyn IStagedApexObserver>) -> binder::Result<()> {
        let target = observer.as_binder();
        let registration = {
            let mut observers = self
                .inner
                .observers
                .lock()
                .map_err(|_| remote_error("staged observer lock poisoned"))?;
            observers
                .iter()
                .position(|registration| registration.binder == target)
                .map(|index| observers.remove(index))
        };
        if let Some(mut registration) = registration {
            if let Some(mut recipient) = registration.death_recipient.take() {
                let _ = registration.binder.unlink_to_death(&mut recipient);
            }
        }
        Ok(())
    }

    fn notify_observers(&self) -> binder::Result<()> {
        let observers = self
            .inner
            .observers
            .lock()
            .map_err(|_| remote_error("staged observer lock poisoned"))?;
        for registration in observers.iter() {
            let event = ApexStagedEvent {
                r#stagedApexModuleNames: self.module_names()?,
            };
            // This callback is oneway; like AOSP, failure is isolated to the observer.
            let _ = registration.observer.r#onApexStaged(&event);
        }
        Ok(())
    }
}

/// Narrow transition callback attached by Integration to PackageInstaller's live StagingManager.
///
/// PackageInstaller invokes this only at the API-34 ready/abort transitions that call
/// `notifyStagedApexObservers`. Each invocation queries the live staged-session source before
/// delivering the registered Binder callbacks; it carries no session state or mutation ability.
#[derive(Clone)]
pub struct PackageStagedApexObserverNotifier {
    staging: StagingAuthority,
}

impl PackageStagedApexObserverNotifier {
    /// Delivers one PackageInstaller-owned staged-APEX transition to current observers.
    pub fn notify_staged_apex_observers(&self) -> binder::Result<()> {
        self.staging.notify_observers()
    }
}

impl PackageSnapshot {
    /// PMS's wrapping AtomicInteger invalidation version, not the ProviderInfo projection ID.
    pub fn computer_pending_version(&self) -> i32 {
        self.computer_pending_version
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Original PMS.onChange notification after a live watched-state mutation.
    pub(crate) fn on_computer_state_changed(&self) {
        self.computer_pending_version
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    fn replace_live_state(&mut self, mut replacement: Self) {
        replacement.computer_pending_version = self.computer_pending_version.clone();
        #[cfg(target_os = "android")]
        { replacement.instant_app_installer = self.instant_app_installer.clone(); }
        *self = replacement;
        self.on_computer_state_changed();
    }

    /// ComputerEngine.filterSharedLibPackage with ordinary metadata flags (no
    /// MATCH_STATIC_SHARED_AND_SDK_LIBRARIES). Caller UID and target user are independent.
    pub fn filter_shared_library_metadata(
        &self,
        package_name: &str,
        calling_uid: i32,
        user_id: u32,
    ) -> Result<bool, String> {
        let manifests = self
            .manifests
            .as_ref()
            .ok_or_else(|| "Package manifest authority is incomplete for metadata".to_owned())?;
        let Some(manifest) = manifests.package(package_name) else { return Ok(false); };
        if self.settings.package(package_name).is_none() {
            return Ok(false);
        }
        let providers = [
            manifest.static_shared_library.then_some((
                manifest.static_shared_library_name.as_deref(),
                manifest.static_shared_library_version,
                true,
            )),
            manifest
                .sdk_library_name
                .as_deref()
                .map(|name| (Some(name), manifest.sdk_library_version_major, false)),
        ];
        for provider in providers.into_iter().flatten() {
            let (name, version, is_static) = provider;
            let Some(name) = name else { continue; };
            let libraries = self.shared_libraries.as_ref().ok_or_else(|| {
                "Package shared-library authority is incomplete for metadata".to_owned()
            })?;
            let Some(library) = libraries.versioned(name, version) else { continue; };
            let caller_app_id = u32::try_from(app_id(calling_uid))
                .map_err(|_| "negative metadata caller appId".to_owned())?;
            let resolved_uid = user_id
                .checked_mul(PER_USER_RANGE)
                .and_then(|base| base.checked_add(caller_app_id))
                .and_then(|uid| i32::try_from(uid).ok())
                .ok_or_else(|| "metadata dependency UID exceeds signed range".to_owned())?;
            let packages = PackageSnapshotAuthority::appops_management_packages_for_uid_locked(
                self,
                resolved_uid,
                calling_uid,
            )
            .map_err(|error| error.to_string())?;
            let appops_consumer::PackageAppOpsPackagesForUid::Packages(packages) = packages else {
                return Ok(true);
            };
            let mut allowed = false;
            for dependent in packages {
                if dependent == package_name {
                    allowed = true;
                    break;
                }
                let Some(setting) = self.settings.package(&dependent) else { continue; };
                let dependencies = if is_static {
                    setting.uses_static_libraries()
                } else {
                    setting.uses_sdk_libraries()
                };
                let Some(index) = dependencies.iter().position(|dependency| dependency.name() == library.name()) else {
                    continue;
                };
                // AOSP indexes the parsed package's version list using the Settings name index.
                // Do not replace that second owner fact with the persisted version or a default.
                let dependent_manifest = manifests.package(&dependent).ok_or_else(|| {
                    format!("library consumer {dependent:?} has no parsed package")
                })?;
                let declared = if is_static {
                    &dependent_manifest.uses_static_libraries
                } else {
                    &dependent_manifest.uses_sdk_libraries
                };
                let declared_version = declared
                    .get(index)
                    .ok_or_else(|| {
                        format!("library consumer {dependent:?} has no version at index {index}")
                    })?
                    .version;
                if Some(declared_version) == library.version() {
                    allowed = true;
                    break;
                }
            }
            if !allowed {
                return Ok(true);
            }
        }
        Ok(false)
    }

    // Common active-package metadata branch; public wrappers retain their own null/error results.
    fn ordinary_metadata_package_name(
        &self,
        name: &str,
        calling_uid: i32,
    ) -> binder::Result<Option<String>> {
        self.metadata_package_name(name, calling_uid, false)
    }

    fn metadata_package_name(
        &self,
        name: &str,
        calling_uid: i32,
        factory_only: bool,
    ) -> binder::Result<Option<String>> {
        let user_id = u32::try_from(calling_uid)
            .map_err(|_| remote_error("negative metadata caller UID"))?
            / PER_USER_RANGE;
        if !self.user_states.contains_user(user_id) {
            return Ok(None);
        }
        let name = self
            .resolve_internal_package_name(name, None, calling_uid)
            .map_err(|error| remote_error(&error))?;
        if factory_only && self.settings.disabled_system_package(&name).is_some() {
            // This branch requires the disabled Setting's own user-state identity. Never
            // substitute the active record or turn this missing implementation into null.
            return Err(remote_error(
                "disabled PackageSetting metadata/user-state path is not implemented",
            ));
        }
        let manifests = self
            .manifests
            .as_ref()
            .ok_or_else(|| remote_error("Package manifest authority is incomplete for metadata"))?;
        if manifests.package(&name).is_none() || self.settings.package(&name).is_none() {
            return Ok(None);
        }
        if factory_only
            && self
                .settings
                .package(&name)
                .map_or(false, |setting| !setting.is_system())
        {
            return Ok(None);
        }
        if self
            .filter_shared_library_metadata(&name, calling_uid, user_id)
            .map_err(|error| remote_error(&error))?
        {
            return Ok(None);
        }
        if self
            .visibility()?
            .filter_app_access(&name, calling_uid, user_id, false)
            .map_err(|error| remote_error(&error.to_string()))?
        {
            return Ok(None);
        }
        // PackageInfo/ApplicationInfo are generated from the parsed package and Settings, not
        // from a packages.list receipt. Keep final installed/hidden availability after filtering.
        if self.visibility_state.is_hidden_until_installed(&name)
            && !self
                .user_states
                .state(user_id, &name)
                .unwrap_or_default()
                .installed
        {
            return Ok(None);
        }
        Ok(self
            .user_states
            .is_available_for_installed_query(user_id, &name)
            .then_some(name))
    }

    /// `ComputerEngine.resolveInternalPackageNameInternalLocked` on this exact snapshot.
    /// The caller is the original Binder identity, not the requested Context user or an identity
    /// cleared for a later permission check. `None` is VERSION_CODE_HIGHEST, not library version.
    /// This is an internal Package operation, not a client-supplied authority argument.
    pub fn resolve_internal_package_name(
        &self,
        package_name: &str,
        version_code: Option<i64>,
        calling_uid: i32,
    ) -> Result<String, String> {
        if calling_uid < 0 {
            return Err("negative Binder caller UID in Package name resolution".to_owned());
        }
        let normalized = self
            .settings
            .renamed_package(package_name)
            .unwrap_or_else(|| package_name.to_owned());
        let libraries = self.shared_libraries.as_ref().ok_or_else(|| {
            "Package shared-library authority is incomplete for name resolution".to_owned()
        })?;
        let family = libraries.static_library_infos(&normalized);
        let Some(first) = family.first() else {
            return Ok(normalized);
        };
        let visible_versions = if matches!(app_id(calling_uid), 0 | 1000 | 2000) {
            None
        } else {
            // Reuse Package's original getPackagesForUid projection: target user is derived
            // before SDK-sandbox remapping, and instant/shared-UID/visibility rules stay there.
            let names = PackageSnapshotAuthority::appops_management_packages_for_uid_locked(
                self,
                calling_uid,
                calling_uid,
            )
            .map_err(|error| error.to_string())?;
            let mut versions = BTreeSet::new();
            if let appops_consumer::PackageAppOpsPackagesForUid::Packages(names) = names {
                for name in names {
                    let setting = self
                        .settings
                        .package(&name)
                        .ok_or_else(|| format!("UID package {name:?} has no Package setting"))?;
                    if let Some(dependency) = setting
                        .uses_static_libraries()
                        .iter()
                        .find(|dependency| dependency.name() == first.name())
                    {
                        versions.insert(dependency.version());
                    }
                }
            }
            if versions.is_empty() {
                return Ok(normalized);
            }
            Some(versions)
        };
        let mut highest = None;
        for library in family {
            if visible_versions.as_ref().map_or(false, |versions| {
                !library
                    .version()
                    .map_or(false, |version| versions.contains(&version))
            }) {
                continue;
            }
            if let Some(version_code) = version_code {
                if library.declaring_package_version() != version_code {
                    continue;
                }
                return library
                    .package_name()
                    .map(str::to_owned)
                    .ok_or_else(|| "static library has no internal package name".to_owned());
            }
            if highest.map_or(
                true,
                |previous: &crate::native_package_state::shared_libraries::SharedLibraryInfo| {
                    library.declaring_package_version() > previous.declaring_package_version()
                },
            ) {
                highest = Some(library);
            }
        }
        match highest {
            Some(library) => library
                .package_name()
                .map(str::to_owned)
                .ok_or_else(|| "static library has no internal package name".to_owned()),
            None => Ok(normalized),
        }
    }

    /// Creates a snapshot after the package registry and static/dynamic feature sources have been
    /// validated by their owners.
    pub fn new(packages: PackageRegistry, features: FeatureRegistry) -> Self {
        Self::with_settings(packages, PackageSettingsRegistry::default(), features)
    }

    /// Creates a snapshot backed by the full Package owner settings and imports authoritative
    /// shared-user names into UID lookup state.
    pub fn with_settings(
        mut packages: PackageRegistry,
        settings: PackageSettingsRegistry,
        features: FeatureRegistry,
    ) -> Self {
        for (app_id, name) in settings.shared_users() {
            packages.set_shared_uid_name(app_id, name);
        }
        Self {
            computer_pending_version: Arc::new(std::sync::atomic::AtomicI32::new(1)),
            #[cfg(target_os = "android")]
            instant_app_installer: None,
            state: Arc::new(PackageSnapshotState {
                generation: 1,
                packages,
                settings,
                features,
                user_states: {
                    let mut states = PackageUserStates::default();
                    states.insert(0, PackageUserStateRegistry::default());
                    states
                },
                uid_owners: UidOwnerRegistry::default(),
                manifests: None,
                provider_registry: None,
                disabled_system_manifests: None,
                shared_libraries: None,
                apps_filter: None,
                compatibility_mode_enabled: true,
                visibility_state: PackageVisibilityState::default(),
                framework_package_config: None,
                fallback_application_categories: Arc::default(),
                package_apex_facts: None,
                active_apex_manifests: None,
                apk_in_apex_scan_result: None,
                permission_upgrade_from_pre_r: None,
                device_upgrading: None,
                first_boot: None,
                #[cfg(target_os = "android")]
                boot_global_settings_write_failed: false,
                permission_boot_scan_order: None,
                required_verifier_packages: None,
                required_installer_package: None,
                required_permission_controller_package: None,
                setup_wizard_package: None,
                configured_known_packages: None,
                services_extension_package: None,
                resolver_identity: None,
                native_application_artifacts: None,
                overlay_configurations: None,
                #[cfg(target_os = "android")]
                app_data_boot_plan: None,
            }),
        }
    }

    /// Adds UserManager/ActivityManager/VoiceInteraction runtime state to a validated Package
    /// snapshot. These remain distinct owners and publish only the narrow facts Package consumes.
    pub fn with_runtime_state(
        mut self,
        user_states: PackageUserStates,
        uid_owners: UidOwnerRegistry,
    ) -> Self {
        self.user_states = user_states;
        self.uid_owners = uid_owners;
        self
    }

    /// Adds the complete AppsFilter/instant-app policy required for application Binder callers.
    pub fn with_visibility_policy(
        mut self,
        manifests: PackageManifestRegistry,
        apps_filter: AppsFilterState,
        visibility_state: PackageVisibilityState,
    ) -> Self {
        self.manifests = Some(manifests);
        self.provider_registry = None;
        self.apps_filter = Some(Arc::new(apps_filter));
        self.visibility_state = visibility_state;
        self
    }

    /// Adds the scanned factory manifests shadowed by updated system packages.
    ///
    /// Package keeps this separate from the active resolver graph, exactly like AOSP's disabled
    /// system-package settings, while Role default grants can inspect the factory permission list.
    pub fn with_disabled_system_manifests(mut self, manifests: PackageManifestRegistry) -> Self {
        self.disabled_system_manifests = Some(manifests);
        self
    }

    /// Retains the shared-library provider graph reconciled with this snapshot generation.
    pub fn with_shared_libraries(mut self, shared_libraries: SharedLibraryRegistry) -> Self {
        self.shared_libraries = Some(shared_libraries);
        self
    }

    /// Retains the RRO-resolved framework resources used by Package's KnownPackages owner.
    /// This is set only by the production restore path that consumed the immutable idmap token.
    #[cfg(target_os = "android")]
    fn with_framework_package_config(mut self, config: FrameworkPackageConfig) -> Self {
        self.framework_package_config = Some(config);
        self
    }

    /// Retains the Package scan's raw active-APEX facts for Permission's module checks.
    #[cfg(target_os = "android")]
    fn with_package_apex_facts(mut self, facts: BTreeMap<String, PackageApexFacts>) -> Self {
        self.package_apex_facts = Some(facts);
        self
    }

    /// Retains active APEX manifests parsed by Package's boot scan for MATCH_APEX queries.
    #[cfg(target_os = "android")]
    fn with_active_apex_manifests(mut self, manifests: PackageManifestRegistry) -> Self {
        self.active_apex_manifests = Some(manifests);
        self
    }

    /// Retains the complete APEX-container/APK-in-APEX scan result for the staging recovery
    /// query. This setter remains Package-private so no Integration owner can synthesize scan
    /// readiness or replace Package's boot facts.
    fn with_apk_in_apex_scan_result(mut self, result: PackageApkInApexScanResult) -> Self {
        self.apk_in_apex_scan_result = Some(result);
        self
    }

    /// Retains Permission's pre-R upgrade fact from the Package version that preceded this boot
    /// transaction. This remains private so Integration cannot supply a host-derived value.
    #[cfg(target_os = "android")]
    fn with_permission_upgrade_from_pre_r(mut self, upgrade: bool) -> Self {
        self.permission_upgrade_from_pre_r = Some(upgrade);
        self
    }

    /// Retains PackageManagerService's real partition-fingerprint upgrade classification.
    ///
    /// Only the successful production restore/scan paths may set this fact. Role separately
    /// checks the live `persist.pm.mock-upgrade` test property on every call, matching AOSP.
    #[cfg(target_os = "android")]
    fn with_device_upgrading(mut self, upgrading: bool) -> Self {
        self.device_upgrading = Some(upgrading);
        self
    }

    #[cfg(target_os = "android")]
    fn with_first_boot(mut self, first_boot: bool) -> Self {
        self.first_boot = Some(first_boot);
        self
    }

    /// Retains the one final Package scan/reconciliation order consumed by Permission boot.
    ///
    /// This is set only by the production restore/scan path.  Test and partial snapshots leave
    /// it absent, causing Permission boot to fail closed instead of enumerating a sorted map.
    #[cfg(target_os = "android")]
    fn with_permission_boot_scan_order(mut self, order: Vec<String>) -> Result<Self, String> {
        self.permission_boot_scan_order = Some(order);
        self.provider_registry = Some(Arc::new(
            activity_manager_consumer::ProviderRegistry::from_snapshot(&self)?,
        ));
        Ok(self)
    }

    /// Retains the PMS constructor's resolved identities in original dependency order.
    #[cfg(target_os = "android")]
    fn with_boot_resolved_packages(mut self) -> Result<Self, String> {
        let mut resolver_identity = resolve_intent_helper::ResolverIdentity::new(
            framework_known_package_config(&self)?.custom_resolver_activity(),
        );
        for name in self
            .permission_boot_scan_order
            .as_ref()
            .ok_or_else(|| "PMS resolver initialization requires package commit order".to_owned())?
        {
            resolver_identity.record_package(name);
        }
        self.resolver_identity = Some(resolver_identity);
        self.required_verifier_packages = Some(resolve_known_package_names(
            &self,
            PackageKnownPackage::Verifier,
        )?);
        self.required_installer_package =
            resolve_known_package_names(&self, PackageKnownPackage::Installer)?
                .into_iter()
                .next();
        self.required_permission_controller_package =
            resolve_known_package_names(&self, PackageKnownPackage::PermissionController)?
                .into_iter()
                .next();
        self.setup_wizard_package = Some(
            resolve_known_package_names(&self, PackageKnownPackage::SetupWizard)?
                .into_iter()
                .next(),
        );
        let config = framework_known_package_config(&self)?;
        let text_classifier = [
            config.services_extension_package(),
            config.default_text_classifier_package(),
        ]
        .into_iter()
        .map(|name| self.ensure_system_package_name(Some(name)))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .collect();
        let configurator =
            self.ensure_system_package_name(Some(config.device_configurator_package()))?;
        let predictor = self.ensure_system_package_name(flattened_component_package(
            config.default_app_prediction_service(),
        ))?;
        let incident =
            self.ensure_system_package_name(Some(config.incident_report_approver_package()))?;
        let retail_demo = retail_demo_known_package(&self)?;
        let recents = self.ensure_system_package_name(flattened_component_package(
            config.recents_component_name(),
        ))?;
        let services_extension_name = config.services_extension_package().to_owned();
        self.configured_known_packages = Some(PackageKnownPackagesRaw {
            entries: vec![
                (PackageKnownPackage::SystemTextClassifier, text_classifier),
                (
                    PackageKnownPackage::Configurator,
                    configurator.into_iter().collect(),
                ),
                (
                    PackageKnownPackage::AppPredictor,
                    predictor.into_iter().collect(),
                ),
                (
                    PackageKnownPackage::IncidentReportApprover,
                    incident.into_iter().collect(),
                ),
                (PackageKnownPackage::RetailDemo, retail_demo),
                (PackageKnownPackage::Recents, recents.into_iter().collect()),
            ],
        });
        self.services_extension_package = Some(self
            .ensure_system_package_name(Some(&services_extension_name))?
            .filter(|name| !name.is_empty())
            .ok_or_else(|| "Required services extension package is missing, check config_servicesExtensionPackage.".to_owned())?);
        Ok(self)
    }

    // PMS ensureSystemPackageName: after clearCallingIdentity the target is USER_SYSTEM and the
    // actual process is system_server. These flags request no Permission callbacks or
    // component arrays; this uses the same active metadata generation availability checks.
    #[cfg(target_os = "android")]
    fn ensure_system_package_name(&self, name: Option<&str>) -> Result<Option<String>, String> {
        let Some(name) = name else { return Ok(None); };
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let caller = binder::ThreadState::get_calling_uid() as i32;
        if self
            .metadata_package_name(name, caller, true)
            .map_err(|error| error.to_string())?
            .is_some()
        {
            return Ok(Some(name.to_owned()));
        }
        let extended = self
            .metadata_package_name(name, caller, false)
            .map_err(|error| error.to_string())?;
        if let Some(internal_name) = &extended {
            let setting = self
                .settings
                .package(internal_name)
                .ok_or_else(|| "PackageInfo result lost its Setting".to_owned())?;
            let uid = i32::try_from(setting.app_id())
                .map_err(|_| "PackageInfo UID exceeds signed range".to_owned())?;
            native_framework::native_log_output::security_event("145981139", uid, "");
        }
        native_framework::native_log_output::warning(
            native_framework::native_log_output::SYSTEM,
            "PackageManager",
            &format!(
                "Missing required system package: {name}{}",
                if extended.is_some() {
                    ", but found with extended search."
                } else {
                    "."
                }
            ),
        );
        Ok(None)
    }

    /// Retains the exact non-core package set selected during synchronous boot reconciliation.
    #[cfg(target_os = "android")]
    fn with_app_data_boot_plan(mut self, mut plan: PackageAppDataBootPlan) -> Self {
        plan.preparation_generation = self.generation;
        self.app_data_boot_plan = Some(plan);
        self
    }

    fn core_query_caller(&self, raw_uid: i32) -> binder::Result<CoreQueryCaller> {
        if raw_uid < 0 {
            return Err(remote_error("invalid negative Binder caller UID"));
        }
        let uid = self
            .uid_owners
            .normalize_calling_uid(raw_uid)
            .map_err(|error| remote_error(&error.to_string()))?;
        let user_id = u32::try_from(raw_uid / i32::try_from(PER_USER_RANGE).unwrap_or(100_000))
            .map_err(|_| remote_error("invalid negative Binder caller UID"))?;
        if (0..10_000).contains(&app_id(uid)) {
            return Ok(CoreQueryCaller::Trusted {
                user_id,
                bypass_uninstalled_filter: matches!(uid, 0 | 1000 | 2000),
            });
        }
        self.visibility()?
            .caller(raw_uid)
            .map(CoreQueryCaller::Filtered)
            .map_err(|error| remote_error(&error.to_string()))
    }

    fn has_active_package(&self, package_name: &str) -> bool {
        self.packages.package(package_name).is_some()
            && self.settings.package(package_name).is_some()
    }

    fn visibility(&self) -> binder::Result<PackageVisibility<'_>> {
        let manifests = self.manifests.as_ref().ok_or_else(|| {
            remote_error("Package manifest authority is not complete for application callers")
        })?;
        let apps_filter = self.apps_filter.as_ref().ok_or_else(|| {
            remote_error("Package AppsFilter authority is not complete for application callers")
        })?;
        Ok(PackageVisibility::new(
            &self.packages,
            &self.settings,
            manifests,
            &self.user_states,
            &self.uid_owners,
            apps_filter,
            &self.visibility_state,
        ).with_apex_manifests(self.active_apex_manifests.as_ref()))
    }

    fn application_visible(
        &self,
        package_name: &str,
        caller: &CoreQueryCaller,
    ) -> binder::Result<bool> {
        match caller {
            CoreQueryCaller::Trusted { user_id, .. } => Ok(self.has_active_package(package_name)
                && self
                    .user_states
                    .is_available_for_installed_query(*user_id, package_name)),
            CoreQueryCaller::Filtered(caller) => {
                Ok(self.visibility()?.application_visible(package_name, caller))
            }
        }
    }

    fn including_uninstalled_visible(
        &self,
        package_name: &str,
        caller: &CoreQueryCaller,
    ) -> binder::Result<bool> {
        match caller {
            CoreQueryCaller::Trusted {
                user_id,
                bypass_uninstalled_filter,
            } => Ok(self.has_active_package(package_name)
                && (*bypass_uninstalled_filter
                    || self
                        .user_states
                        .state(*user_id, package_name)
                        .map(|state| state.installed)
                        .unwrap_or(false))),
            CoreQueryCaller::Filtered(caller) => Ok(self
                .visibility()?
                .including_uninstalled_visible(package_name, caller)),
        }
    }

    fn uid_name_visible(&self, app_id: u32, caller: &CoreQueryCaller) -> binder::Result<bool> {
        match caller {
            CoreQueryCaller::Trusted { .. } => {
                if caller.bypasses_uninstalled_filter() {
                    return Ok(true);
                }
                self.packages.packages_for_app_id(app_id).iter().try_fold(
                    false,
                    |visible, package_name| {
                        Ok(visible || self.including_uninstalled_visible(package_name, caller)?)
                    },
                )
            }
            CoreQueryCaller::Filtered(caller) => {
                Ok(self.visibility()?.shared_uid_name_visible(app_id, caller))
            }
        }
    }

    /// ComputerEngine.getNameForUid on this exact Computer snapshot and Binder caller.
    /// PackageInstaller has a distinct caller-cleared helper; it must not be reused here.
    pub(crate) fn name_for_uid_for_caller(
        &self, uid: i32, calling_uid: i32,
    ) -> binder::Result<Option<String>> {
        let caller = self.core_query_caller(calling_uid)?;
        if caller.is_instant_app() { return Ok(None); }
        let uid = self.uid_owners.normalize_name_query_uid(uid)
            .map_err(|error| remote_error(&error.to_string()))?;
        let Ok(uid) = u32::try_from(uid) else { return Ok(None); };
        let app_id = uid % PER_USER_RANGE;
        if let Some(shared_name) = self.settings.shared_user_name(app_id) {
            return Ok(self.uid_name_visible(app_id, &caller)?
                .then(|| format!("{shared_name}:{app_id}")));
        }
        let Some((name, _)) = self.settings.packages_in_array_map_order()
            .find(|(_, setting)| setting.app_id() == app_id) else { return Ok(None); };
        Ok(self.including_uninstalled_visible(name, &caller)?.then(|| name.to_owned()))
    }
}


/// Shared Package snapshot and lock capability used by in-process Package consumers.
///
/// This value retains the live owner allocation; it does not copy Package state or expose the
/// underlying locks directly.
#[derive(Clone)]
pub struct PackageSnapshotAuthority {
    snapshot: Arc<RwLock<PackageSnapshot>>,
    external_sources_policy:
        Arc<RwLock<Option<native_package_manager_internal_client::ExternalSourcesPolicyRef>>>,
    computer_snapshots: Arc<computer::ComputerSnapshots>,
    #[cfg(target_os = "android")]
    explicit_intent_filter_compat: Arc<dataloader_consumer::ExplicitIntentFilterCompatSlot>,
    #[cfg(target_os = "android")]
    package_property: Arc<package_property::PackageProperty>,
    mutation_lock: PackageMutationLock,
    changed_packages: Arc<changed_packages_tracker::ChangedPackagesTracker>,
    install_lock: PackageInstallLock,
    package_usage: Arc<Mutex<shutdown::PackageUsageHistory>>,
    package_list_persistence: Arc<Mutex<Option<shutdown::PackageListPersistence>>>,
    #[cfg(target_os = "android")]
    safe_mode: Arc<AtomicBool>,
    #[cfg(target_os = "android")]
    system_ready: Arc<AtomicBool>,
    frozen_packages: Arc<Mutex<BTreeMap<String, u32>>>,
    settings_persistence: Arc<Mutex<Option<settings_persistence::PackageSettingsPersistence>>>,
    restrictions_persistence:
        Arc<Mutex<Option<restrictions_persistence::PackageRestrictionsPersistence>>>,
    #[cfg(target_os = "android")]
    user_app_data_context: Option<Arc<user_app_data::AppDataContext>>,
}

/// The ActivityInfo fields returned by PackageManagerInternal.resolveIntentExported for the
/// current no-data ActivityTaskSupervisor caller. This value is produced from one Computer
/// snapshot; it does not retain a second resolver or Package state.
#[derive(Clone, Debug)]
pub struct ExportedResolvedActivity {
    /// Selected component and per-user application facts.
    pub component: crate::native_package_state::component_resolver::ResolvedComponent,
    /// Generation of the same selected Computer snapshot.
    pub package_generation: u64,
    /// Original ApplicationInfo resource fields generated from the same selected Computer.
    pub application_resources: native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
        NativeApplicationResources::NativeApplicationResources,
}

/// The two original `ServiceInfo` fields checked by JobSchedulerService before it clears the
/// incoming Binder identity. This is a projection of one live Package snapshot, not Job state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JobServiceInfoForCaller {
    /// `ServiceInfo.applicationInfo.uid` for the caller's user.
    pub uid: i32,
    /// The service declaration's `android:permission`, including an absent value.
    pub permission: Option<String>,
}

/// Live Package signing facts used only to authenticate installer-provided APK checksums.
///
/// These certificate bytes are copied from one current Package snapshot read.  No Package
/// registry, generation, path, or session state is retained by the checksum consumer.
#[cfg(target_os = "android")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageChecksumInstallerSigning {
    /// Current installer signer DER encodings from the one live Package snapshot, in the
    /// API-34 signing-details order used for the default trusted-installer certificate.
    pub current: Vec<CertificateBytes>,
    /// Historical signer DER encodings from that same snapshot's proof-of-rotation lineage,
    /// consulted only after no current signer satisfies an explicit trusted-installer allowlist.
    pub past: Vec<CertificateBytes>,
}

/// One required verifier after API-34's per-user effective-enabled filtering.
#[cfg(target_os = "android")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageApkRequiredVerifier {
    /// Installed verifier package name from SystemConfig's required-verifier list.
    pub package_name: String,
    /// Full verifier UID for the verification user, or `-1` when Package cannot resolve it.
    pub uid: i32,
}

/// One live `ACTION_PACKAGE_NEEDS_VERIFICATION` manifest receiver selected by Package.
#[cfg(target_os = "android")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageApkVerifierReceiver {
    /// Receiver package selected by Package's component resolver.
    pub package_name: String,
    /// Receiver class selected by Package's component resolver.
    pub class_name: String,
    /// Full receiver UID for the verification user.
    pub uid: i32,
}

/// Installed-package authentication facts for one manifest sufficient-verifier declaration.
#[cfg(target_os = "android")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageApkSufficientVerifierPackage {
    /// Installed package matching the base APK's manifest verifier declaration.
    pub package_name: String,
    /// `AndroidPackage.getUid()` appId spelling used by `InstallPackageHelper.getUidForVerifier`.
    pub verifier_uid: i32,
    /// Present only when the installed package has exactly one current signer and its key parses.
    pub sole_signer_public_key_der: Option<Vec<u8>>,
}

/// One generation-bound Package projection for ordinary APK verification policy.
#[cfg(target_os = "android")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageApkVerifierSnapshot {
    /// Exact Package snapshot generation used for every projected fact.
    pub generation: u64,
    /// Whether the install candidate already exists in Package Settings.
    pub candidate_exists: bool,
    /// Enabled required verifiers in SystemConfig order.
    pub required_verifiers: Vec<PackageApkRequiredVerifier>,
    /// Live manifest receivers matching the verification intent and direct-Boot flags.
    pub receivers: Vec<PackageApkVerifierReceiver>,
    /// Installed packages requested by the base APK's sufficient-verifier declarations.
    pub sufficient_packages: Vec<PackageApkSufficientVerifierPackage>,
}

/// Exact Package-owned inputs for the API-34 `ApkChecksums` authority.
///
/// The handoff is intentionally not cloneable.  Integration may consume it once, before Package
/// publication, to bind checksum work to this Package snapshot authority and this existing
/// `PackageManagerBg` Handler.
#[cfg(target_os = "android")]
pub struct PackageChecksumAuthorityHandoff {
    snapshot_authority: PackageSnapshotAuthority,
    package_manager_bg_handler: Handler,
}

#[cfg(target_os = "android")]
impl PackageChecksumAuthorityHandoff {
    /// Consumes this one-shot handoff into the matching live Package snapshot authority and the
    /// existing `PackageManagerBg` Handler, so checksum work cannot pair either input with a
    /// replacement Package owner, snapshot, or queue.
    pub fn into_parts(self) -> (PackageSnapshotAuthority, Handler) {
        (self.snapshot_authority, self.package_manager_bg_handler)
    }
}

/// PackageManager's one production handoff for PackageInstaller operations which do not belong
/// to a mutable install session.
///
/// API-34 obtains checksum, uninstall, and install-existing work from the same PMS instance.
/// Keeping these capabilities in one non-cloneable value prevents Integration from pairing an
/// `ApkChecksums` endpoint from one Package owner with the mutation lock, `PackageHandler`,
/// protected-package source, locked-task source, or pending-kill callbacks of another. Late D02,
/// D03, and D04 owners remain attached to their narrow cells after this value is consumed; taking
/// the handoff is not a readiness acknowledgement.
#[cfg(target_os = "android")]
pub struct PackageInstallerPackageDirectEffectsHandoff {
    checksum: PackageChecksumAuthorityHandoff,
    snapshot_authority: PackageSnapshotAuthority,
    package_handler: PackageInstallHandlerExecutor,
    protected_packages: PackageUninstallProtectedPackagesHandoff,
    locked_task: PackageUninstallLockedTaskAttachment,
    activity_manager: PackageUninstallActivityManagerAttachment,
    permission: PackageUninstallPermissionAttachment,
    uninstall_callbacks: Arc<dyn PackageUninstallPackageCallbacks>,
}

#[cfg(target_os = "android")]
impl PackageInstallerPackageDirectEffectsHandoff {
    /// Consumes the complete Package-owned direct-operation capability set exactly once.
    ///
    /// The tuple is intentionally owner-specific rather than a generic effects registry. The
    /// sibling install-effects crate must retain every member in one production direct-effects
    /// authority and must not expose the snapshot or Handler to PackageInstaller itself.
    pub fn into_parts(
        self,
    ) -> (
        PackageChecksumAuthorityHandoff,
        PackageSnapshotAuthority,
        PackageInstallHandlerExecutor,
        PackageUninstallProtectedPackagesHandoff,
        PackageUninstallLockedTaskAttachment,
        PackageUninstallActivityManagerAttachment,
        PackageUninstallPermissionAttachment,
        Arc<dyn PackageUninstallPackageCallbacks>,
    ) {
        (
            self.checksum,
            self.snapshot_authority,
            self.package_handler,
            self.protected_packages,
            self.locked_task,
            self.activity_manager,
            self.permission,
            self.uninstall_callbacks,
        )
    }
}

/// Package-owned source for PackageInstaller's operation-scoped `Computer` projection.
///
/// This value retains only the one live Package authority. It neither copies the package
/// registry nor holds a second generation counter; each fresh projection records the generation
/// observed under Package's snapshot read lock.
#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct PackageInstallerSnapshotFactsSource {
    snapshot_authority: PackageSnapshotAuthority,
    metadata: package_binder::MetadataSources,
}

/// Original snapshotComputer() retained across one Callbacks.handleMessage batch. This read
/// view is deliberately distinct from PackageInstaller's existing write-generation receipts.
#[cfg(target_os = "android")]
pub struct PackageInstallerCallbackComputer {
    computer: Arc<computer::Computer>,
    metadata: package_binder::MetadataSources,
}

#[cfg(target_os = "android")]
impl PackageInstallerCallbackComputer {
    /// Applies the original nullable-target query filter to this retained Computer.
    pub fn can_query_package(&self, uid: i32, package: Option<&str>)
        -> Result<bool, CallbackFailure> {
        let package = package.map(|name| name.to_utf16_vec());
        launcher_apps_consumer::can_query_package_on_computer(&self.computer,
            &self.metadata, uid, package.as_deref())
    }
}

/// One generation-bound Package view used throughout a single PackageInstaller operation.
///
/// Every query reacquires Package's read lock and rejects unless the live generation still equals
/// `generation`; caller-filtered queries additionally reuse the original Binder UID frozen with
/// that generation. Thus a successful set of queries can only describe one immutable Package
/// publication and caller, while Package mutation is never blocked across calls into other owners.
#[cfg(target_os = "android")]
pub struct PackageInstallerSnapshotFacts {
    snapshot_authority: PackageSnapshotAuthority,
    generation: u64,
    calling_uid: i32,
}

/// Package-owned placement facts projected from one live `Computer` generation.
///
/// Absence remains the outer `Option`: a present package can independently carry `None` for
/// `PackageSetting.volumeUuid`, which is API-34's internal-private-volume representation.
#[cfg(target_os = "android")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallerInstalledPackagePlacementFacts {
    system_app: bool,
    volume_uuid: Option<String>,
}

/// Package-owned installed manifest and signing projection from one immutable generation.
///
/// The value is intentionally consumed when crossing into PackageInstaller: Package retains no
/// second registry and PackageInstaller receives only the frozen shared parsing shapes.
#[cfg(target_os = "android")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallerInstalledValidationProjection {
    package_lite: PackageParsingPackageLite,
    signing_details: PackageParsingSigningDetails,
}

#[cfg(target_os = "android")]
impl PackageInstallerInstalledValidationProjection {
    /// Transfers the exact Package generation's manifest and signing facts to the PI adapter.
    pub fn into_parts(self) -> (PackageParsingPackageLite, PackageParsingSigningDetails) {
        (self.package_lite, self.signing_details)
    }
}

#[cfg(target_os = "android")]
impl PackageInstallerInstalledPackagePlacementFacts {
    /// `ApplicationInfo.isSystemApp()` derived from the exact active `PackageSetting`.
    pub fn system_app(&self) -> bool {
        self.system_app
    }

    /// Exact nullable `ApplicationInfo.volumeUuid`; `None` means internal private storage.
    pub fn volume_uuid(&self) -> Option<&str> {
        self.volume_uuid.as_deref()
    }
}

#[cfg(target_os = "android")]
impl PackageInstallerSnapshotFactsSource {
    fn new(snapshot_authority: PackageSnapshotAuthority, metadata: package_binder::MetadataSources) -> Self {
        Self { snapshot_authority, metadata }
    }

    /// Same original immutable Computer cache; no package lock is kept across user predicates
    /// or callback Binder invocations, and a later publication cannot turn this view stale.
    pub fn callback_computer(&self)
        -> Result<PackageInstallerCallbackComputer, CallbackFailure> {
        let computer = self.snapshot_authority.computer_snapshots.unfiltered(&self.snapshot_authority)
            .map_err(|error| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, error)))?;
        Ok(PackageInstallerCallbackComputer { computer, metadata: self.metadata.clone() })
    }

    /// Verifies that every Package-owned fact required by PackageInstaller is published.
    pub fn ensure_ready(&self) -> Result<(), String> {
        let snapshot =
            self.snapshot_authority.snapshot.read().map_err(|_| {
                "Package snapshot read lock poisoned for PackageInstaller".to_owned()
            })?;
        package_installer_snapshot_ready(&snapshot)
    }

    /// Acquires a fresh immutable Package generation for one complete PackageInstaller operation.
    pub fn fresh_snapshot(&self) -> Result<PackageInstallerSnapshotFacts, String> {
        self.fresh_snapshot_for_caller(package_installer_calling_uid()?)
    }

    /// Acquires one generation-bound PackageInstaller view with the original Binder caller.
    ///
    /// PackageInstaller must use this form when it clears Binder identity before entering owner
    /// state. The caller UID is retained only as immutable query context; Package remains the
    /// sole owner of package visibility and revalidates the generation on every operation.
    pub fn fresh_snapshot_for_caller(
        &self,
        calling_uid: i32,
    ) -> Result<PackageInstallerSnapshotFacts, String> {
        if calling_uid < 0 {
            return Err("PackageInstaller snapshot caller UID is negative".to_owned());
        }
        let generation = {
            let snapshot = self.snapshot_authority.snapshot.read().map_err(|_| {
                "Package snapshot read lock poisoned for PackageInstaller".to_owned()
            })?;
            package_installer_snapshot_ready(&snapshot)?;
            snapshot.generation
        };
        Ok(PackageInstallerSnapshotFacts {
            snapshot_authority: self.snapshot_authority.clone(),
            generation,
            calling_uid,
        })
    }

    /// Returns whether a PackageInstaller receipt still names this owner's live generation.
    pub fn is_generation_current(&self, generation: u64) -> Result<bool, String> {
        if generation == 0 {
            return Ok(false);
        }
        Ok(self
            .snapshot_authority
            .snapshot
            .read()
            .map_err(|_| {
                "Package snapshot read lock poisoned for PackageInstaller currentness".to_owned()
            })?
            .generation
            == generation)
    }
}

// ComputerEngine.canQueryPackage operates on one selected Computer generation. Both the
// PackageInstaller view and AppHibernation's live PMI lookup use this same Package authority;
// only their snapshot-capture boundaries differ.
#[cfg(target_os = "android")]
fn can_query_package_snapshot(
    snapshot: &PackageSnapshot,
    uid: i32,
    package_name: &str,
    consumer: &str,
) -> Result<bool, String> {
    if uid < 0 {
        return Err(format!("{consumer} visibility UID is negative"));
    }
    if uid == 0 {
        return Ok(true);
    }
    let user_id = u32::try_from(uid)
        .map_err(|_| format!("{consumer} visibility UID is negative"))?
        / PER_USER_RANGE;
    let app_id = u32::try_from(app_id(uid))
        .map_err(|_| format!("{consumer} visibility appId is negative"))?;
    if snapshot.settings.shared_user_name(app_id).is_none()
        && !snapshot
            .settings
            .packages_in_array_map_order()
            .any(|(_, setting)| setting.app_id() == app_id)
    {
        return Ok(false);
    }
    if package_uid_from_snapshot(snapshot, package_name, user_id, true)?.is_some() {
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            format!("Package manifest authority is incomplete for {consumer} visibility")
        })?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
            format!("Package AppsFilter authority is incomplete for {consumer} visibility")
        })?;
        return PackageVisibility::new(
            &snapshot.packages,
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            &snapshot.uid_owners,
            apps_filter,
            &snapshot.visibility_state,
        )
        .filter_app_access(package_name, uid, user_id, false)
        .map(|filtered| !filtered)
        .map_err(|error| error.to_string());
    }
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
        format!("Package manifest authority is incomplete for {consumer} visibility")
    })?;
    let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
        format!("Package AppsFilter authority is incomplete for {consumer} visibility")
    })?;
    Ok(snapshot
        .settings
        .packages_in_array_map_order()
        .filter(|(_, setting)| setting.app_id() == app_id)
        .filter_map(|(name, _)| manifests.package(name))
        .any(|manifest| apps_filter.can_query_package(manifest, package_name)))
}

#[cfg(target_os = "android")]
impl PackageInstallerSnapshotFacts {
    /// Nonzero Package generation bound to this operation view.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    fn with_snapshot<R>(
        &self,
        operation: &str,
        action: impl FnOnce(&PackageSnapshot) -> Result<R, String>,
    ) -> Result<R, String> {
        let snapshot = self
            .snapshot_authority
            .snapshot
            .read()
            .map_err(|_| format!("Package snapshot read lock poisoned for {operation}"))?;
        if snapshot.generation != self.generation {
            return Err(format!(
                "PackageInstaller Package snapshot generation {} became stale before {operation}; live generation is {}",
                self.generation, snapshot.generation
            ));
        }
        action(&snapshot)
    }

    /// Tests the caller against PMS's boot-stable required-verifier package names.
    pub fn is_caller_verifier(&self, uid: i32) -> Result<bool, String> {
        self.with_snapshot("verifier authorization", |snapshot| {
            let uid = u32::try_from(uid)
                .map_err(|_| "PackageInstaller verifier UID is negative".to_owned())?;
            let user_id = uid / PER_USER_RANGE;
            let required = snapshot
                .required_verifier_packages
                .as_ref()
                .ok_or_else(|| "Package required-verifier authority is incomplete".to_owned())?;
            for package_name in required {
                if package_uid_from_snapshot(snapshot, package_name, user_id, true)? == Some(uid) {
                    return Ok(true);
                }
            }
            Ok(false)
        })
    }

    /// Returns `Computer.getFlagsForUid(uid) & ApplicationInfo.FLAG_SYSTEM != 0`.
    pub fn is_system_app_uid(&self, uid: i32) -> Result<bool, String> {
        self.with_snapshot("system-app UID query", |snapshot| {
            let original_uid = u32::try_from(uid)
                .map_err(|_| "PackageInstaller system-app UID is negative".to_owned())?;
            let normalized_uid = if is_sdk_sandbox_uid(uid) {
                u32::try_from(
                    snapshot
                        .uid_owners
                        .base_sdk_sandbox_uid()
                        .map_err(|error| error.to_string())?,
                )
                .map_err(|_| "Package SDK sandbox owner UID is negative".to_owned())?
            } else {
                original_uid
            };
            let app_id = normalized_uid % PER_USER_RANGE;
            // API-34 evaluates `getFlagsForUid(callingUid)` under the original PackageInstaller
            // Binder caller. Native PackageInstaller clears ambient identity before entering its
            // owner state, but carries that exact UID as this argument. Re-reading Binder TLS
            // here would silently turn an app query into SYSTEM_UID visibility.
            let caller = snapshot
                .core_query_caller(uid)
                .map_err(|error| error.to_string())?;
            if caller.is_instant_app()
                || !snapshot
                    .uid_name_visible(app_id, &caller)
                    .map_err(|error| error.to_string())?
            {
                return Ok(false);
            }
            Ok(snapshot
                .settings
                .packages_in_array_map_order()
                .any(|(_, setting)| setting.app_id() == app_id && setting.is_system()))
        })
    }

    /// Projects the existing-app inputs used by API-34
    /// `InstallLocationUtils.resolveInstallVolume`.
    ///
    /// `getApplicationInfo(packageName, MATCH_ANY_USER)` only returns an active package. Once
    /// active, its flags and volume UUID come from the matching `PackageSetting`. An incoherent
    /// active publication fails closed instead of treating an unknown placement as package
    /// absence.
    pub fn installed_package_placement(
        &self,
        package_name: &str,
    ) -> Result<Option<PackageInstallerInstalledPackagePlacementFacts>, String> {
        self.with_snapshot("installed-package placement query", |snapshot| {
            if snapshot.packages.package(package_name).is_none() {
                return Ok(None);
            }
            let setting = snapshot.settings.package(package_name).ok_or_else(|| {
                format!(
                    "active PackageInstaller placement package {package_name:?} has no PackageSetting"
                )
            })?;
            Ok(Some(PackageInstallerInstalledPackagePlacementFacts {
                system_app: setting.is_system(),
                volume_uuid: setting.volume_uuid().map(str::to_owned),
            }))
        })
    }

    /// Projects API-34's installed `PackageInfo`/`PackageLite` facts for inherit validation.
    ///
    /// Absence means the exact package is not actively installed for the requested user. Any
    /// incoherence in Package's active manifest, settings, signing lineage, or split publication
    /// fails closed while this operation remains bound to `generation`.
    pub fn installed_package_validation(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<Option<PackageInstallerInstalledValidationProjection>, String> {
        self.with_snapshot("installed-package validation query", |snapshot| {
            let user_id = u32::try_from(user_id)
                .map_err(|_| "PackageInstaller validation user ID is negative".to_owned())?;
            if !snapshot.user_states.contains_user(user_id) {
                return Ok(None);
            }
            let Some(record) = snapshot.packages.package(package_name) else {
                return Ok(None);
            };
            let setting = snapshot.settings.package(package_name).ok_or_else(|| {
                format!(
                    "active PackageInstaller validation package {package_name:?} has no PackageSetting"
                )
            })?;
            if record.app_id() != setting.app_id() {
                return Err(format!(
                    "active PackageInstaller validation package {package_name:?} appId {} disagrees with PackageSetting {}",
                    record.app_id(),
                    setting.app_id()
                ));
            }
            if !snapshot
                .user_states
                .state(user_id, package_name)
                .ok_or_else(|| format!("Package user {user_id} disappeared during validation"))?
                .installed
            {
                return Ok(None);
            }
            let manifest = snapshot
                .manifests
                .as_ref()
                .ok_or_else(|| {
                    "Package manifest authority is incomplete for installed validation".to_owned()
                })?
                .package(package_name)
                .ok_or_else(|| {
                    format!(
                        "active PackageInstaller validation package {package_name:?} has no manifest"
                    )
                })?;
            if manifest.package_name != package_name {
                return Err(format!(
                    "PackageInstaller validation package {package_name:?} resolved to manifest {:?}",
                    manifest.package_name
                ));
            }
            if setting.version_code() != manifest.version_code {
                return Err(format!(
                    "PackageInstaller validation package {package_name:?} has PackageSetting version {} but manifest version {}",
                    setting.version_code(),
                    manifest.version_code
                ));
            }
            let package_lite = package_installer_package_lite(setting, manifest)?;
            let signing_details = package_installer_signing_details(setting)?;
            Ok(Some(PackageInstallerInstalledValidationProjection {
                package_lite,
                signing_details,
            }))
        })
    }

    /// Returns installed package names for a UID in Package's authoritative settings order.
    pub fn packages_for_uid(&self, uid: i32) -> Result<Vec<String>, String> {
        self.with_snapshot("packages-for-UID query", |snapshot| {
            let raw_uid = uid;
            let uid = u32::try_from(raw_uid)
                .map_err(|_| "PackageInstaller package UID is negative".to_owned())?;
            let user_id = uid / PER_USER_RANGE;
            if !snapshot.user_states.contains_user(user_id) {
                return Ok(Vec::new());
            }
            let calling_uid = self.calling_uid;
            let visibility = snapshot.visibility().map_err(|error| error.to_string())?;
            if visibility
                .caller(calling_uid)
                .map_err(|error| error.to_string())?
                .is_instant_app()
            {
                return Ok(Vec::new());
            }
            let normalized_uid = if is_sdk_sandbox_uid(raw_uid) {
                u32::try_from(
                    snapshot
                        .uid_owners
                        .base_sdk_sandbox_uid()
                        .map_err(|error| error.to_string())?,
                )
                .map_err(|_| "Package SDK sandbox owner UID is negative".to_owned())?
            } else {
                uid
            };
            let app_id = normalized_uid % PER_USER_RANGE;
            let mut packages = Vec::new();
            for (package_name, setting) in snapshot.settings.packages_in_array_map_order() {
                if setting.app_id() != app_id
                    || snapshot.packages.package(package_name).is_none()
                    || !snapshot
                        .user_states
                        .state(user_id, package_name)
                        .map(|state| state.installed)
                        .unwrap_or(false)
                    || visibility
                        .filter_app_access(package_name, calling_uid, user_id, false)
                        .map_err(|error| error.to_string())?
                {
                    continue;
                }
                packages.push(package_name.to_owned());
            }
            Ok(packages)
        })
    }

    /// Resolves an installed package UID using API-34 flags=0 under the operation's original
    /// PackageInstaller Binder caller visibility.
    pub fn package_uid(&self, package_name: &str, user_id: i32) -> Result<i32, String> {
        self.with_snapshot("package UID query", |snapshot| {
            let user_id = u32::try_from(user_id)
                .map_err(|_| "PackageInstaller package UID query has a negative user".to_owned())?;
            let calling_uid = self.calling_uid;
            if snapshot
                .visibility()
                .map_err(|error| error.to_string())?
                .filter_app_access(package_name, calling_uid, user_id, false)
                .map_err(|error| error.to_string())?
            {
                return Ok(-1);
            }
            package_uid_from_snapshot(snapshot, package_name, user_id, true)?
                .map(|uid| {
                    i32::try_from(uid)
                        .map_err(|_| format!("Package UID {uid} exceeds Android's signed range"))
                })
                .transpose()
                .map(|uid| uid.unwrap_or(-1))
        })
    }

    /// Returns `Computer.getNameForUid`, including the `sharedName:appId` representation.
    pub fn package_name_for_uid(&self, uid: i32) -> Result<Option<String>, String> {
        self.with_snapshot("package-name-for-UID query", |snapshot| {
            // The queried UID is the original Binder caller at this API-34 call site. Keep the
            // visibility decision bound to that explicit identity; PackageInstaller has already
            // cleared the thread's ambient Binder identity before crossing this owner seam.
            let caller = snapshot
                .core_query_caller(uid)
                .map_err(|error| error.to_string())?;
            if caller.is_instant_app() {
                return Ok(None);
            }
            let uid = snapshot
                .uid_owners
                .normalize_name_query_uid(uid)
                .map_err(|error| error.to_string())?;
            let uid = u32::try_from(uid)
                .map_err(|_| "PackageInstaller name query UID is negative".to_owned())?;
            let app_id = uid % PER_USER_RANGE;
            if !snapshot
                .uid_name_visible(app_id, &caller)
                .map_err(|error| error.to_string())?
            {
                return Ok(None);
            }
            if let Some(shared_name) = snapshot.settings.shared_user_name(app_id) {
                return Ok(Some(format!("{shared_name}:{app_id}")));
            }
            let mut names = snapshot
                .settings
                .packages_in_array_map_order()
                .filter(|(_, setting)| setting.app_id() == app_id)
                .map(|(name, _)| name);
            let Some(name) = names.next() else {
                return Ok(None);
            };
            if names.next().is_some() {
                return Err(format!(
                    "Package appId {app_id} has multiple packages without a shared-user identity"
                ));
            }
            Ok(Some(name.to_owned()))
        })
    }

    /// Applies `Computer.canQueryPackage` to an installed or potential new target package.
    pub fn can_query_package(&self, uid: i32, package_name: &str) -> Result<bool, String> {
        self.with_snapshot("package visibility query", |snapshot| {
            can_query_package_snapshot(snapshot, uid, package_name, "PackageInstaller")
        })
    }

    /// Returns the installed package's manifest target SDK for the requested user.
    pub fn package_target_sdk(&self, package_name: &str, user_id: i32) -> Result<i32, String> {
        self.with_snapshot("package target-SDK query", |snapshot| {
            let user_id = u32::try_from(user_id)
                .map_err(|_| "PackageInstaller target-SDK query has a negative user".to_owned())?;
            let calling_uid = self.calling_uid;
            if package_uid_from_snapshot(snapshot, package_name, user_id, true)?.is_none()
                || snapshot
                    .visibility()
                    .map_err(|error| error.to_string())?
                    .filter_app_access(package_name, calling_uid, user_id, false)
                    .map_err(|error| error.to_string())?
            {
                return Err(format!("unknown installed package {package_name:?}"));
            }
            snapshot
                .manifests
                .as_ref()
                .ok_or_else(|| {
                    "Package manifest authority is incomplete for PackageInstaller target SDK"
                        .to_owned()
                })?
                .package(package_name)
                .map(|manifest| manifest.target_sdk_version)
                .ok_or_else(|| format!("active package {package_name:?} has no manifest"))
        })
    }

    /// Tests installer-of-record/update-owner access for GentleUpdate constraints.
    pub fn is_valid_constraint_package(
        &self,
        installer_package: &str,
        package_name: &str,
    ) -> Result<bool, String> {
        self.with_snapshot("install-constraint package query", |snapshot| {
            if snapshot.packages.package(package_name).is_none() {
                return Ok(false);
            }
            Ok(snapshot
                .settings
                .package(package_name)
                .map_or(false, |setting| {
                    setting.installer_package() == Some(installer_package)
                        || setting.update_owner_package() == Some(installer_package)
                }))
        })
    }

    /// Resolves the Role-selected HOME package to the exact activity from this Package snapshot.
    ///
    /// The caller already obtained the first `ROLE_HOME` holder for `user_id` from Role after
    /// clearing Binder identity. This method deliberately uses that package as an explicit query
    /// restriction and returns the resulting exact component, rather than consulting the stale
    /// `PackageVisibilityState` HOME cache, a preferred-activity fallback, or an independent
    /// launcher heuristic. A vanished user, removed holder, disabled HOME activity, or no
    /// matching activity remains `Ok(None)`, matching `getDefaultHomeActivity`'s no-component
    /// outcome for the selected Role package.
    pub fn session_commit_default_home_component(
        &self,
        user_id: i32,
        role_home_package: &str,
        user_is_unlocking_or_unlocked: bool,
    ) -> Result<Option<native_framework::native_intent::ComponentName>, String> {
        let user_id = u32::try_from(user_id)
            .map_err(|_| "PackageInstaller session-commit HOME user is negative".to_owned())?;
        if role_home_package.is_empty() {
            return Err("PackageInstaller session-commit Role HOME holder is empty".to_owned());
        }
        self.with_snapshot("session-commit default-HOME resolution", |snapshot| {
            let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
                "Package manifest authority is incomplete for session-commit HOME resolution"
                    .to_owned()
            })?;
            let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
                "Package AppsFilter authority is incomplete for session-commit HOME resolution"
                    .to_owned()
            })?;
            let mut intent = crate::native_package_state::component_resolver::IntentQuery {
                action: Some("android.intent.action.MAIN".to_owned()),
                package_name: Some(role_home_package.to_owned()),
                ..crate::native_package_state::component_resolver::IntentQuery::default()
            };
            intent
                .categories
                .insert("android.intent.category.HOME".to_owned());
            // `ComputerEngine.getHomeIntent()` carries both HOME and DEFAULT.  Omitting DEFAULT
            // would let Package select an activity that the API-34 home query never considered.
            intent
                .categories
                .insert("android.intent.category.DEFAULT".to_owned());
            let component = crate::native_package_state::component_resolver::ComponentResolver::new(
                &snapshot.settings,
                manifests,
                &snapshot.user_states,
                apps_filter,
            )
            .query(&crate::native_package_state::component_resolver::ComponentQuery {
                intent,
                kind: crate::native_package_state::manifest::ComponentKind::Activity,
                // `ComputerEngine.updateFlagsForComponent()` turns its no-opinion query into
                // aware-only while this User is locked and aware+unaware otherwise.  The live
                // User fact is supplied by the Package composition adapter; Package never
                // guesses this lifecycle state from its per-package user settings.
                flags: crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_AWARE
                    | if user_is_unlocking_or_unlocked {
                        crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_UNAWARE
                    } else {
                        0
                    },
                user_id,
                calling_uid: 1_000,
            })
            .into_iter()
            .next()
            .map(|component| {
                debug_assert_eq!(component.package_name.as_str(), role_home_package);
                native_framework::native_intent::ComponentName::new(component.package_name, component.class_name)
            });
            Ok(component)
        })
    }

    /// Returns the current Package-owned app-prediction broadcast target for this generation.
    ///
    /// This is API-34's `ensureSystemPackageName(getPackageFromComponentString(
    /// config_defaultAppPredictionService))` edge: the RRO-resolved component contributes only
    /// its package, and an absent, malformed, or non-factory-system package yields `None`.
    /// Package performs no resource reload and does not use the mutable visibility cache.
    pub fn session_commit_app_prediction_service_package(&self) -> Result<Option<String>, String> {
        self.with_snapshot("session-commit app-prediction target", |snapshot| {
            Ok(snapshot
                .configured_known_packages
                .as_ref()
                .ok_or_else(|| "Package configured identities are incomplete".to_owned())?
                .names(PackageKnownPackage::AppPredictor)?
                .first()
                .cloned())
        })
    }
}

#[cfg(target_os = "android")]
fn package_installer_snapshot_ready(snapshot: &PackageSnapshot) -> Result<(), String> {
    if snapshot.generation == 0 {
        return Err("PackageInstaller Package snapshot generation is zero".to_owned());
    }
    if !snapshot.user_states.contains_user(0) {
        return Err("PackageInstaller Package snapshot omits system user 0".to_owned());
    }
    if snapshot.manifests.is_none() {
        return Err("Package manifest authority is incomplete for PackageInstaller".to_owned());
    }
    if snapshot.apps_filter.is_none() {
        return Err("Package AppsFilter authority is incomplete for PackageInstaller".to_owned());
    }
    if snapshot.required_verifier_packages.is_none() {
        return Err("Package required-verifier authority is incomplete".to_owned());
    }
    Ok(())
}

#[cfg(target_os = "android")]
fn package_installer_package_lite(
    setting: &crate::native_package_state::settings::PackageSettingRecord,
    manifest: &PackageManifest,
) -> Result<PackageParsingPackageLite, String> {
    if manifest.split_code_paths.len() != manifest.split_revision_codes.len()
        || manifest.split_code_paths.len() != manifest.split_dependency_declarations.len()
        || manifest.split_code_paths.len() != manifest.required_split_types.len()
        || manifest.split_code_paths.len() != manifest.split_types.len()
    {
        return Err(format!(
            "PackageInstaller validation manifest {:?} has incomplete split facts",
            manifest.package_name
        ));
    }
    let base_source_name = manifest.base_apk_path.to_str().ok_or_else(|| {
        format!(
            "PackageInstaller validation base APK path for {:?} is not UTF-8",
            manifest.package_name
        )
    })?;
    let mut splits = Vec::with_capacity(manifest.split_code_paths.len());
    for (split_name, source_path) in &manifest.split_code_paths {
        let source_name = source_path.to_str().ok_or_else(|| {
            format!(
                "PackageInstaller validation split {split_name:?} path for {:?} is not UTF-8",
                manifest.package_name
            )
        })?;
        let dependency = manifest
            .split_dependency(split_name)
            .ok_or_else(|| {
                format!(
                    "PackageInstaller validation split {split_name:?} has no dependency declaration"
                )
            })?;
        splits.push(PackageParsingPackageLiteSplit {
            source_name: source_name.to_owned(),
            split_name: split_name.to_owned(),
            uses_split_name: dependency.uses_split_name.clone(),
            config_for_split: dependency.config_for_split.clone(),
            required_split_types: manifest
                .required_split_types
                .get(split_name)
                .ok_or_else(|| {
                    format!(
                        "PackageInstaller validation split {split_name:?} has no required types"
                    )
                })?
                .clone(),
            split_types: manifest
                .split_types
                .get(split_name)
                .ok_or_else(|| {
                    format!(
                        "PackageInstaller validation split {split_name:?} has no provided types"
                    )
                })?
                .clone(),
            revision_code: *manifest
                .split_revision_codes
                .get(split_name)
                .ok_or_else(|| {
                    format!("PackageInstaller validation split {split_name:?} has no revision code")
                })?,
            is_feature_split: dependency.is_feature_split,
        });
    }
    Ok(PackageParsingPackageLite {
        source_name: setting.code_path().to_owned(),
        base_source_name: base_source_name.to_owned(),
        package_name: manifest.package_name.clone(),
        version_code_major: (manifest.version_code >> 32) as i32,
        version_code: manifest.version_code as i32,
        target_sdk_version: manifest.target_sdk_version,
        base_revision_code: manifest.base_revision_code,
        install_location: manifest.install_location,
        base_required_split_types: manifest.base_required_split_types.clone(),
        splits,
        isolated_splits: manifest.isolated_split_loading,
        split_required: manifest.split_required,
        core_app: manifest.core_app,
        debuggable: manifest.debuggable,
        profileable_by_shell: manifest.profileable_from_shell,
        multi_arch: manifest.multi_arch,
        use_32bit_abi: manifest.use_32bit_abi,
        extract_native_libs: manifest.extract_native_libs,
        use_embedded_dex: manifest.use_embedded_dex,
        is_sdk_library: manifest.sdk_library_name.is_some(),
        is_static_shared_library: manifest.static_shared_library,
    })
}

#[cfg(target_os = "android")]
fn package_installer_signing_details(
    setting: &crate::native_package_state::settings::PackageSettingRecord,
) -> Result<PackageParsingSigningDetails, String> {
    if setting.past_signing_certificates().len() != setting.past_signing_certificate_flags().len() {
        return Err(format!(
            "PackageInstaller validation signing lineage for {:?} has {} certificates but {} capability values",
            setting.name(),
            setting.past_signing_certificates().len(),
            setting.past_signing_certificate_flags().len()
        ));
    }
    let mut current_signers = Vec::with_capacity(setting.current_signing_certificates().len());
    for (index, certificate_der) in setting
        .current_signing_certificates()
        .iter()
        .cloned()
        .enumerate()
    {
        let certificate = openssl::x509::X509::from_der(&certificate_der).map_err(|error| {
            format!(
                "PackageInstaller validation current signer #{} for {:?} is not X.509 DER: {error}",
                index + 1,
                setting.name()
            )
        })?;
        let public_key_der = certificate
            .public_key()
            .and_then(|key| key.public_key_to_der())
            .map_err(|error| {
                format!(
                    "PackageInstaller validation current signer #{} for {:?} has no encodable public key: {error}",
                    index + 1,
                    setting.name()
                )
            })?;
        // packages.xml persists Signature's leaf bytes but not mCertificateChain. After recovery,
        // Signature.getChainSignatures() therefore returns exactly this one-element chain.
        current_signers.push(PackageParsingCurrentSigner {
            certificate_chain_der: vec![certificate_der.as_ref().clone().into_boxed_slice()],
            public_key_der: public_key_der.into_boxed_slice(),
        });
    }
    let past_signing_certificates = setting
        .past_signing_certificates()
        .iter()
        .cloned()
        .zip(setting.past_signing_certificate_flags().iter().copied())
        .map(
            |(certificate_der, capabilities)| PackageParsingPastSigningCertificate {
                certificate_der: certificate_der.as_ref().clone().into_boxed_slice(),
                capabilities,
            },
        )
        .collect();
    Ok(PackageParsingSigningDetails {
        scheme: PackageParsingSignatureSchemeVersion::from_raw(setting.signing_scheme_version()),
        current_signers,
        past_signing_certificates,
    })
}

#[cfg(target_os = "android")]
fn package_installer_calling_uid() -> Result<i32, String> {
    let calling_uid = i32::try_from(ThreadState::get_calling_uid()).map_err(|_| {
        "PackageInstaller Binder caller UID exceeds Android's signed range".to_owned()
    })?;
    let transaction_uid = calling_work_source_uid();
    if transaction_uid != UNSET_WORK_SOURCE_UID && transaction_uid != calling_uid {
        // Work-source state is used only to detect that the original transaction identity was
        // cleared; it is attribution and must never be substituted as authorization identity.
        // These queries need an explicit caller field in PackageInstaller's private snapshot
        // contract before they can proceed safely across such a scope.
        return Err(format!(
            "PackageInstaller cleared Binder identity from UID {transaction_uid} to UID {calling_uid} before a caller-filtered Package query; explicit caller propagation is required"
        ));
    }
    Ok(calling_uid)
}

/// Current Package facts used while building one API-34 integrity-verification request batch.
///
/// The values are copied from one live PMS snapshot under one read lock.  They deliberately do
/// not retain the snapshot itself: callers can associate an in-flight verification with the
/// generation that supplied its pre-installed facts without creating a second Package cache.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageIntegrityCurrentPackageFacts {
    generation: u64,
    preinstalled: BTreeMap<String, bool>,
}

impl PackageIntegrityCurrentPackageFacts {
    /// Live Package snapshot generation from which every fact in this value was read.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether Package's active current snapshot identifies this package as a system app.
    pub fn is_preinstalled(&self, package_name: &str) -> Result<bool, String> {
        self.preinstalled.get(package_name).copied().ok_or_else(|| {
            format!("Package integrity facts do not cover requested package {package_name:?}")
        })
    }
}

/// Complete Package-owned input for one process-storage fact publication.
///
/// This value is assembled under one Package snapshot read lock. It contains no Storage type,
/// readiness state, cache, or owner callback: Integration mechanically copies each UID and
/// package row into Storage's matching immutable input and retains `generation` for revalidation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageProcessStorageProjection {
    generation: u64,
    uids: BTreeMap<u32, PackageUidProcessStorageFacts>,
}

impl PackageProcessStorageProjection {
    /// Nonzero Package snapshot generation shared by every row in this projection.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Full Android-UID groups in stable numeric order.
    ///
    /// Multiple package rows under one value are the authoritative shared-UID membership for
    /// that user. Consumers must not regroup packages by appId or package-name heuristics.
    pub fn uids(&self) -> impl Iterator<Item = &PackageUidProcessStorageFacts> {
        self.uids.values()
    }
}

/// All active Package settings which share one full Android UID for one user.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageUidProcessStorageFacts {
    uid: u32,
    packages: BTreeMap<String, PackageProcessStorageFacts>,
}

impl PackageUidProcessStorageFacts {
    /// Exact `UserHandle.getUid(userId, appId)` result.
    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// Complete package membership for this UID in stable package-name order.
    pub fn packages(&self) -> impl Iterator<Item = &PackageProcessStorageFacts> {
        self.packages.values()
    }
}

/// Package/Settings/manifest/user-state facts for one package and one Android user.
///
/// Uninstalled rows are retained with `installed == false`; absence is not overloaded to mean an
/// uninstalled user package. Nullable internal-volume identity and a zero legacy CE inode are
/// likewise transported exactly rather than normalized by the consumer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageProcessStorageFacts {
    package_name: String,
    uid: u32,
    installed: bool,
    instant_app: bool,
    signed_with_platform_key: bool,
    no_app_data_storage: bool,
    volume_uuid: Option<String>,
    ce_data_inode: u64,
}

impl PackageProcessStorageFacts {
    /// Exact active Package setting name, also used as the enclosing UID map key.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Full Android UID for this package/user row.
    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// Exact per-user `PackageUserState.installed` value.
    pub fn installed(&self) -> bool {
        self.installed
    }

    /// Exact per-user `PackageUserState.instantApp` value.
    pub fn instant_app(&self) -> bool {
        self.instant_app
    }

    /// API-34 scan result for an exact current-signer match with the platform package.
    pub fn signed_with_platform_key(&self) -> bool {
        self.signed_with_platform_key
    }

    /// Exact parsed `PROPERTY_NO_APP_DATA_STORAGE` manifest result.
    pub fn no_app_data_storage(&self) -> bool {
        self.no_app_data_storage
    }

    /// Exact nullable `PackageSetting.volumeUuid`; `None` denotes internal private storage.
    pub fn volume_uuid(&self) -> Option<&str> {
        self.volume_uuid.as_deref()
    }

    /// Persisted per-user `PackageUserState.ceDataInode`, including zero for unknown.
    pub fn ce_data_inode(&self) -> u64 {
        self.ce_data_inode
    }
}

/// Narrow live Package snapshot source retained by the process-storage composition edge.
///
/// It owns no snapshot copy. Every call reads the current Package authority, and a consumer can
/// reject work derived from an earlier result by revalidating its nonzero generation immediately
/// before publication or use.
#[derive(Clone)]
pub struct PackageProcessStorageFactsSource {
    snapshot_authority: PackageSnapshotAuthority,
}

impl PackageProcessStorageFactsSource {
    /// Returns the complete immutable projection from exactly one current Package generation.
    pub fn snapshot(&self) -> Result<PackageProcessStorageProjection, String> {
        self.snapshot_authority.process_storage_facts()
    }

    /// Revalidates a previously returned generation against the current Package snapshot.
    pub fn generation_is_current(&self, generation: u64) -> Result<bool, String> {
        self.snapshot_authority
            .process_storage_generation_is_current(generation)
    }
}

/// One PackageHandler install generation built under Package's real install/mutation locks.
///
/// `working` is never visible until [`Self::publish`] replaces the live snapshot. Dropping this
/// value before publication discards every in-memory Package mutation; filesystem rollback stays
/// with the install commit capability which performed the corresponding stage moves.
#[cfg(target_os = "android")]
pub struct PackageInstallSnapshotTransaction<'a> {
    package_property: Arc<package_property::PackageProperty>,
    live: std::sync::RwLockWriteGuard<'a, PackageSnapshot>,
    working: PackageSnapshot,
    generation: u64,
    // Metadata and runtime are intentionally separate only to bridge Permission's GID
    // projection.  These guards prevent a caller from treating the intermediate candidate as a
    // second general-purpose mutable Package snapshot.
    metadata_batch_identity: Option<Vec<(String, u32, PathBuf)>>,
    metadata_user_id: Option<u32>,
    runtime_attempted: bool,
    runtime_finalized: bool,
    filesystem_commit_attempted: bool,
    filesystem_committed: bool,
    published: bool,
}

/// Immutable live Package facts required only to prepare a replacing DomainVerification install
/// transition.
///
/// This is deliberately narrower than a Package snapshot.  It is valid only while the enclosing
/// [`PackageInstallSnapshotTransaction`] retains its live pre-install generation, and gives the
/// Domain participant no Package registry, mutable Settings handle, or visibility query.
#[cfg(target_os = "android")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageInstallPreviousPackageFacts {
    version_code: i64,
    target_sdk_version: i32,
}

/// Package-owned before/after facts frozen for one ordinary install before live publication.
#[cfg(target_os = "android")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallPostCommitTransitionFacts {
    /// Candidate Package generation that must be live before these facts are consumed.
    pub package_generation: u64,
    /// Whether the committed version is lower than the replaced live version.
    pub downgrade: bool,
    /// Existing installer retained by the pre-install PackageSetting.
    pub previous_installer_package: Option<String>,
    /// Ordinary users seeing the package for the first time.
    pub first_users: Vec<u32>,
    /// Instant-app users seeing the package for the first time.
    pub first_instant_users: Vec<u32>,
    /// Existing ordinary users receiving update broadcasts.
    pub update_users: Vec<u32>,
    /// Existing instant-app users receiving update broadcasts.
    pub update_instant_users: Vec<u32>,
    /// Exact post-install users for a static shared library.
    pub static_shared_library_users: Vec<u32>,
    /// Current-generation AppsFilter allow-list for first ordinary users.
    pub first_user_broadcast_allow_list: Option<BTreeMap<u32, Vec<u32>>>,
    /// Current-generation AppsFilter allow-list for update ordinary users.
    pub update_user_broadcast_allow_list: Option<BTreeMap<u32, Vec<u32>>>,
    /// Pre-install AppsFilter allow-list retained for PACKAGE_REPLACED.
    pub replacement_broadcast_allow_list: Option<BTreeMap<u32, Vec<u32>>>,
    /// Whether the installed manifest is a static shared-library package.
    pub static_shared_library: bool,
    /// Whether prepare identified this as replacement of a built-in system package.
    pub install_system: bool,
    /// Whether the pre-install installed-user array was empty.
    pub all_new_users: bool,
    /// Boot-stable required installer package.
    pub required_installer_package: Option<String>,
    /// Boot-stable PermissionController package.
    pub permission_controller_package: Option<String>,
    /// Boot-stable required verifier packages in Package resolution order.
    pub required_verifier_packages: Vec<String>,
    /// Whether Automotive/Leanback/Watch feature suppression permits privacy notifications.
    pub privacy_safety_label_device_eligible: bool,
}

#[cfg(target_os = "android")]
impl PackageInstallPreviousPackageFacts {
    /// Long version code from the live pre-install Package generation.
    pub fn version_code(&self) -> i64 {
        self.version_code
    }

    /// Parsed target SDK from the live pre-install Package generation.
    pub fn target_sdk_version(&self) -> i32 {
        self.target_sdk_version
    }
}

#[cfg(target_os = "android")]
fn reconciled_install_batch_identity(
    batch: &ReconciledInstallBatch,
) -> Vec<(String, u32, PathBuf)> {
    batch
        .installs()
        .iter()
        .map(|install| {
            (
                install.package_name().to_owned(),
                install.app_id(),
                install.final_code_path().to_path_buf(),
            )
        })
        .collect()
}

/// PackageManager's existing `PackageHandler` executor exposed only to Package-owned production
/// adapters. Install transactions and the legacy-OBB migration use the same PMS queue; neither
/// path creates a replacement Handler or thread.
#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct PackageInstallHandlerExecutor {
    handler: Handler,
    executor: HandlerExecutor,
}

const USER_ALL: i32 = -1;
const USER_NULL: i32 = -10_000;

struct PackageProtectedPackagesState {
    device_owner_user_id: i32,
    device_owner_package: Option<String>,
    profile_owner_packages: BTreeMap<i32, String>,
    owner_protected_packages: BTreeMap<i32, BTreeSet<String>>,
}

impl Default for PackageProtectedPackagesState {
    fn default() -> Self {
        Self {
            device_owner_user_id: USER_NULL,
            device_owner_package: None,
            profile_owner_packages: BTreeMap::new(),
            owner_protected_packages: BTreeMap::new(),
        }
    }
}

/// Package's API-34 `ProtectedPackages` authority. DevicePolicy owns policy records, but AOSP
/// synchronously projects the package-name sets into this Package-owned object; uninstall reads
/// this mirror directly and does not call DPMS or carry a cross-owner generation receipt.
#[derive(Clone)]
pub struct PackageUninstallProtectedPackagesConsumer {
    state: Arc<Mutex<PackageProtectedPackagesState>>,
    device_provisioning_package: Arc<str>,
}

impl PackageUninstallProtectedPackagesConsumer {
    /// Original ProtectedPackages uses the same predicate and state for component settings
    /// and data protection. Share the existing PMS/DPMS mirror, not a new policy snapshot.
    pub fn is_package_state_protected(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<bool, String> {
        self.is_package_data_protected(user_id, package_name)
    }

    /// `ProtectedPackages` exists from PMS construction, before DPMS starts.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.state
            .lock()
            .map(|_| ())
            .map_err(|_| "Package ProtectedPackages lock poisoned".to_owned())
    }

    /// Exact synchronized `ProtectedPackages.isPackageDataProtected` decision.
    pub fn is_package_data_protected(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<bool, String> {
        let state = self
            .state
            .lock()
            .map_err(|_| "Package ProtectedPackages lock poisoned".to_owned())?;
        let owner_package = state.device_owner_user_id == user_id
            && state.device_owner_package.as_deref() == Some(package_name)
            || state
                .profile_owner_packages
                .get(&user_id)
                .map(String::as_str)
                == Some(package_name);
        let protected_for_user = state
            .owner_protected_packages
            .get(&user_id)
            .or_else(|| state.owner_protected_packages.get(&USER_ALL))
            .map(|packages| packages.contains(package_name))
            .unwrap_or(false);
        Ok(owner_package
            || package_name == self.device_provisioning_package.as_ref()
            || protected_for_user)
    }
}

/// Process-local PackageManagerInternal endpoint used only by DPMS's owner projections.
#[derive(Clone)]
pub struct PackageDevicePolicyMirror {
    state: Arc<Mutex<PackageProtectedPackagesState>>,
}

impl PackageDevicePolicyMirror {
    /// Replaces PackageManager's synchronous device-owner/profile-owner package mirror with the
    /// complete snapshot emitted by `Owners.notifyChangeLocked`.
    pub fn set_device_and_profile_owner_packages(
        &self,
        device_owner: Option<(i32, String)>,
        profile_owners: BTreeMap<i32, String>,
    ) -> Result<(), String> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Package ProtectedPackages lock poisoned".to_owned())?;
        match device_owner {
            Some((user_id, package_name)) => {
                state.device_owner_user_id = user_id;
                state.device_owner_package = Some(package_name);
            }
            None => {
                state.device_owner_user_id = USER_NULL;
                state.device_owner_package = None;
            }
        }
        state.profile_owner_packages = profile_owners;
        Ok(())
    }

    /// Replaces or clears the per-user list emitted by DPMS's
    /// `pushUserControlDisabledPackagesLocked`, preserving the `USER_ALL` key when supplied.
    pub fn set_owner_protected_packages(
        &self,
        user_id: i32,
        package_names: Option<&[String]>,
    ) -> Result<(), String> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Package ProtectedPackages lock poisoned".to_owned())?;
        match package_names {
            Some(package_names) => {
                state
                    .owner_protected_packages
                    .insert(user_id, package_names.iter().cloned().collect());
            }
            None => {
                state.owner_protected_packages.remove(&user_id);
            }
        }
        Ok(())
    }
}

/// Exact Package owner objects required for the first API-34 uninstall check. The handoff cannot
/// carry Package registry state or create another Handler.
pub struct PackageUninstallProtectedPackagesHandoff {
    consumer: PackageUninstallProtectedPackagesConsumer,
    package_handler: PackageInstallHandlerExecutor,
}

impl PackageUninstallProtectedPackagesHandoff {
    /// Consumes the handoff and transfers the protected-package consumer together with
    /// Package's existing `PackageHandler` executor to the uninstall adapter.
    pub fn into_parts(
        self,
    ) -> (
        PackageUninstallProtectedPackagesConsumer,
        PackageInstallHandlerExecutor,
    ) {
        (self.consumer, self.package_handler)
    }
}

#[cfg(target_os = "android")]
impl PackageInstallHandlerExecutor {
    /// Posts one install transaction to Package's existing serialized `PackageHandler`.
    pub fn execute(&self, task: impl FnOnce() + Send + 'static) -> Result<(), String> {
        self.executor
            .execute(task)
            .map_err(|error| format!("PackageHandler rejected install work: {error}"))
    }

    /// PackageManagerService.mHandler.post for a Runnable whose original unchecked exception
    /// must escape on that same Looper thread. The caller may ignore a queue-closed send result,
    /// as Java Handler.post returns false rather than throwing when its Looper has exited.
    pub fn post_fallible(
        &self,
        task: impl FnOnce() -> Result<(), native_framework::native_handler_runtime::CallbackFailure> + Send + 'static,
    ) -> Result<(), String> {
        self.executor
            .execute_fallible(task)
            .map_err(|error| format!("PackageHandler did not enqueue Runnable: {error}"))
    }

    /// Runs one Package-owned synchronous operation on the existing `PackageHandler`.
    ///
    /// The direct path preserves re-entrant PMS calls already running on that Handler. Other
    /// callers wait only for the accepted Handler task; this helper creates no queue, thread,
    /// timeout, or replacement executor. Callers must not hold a foreign owner lock while
    /// waiting, because the task may make the same mature Binder call that AOSP makes from its
    /// corresponding lifecycle path.
    fn execute_sync<R>(
        &self,
        task: impl FnOnce() -> Result<R, String> + Send + 'static,
    ) -> Result<R, String>
    where
        R: Send + 'static,
    {
        if self.handler.is_current_thread() {
            return task();
        }
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        self.executor
            .execute(move || {
                let _ = sender.send(task());
            })
            .map_err(|error| format!("PackageHandler rejected synchronous work: {error}"))?;
        receiver
            .recv()
            .map_err(|_| "PackageHandler exited before completing synchronous work".to_owned())?
    }

    /// Whether the caller is already running on this exact PackageHandler queue.
    ///
    /// Package's install effects use this to reject an attempted post-install dispatch from a
    /// transaction completion that escaped the API-34 PackageHandler. It does not create or
    /// expose a second queue.
    pub fn is_current_thread(&self) -> bool {
        self.handler.is_current_thread()
    }

    /// Binds one owner-specific typed payload to this exact PMS `PackageHandler` identity.
    ///
    /// This does not create another Handler, Looper, or queue.  It is used by Package's own
    /// verification state so API-34 timeout delivery and cancellation share the existing
    /// `PackageHandler` with install and post-install work.
    pub fn typed<E>(&self, dispatcher: Arc<dyn TypedEventDispatcher<E>>) -> TypedHandler<E>
    where
        E: Send + 'static,
    {
        self.handler.typed(dispatcher)
    }
}

/// The one StorageManager volume event that requires PackageManagerInternal's legacy-OBB call.
///
/// Storage constructs this only from the API-34 `TYPE_EMULATED`/`STATE_MOUNTED` branch after it
/// has read its immutable `persist.sys.vold_app_data_isolation_enabled` fact. There is no
/// constructor for a not-required migration: modern launches, a non-system user, or disabled
/// app-data isolation stay on Storage's ordinary FUSE lifecycle and must not manufacture an
/// empty Package completion.
#[cfg(target_os = "android")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageLegacyObbMigrationRequest {
    storage_vold_connection_generation: u64,
}

#[cfg(target_os = "android")]
impl PackageLegacyObbMigrationRequest {
    /// Validates the exact AOSP trigger before it crosses from Storage to Package.
    ///
    /// `storage_vold_connection_generation` is Storage's live IVold generation captured from the
    /// same VolumeInfo replay. The returned request is intentionally unusable after that
    /// connection changes; Storage revalidates it again immediately before its own FUSE update.
    pub fn from_mounted_emulated_volume(
        storage_vold_connection_generation: u64,
        mount_user_id: u32,
        device_initial_sdk_int: i32,
        vold_app_data_isolation_enabled: bool,
    ) -> Result<Self, String> {
        if storage_vold_connection_generation == 0 {
            return Err(
                "legacy OBB migration requires a nonzero Storage vold generation".to_owned(),
            );
        }
        if mount_user_id != 0 {
            return Err(format!(
                "legacy OBB migration is only valid for mounted system user 0, got {mount_user_id}"
            ));
        }
        // `Build.VERSION.DEVICE_INITIAL_SDK_INT < VERSION_CODES.Q` is the exact API-34 branch;
        // Java's SystemProperties.getInt default of zero intentionally remains pre-Q here.
        if device_initial_sdk_int >= 29 {
            return Err(format!(
                "legacy OBB migration is not required for device initial SDK {device_initial_sdk_int}"
            ));
        }
        if !vold_app_data_isolation_enabled {
            return Err(
                "legacy OBB migration requires Storage vold app-data isolation to be enabled"
                    .to_owned(),
            );
        }
        Ok(Self {
            storage_vold_connection_generation,
        })
    }

    /// Storage's exact IVold connection generation for this mounted-volume event.
    pub fn storage_vold_connection_generation(&self) -> u64 {
        self.storage_vold_connection_generation
    }
}

/// A Package-owned proof that installd accepted `migrateLegacyObbData` for one Storage IVold
/// generation. It is deliberately not a FUSE-mounted-user fact, a replay result, or a vold
/// acknowledgement; only Storage may produce those values.
#[cfg(target_os = "android")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageLegacyObbMigrationCompletion {
    storage_vold_connection_generation: u64,
    package_migration_generation: u64,
}

#[cfg(target_os = "android")]
impl PackageLegacyObbMigrationCompletion {
    /// The Storage IVold generation captured with the triggering mount event.
    pub fn storage_vold_connection_generation(&self) -> u64 {
        self.storage_vold_connection_generation
    }

    /// Monotonic Package-local completion generation. Zero is never a valid proof.
    pub fn package_migration_generation(&self) -> u64 {
        self.package_migration_generation
    }
}

#[cfg(target_os = "android")]
struct PackageLegacyObbMigrationState {
    next_completion_generation: u64,
    completed_generation: Option<u64>,
}

/// PackageManagerInternal's one process-lifetime migration state.
///
/// The durable migration marker remains installd's existing filesystem authority. This state
/// only prevents a second successful Binder invocation in the same Package process; after a
/// system_server restart it begins empty and calls installd again, whose API-34 operation is an
/// idempotent fast no-op when the durable migration has already completed.
#[cfg(target_os = "android")]
struct PackageLegacyObbMigrationRuntime {
    app_data: PackageDataOwner,
    state: Mutex<PackageLegacyObbMigrationState>,
}

#[cfg(target_os = "android")]
impl PackageLegacyObbMigrationRuntime {
    fn new() -> Self {
        Self {
            app_data: PackageDataOwner::native(),
            state: Mutex::new(PackageLegacyObbMigrationState {
                next_completion_generation: 0,
                completed_generation: None,
            }),
        }
    }

    /// Executes only on PackageHandler. No Package monitor or runtime-state mutex is held over
    /// the synchronous installd Binder call.
    fn migrate(
        &self,
        request: PackageLegacyObbMigrationRequest,
    ) -> Result<PackageLegacyObbMigrationCompletion, String> {
        let completed_generation = {
            let state = self
                .state
                .lock()
                .map_err(|_| "Package legacy OBB migration state lock poisoned".to_owned())?;
            state.completed_generation
        };
        if let Some(package_migration_generation) = completed_generation {
            return Ok(PackageLegacyObbMigrationCompletion {
                storage_vold_connection_generation: request.storage_vold_connection_generation,
                package_migration_generation,
            });
        }

        self.app_data
            .migrate_legacy_obb_data()
            .map_err(|error| format!("Package legacy OBB migration failed: {error}"))?;

        let package_migration_generation = {
            let mut state = self
                .state
                .lock()
                .map_err(|_| "Package legacy OBB migration state lock poisoned".to_owned())?;
            if let Some(completed_generation) = state.completed_generation {
                completed_generation
            } else {
                let next = state
                    .next_completion_generation
                    .checked_add(1)
                    .ok_or_else(|| {
                        "Package legacy OBB migration generation exhausted".to_owned()
                    })?;
                state.next_completion_generation = next;
                state.completed_generation = Some(next);
                next
            }
        };
        Ok(PackageLegacyObbMigrationCompletion {
            storage_vold_connection_generation: request.storage_vold_connection_generation,
            package_migration_generation,
        })
    }

    fn completion_is_current(
        &self,
        completion: &PackageLegacyObbMigrationCompletion,
    ) -> Result<bool, String> {
        if completion.storage_vold_connection_generation == 0
            || completion.package_migration_generation == 0
        {
            return Ok(false);
        }
        let state = self
            .state
            .lock()
            .map_err(|_| "Package legacy OBB migration state lock poisoned".to_owned())?;
        Ok(state.completed_generation == Some(completion.package_migration_generation))
    }
}

/// Storage's sole live PackageManagerInternal migration source.
///
/// Integration obtains this endpoint once while Package remains unpublished and retains it in
/// Storage's actual VolumeInfo lifecycle. `migrate_legacy_obb_data` posts to the existing PMS
/// `PackageHandler`, waits without a Storage/AMS/Package lock, and returns only after the real
/// installd call succeeded. It never calls a Storage sink, fabricates a vold replay, schedules a
/// timeout, or creates a worker thread.
#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct PackageLegacyObbMigrationSource {
    package_handler: PackageInstallHandlerExecutor,
    runtime: Arc<PackageLegacyObbMigrationRuntime>,
}

#[cfg(target_os = "android")]
impl PackageLegacyObbMigrationSource {
    /// Performs API-34's `PackageManagerInternal.migrateLegacyObbData()` call on PackageHandler.
    /// A failure produces no completion proof and leaves a future genuine mounted-volume event
    /// free to retry the durable installd operation.
    pub fn migrate_legacy_obb_data(
        &self,
        request: PackageLegacyObbMigrationRequest,
    ) -> Result<PackageLegacyObbMigrationCompletion, String> {
        let runtime = Arc::clone(&self.runtime);
        self.package_handler
            .execute_sync(move || runtime.migrate(request))
    }

    /// Revalidates Package's process-local success proof. This intentionally cannot validate a
    /// foreign IVold connection: immediately before Storage adds a FUSE-mounted user or calls
    /// `complete_vold_replay`, it must compare the completion's connection generation with its
    /// own current connection generation as well.
    pub fn completion_is_current(
        &self,
        completion: &PackageLegacyObbMigrationCompletion,
    ) -> Result<bool, String> {
        self.runtime.completion_is_current(completion)
    }
}

/// One-time Package-owned input for API-34 `VerifyingSession` / `PackageHandler` state.
///
/// It exposes only the one live snapshot authority and the one existing PackageHandler.  The
/// Package install-effects crate consumes it while constructing the verification authority; it
/// cannot use it to retain PackageInstaller sessions, create a second verification map, or make
/// Package state observable to Integration.
#[cfg(target_os = "android")]
pub struct PackageIntegrityVerificationHandoff {
    snapshot_authority: PackageSnapshotAuthority,
    package_handler: PackageInstallHandlerExecutor,
}

#[cfg(target_os = "android")]
impl PackageIntegrityVerificationHandoff {
    /// Returns the same live Package snapshot authority used by the matching install handoff.
    pub fn snapshot_authority(&self) -> PackageSnapshotAuthority {
        self.snapshot_authority.clone()
    }

    /// Returns the existing PMS `PackageHandler` used for verification completion and timeout.
    pub fn package_handler(&self) -> PackageInstallHandlerExecutor {
        self.package_handler.clone()
    }
}

/// One-time Package-owned construction input for the real PackageInstaller session authority.
///
/// Every handle below refers to the one `PackageManagerService` instance created during boot:
/// `snapshot_authority` retains that instance's `mInstallLock` and `mLock` ordering, and
/// `package_handler` is its existing `PackageHandler`.  This handoff is released once; its
/// accessors only return reference handles and never copy a `PackageSnapshot`, session graph,
/// observer registry, or thread.
///
/// This is deliberately not a ready or executable install authority.  The Package install-effects
/// owner must combine it with the real Permission, DomainVerification, Storage, Backup, D03, and
/// staged/APEX participants before it implements `PackageInstallSessionAuthority`; absent
/// participants must continue to reject before mutation.
#[cfg(target_os = "android")]
pub struct PackageInstallSessionAuthorityHandoff {
    snapshot_authority: PackageSnapshotAuthority,
    abi_environment: Arc<PackageAbiEnvironment>,
    package_handler: PackageInstallHandlerExecutor,
    integrity_verification_handoff_taken: Arc<AtomicBool>,
    no_kill_observer_registrar: Arc<dyn PackageInstallNoKillObserverRegistrar>,
    pending_kill_observer_registrar: Arc<dyn PackageInstallPendingKillObserverRegistrar>,
    package_callbacks: Arc<dyn PackageInstallPackageCallbacks>,
}

#[cfg(target_os = "android")]
impl PackageInstallSessionAuthorityHandoff {
    /// Returns the same Package snapshot authority and private install/mutation lock path.
    pub fn snapshot_authority(&self) -> PackageSnapshotAuthority {
        self.snapshot_authority.clone()
    }

    /// Returns the ABI environment built once from this Package boot's runtime ABI facts.
    pub fn abi_environment(&self) -> Arc<PackageAbiEnvironment> {
        Arc::clone(&self.abi_environment)
    }

    /// Returns the existing PMS `PackageHandler` executor for install and POST_INSTALL work.
    pub fn package_handler(&self) -> PackageInstallHandlerExecutor {
        self.package_handler.clone()
    }

    /// Moves the unique Package-owned input for one `VerifyingSession` authority.
    ///
    /// Integration must take this before it consumes the enclosing install handoff for the
    /// Package install authority, then bind the resulting verification authority to both the
    /// PackageInstaller verification slot and Package's effects decorator.  A second authority
    /// would allocate a competing pending-verification ID namespace, so it is rejected.
    pub fn take_integrity_verification_handoff(
        &self,
    ) -> Result<PackageIntegrityVerificationHandoff, String> {
        self.integrity_verification_handoff_taken
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| "Package integrity-verification handoff was already taken".to_owned())?;
        Ok(PackageIntegrityVerificationHandoff {
            snapshot_authority: self.snapshot_authority.clone(),
            package_handler: self.package_handler.clone(),
        })
    }

    /// Returns Package's sole no-kill observer registrar for replacement post-install handling.
    pub fn no_kill_observer_registrar(&self) -> Arc<dyn PackageInstallNoKillObserverRegistrar> {
        Arc::clone(&self.no_kill_observer_registrar)
    }

    /// Returns Package's independent `mPendingKillInstallObservers` authority.
    pub fn pending_kill_observer_registrar(
        &self,
    ) -> Arc<dyn PackageInstallPendingKillObserverRegistrar> {
        Arc::clone(&self.pending_kill_observer_registrar)
    }

    /// Returns the same PackageList callback endpoint that D03 must attach before dispatch.
    pub fn package_callbacks(&self) -> Arc<dyn PackageInstallPackageCallbacks> {
        Arc::clone(&self.package_callbacks)
    }
}

#[cfg(target_os = "android")]
impl PackageInstallSnapshotTransaction<'_> {
    /// Generation number reserved for this unpublished Package transaction.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Candidate package settings after applying the current install batch.
    pub fn settings(&self) -> &PackageSettingsRegistry {
        &self.working.settings
    }

    /// Candidate active manifests, or an error when boot did not attach that authority.
    pub fn active_manifests(&self) -> Result<&PackageManifestRegistry, String> {
        self.working
            .manifests
            .as_ref()
            .ok_or_else(|| "Package install manifest authority is incomplete".to_owned())
    }

    /// Candidate disabled-system manifests used when reconciling system package updates.
    pub fn disabled_system_manifests(&self) -> Result<&PackageManifestRegistry, String> {
        self.working
            .disabled_system_manifests
            .as_ref()
            .ok_or_else(|| {
                "Package install disabled-system manifest authority is incomplete".to_owned()
            })
    }

    /// Candidate per-user package state for `user_id`.
    pub fn user_state(&self, user_id: u32) -> Result<&PackageUserStateRegistry, String> {
        self.working
            .user_states
            .registry(user_id)
            .ok_or_else(|| format!("Package install references unknown user {user_id}"))
    }

    /// Candidate shared-library registry after applying the current install batch.
    pub fn shared_libraries(&self) -> Result<&SharedLibraryRegistry, String> {
        self.working
            .shared_libraries
            .as_ref()
            .ok_or_else(|| "Package install shared-library authority is incomplete".to_owned())
    }

    /// Framework feature registry shared by every install in this Package generation.
    pub fn features(&self) -> &FeatureRegistry {
        &self.working.features
    }

    /// Candidate packages.list registry after applying the current install batch.
    pub fn packages(&self) -> &PackageRegistry {
        &self.working.packages
    }

    /// Permission-owned raw facts for one package/user from the live pre-install generation.
    pub fn previous_permission_raw_snapshot(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<PackagePermissionRawSnapshot, String> {
        let target = package_permission_snapshot(&self.live, package_name, user_id, true)?;
        package_permission_raw_snapshot(&self.live, user_id, target)
    }

    /// Pre-install Package facts for a replacement whose old package is not installed for this
    /// particular user.  Permission still needs the old global identity/signing/manifest facts
    /// while it reconciles the full `USER_ALL` candidate; this remains an unpublished install
    /// projection and is not a visibility-bypassing Package query API.
    pub fn previous_permission_raw_snapshot_for_install(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<PackagePermissionRawSnapshot, String> {
        let target = package_permission_snapshot(&self.live, package_name, user_id, false)?;
        package_permission_raw_snapshot(&self.live, user_id, target)
    }

    /// Permission-owned raw facts for one package/user from the unpublished candidate generation.
    pub fn working_permission_raw_snapshot(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<PackagePermissionRawSnapshot, String> {
        let target = package_permission_snapshot(&self.working, package_name, user_id, true)?;
        package_permission_raw_snapshot(&self.working, user_id, target)
    }

    /// Permission-owned raw facts from the metadata-only candidate phase of an install.
    ///
    /// A newly reconciled package has Settings, manifest, signing, and per-user state before its
    /// Permission-derived GIDs exist, so it intentionally has no `packages.list` row yet.  This
    /// projection validates the same Package identity without pretending an empty-GID row is
    /// live; it is valid only for constructing the one unpublished Permission install batch.
    pub fn working_permission_raw_snapshot_for_install(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<PackagePermissionRawSnapshot, String> {
        let target =
            package_permission_snapshot_for_install(&self.working, package_name, user_id, true)?;
        package_permission_raw_snapshot_for_install(&self.working, user_id, target)
    }

    /// Permission package projections for one user from the live pre-install generation.
    pub fn previous_permission_packages(
        &self,
        user_id: u32,
    ) -> Result<Vec<PackagePermissionSnapshot>, String> {
        permission_packages_for_user(&self.live, user_id)
    }

    /// Permission package projections for one user from the unpublished candidate generation.
    pub fn working_permission_packages(
        &self,
        user_id: u32,
    ) -> Result<Vec<PackagePermissionSnapshot>, String> {
        permission_packages_for_user(&self.working, user_id)
    }

    /// Complete Package identity projection for one user during metadata-only install work.
    ///
    /// This is the matching companion to
    /// [`Self::working_permission_raw_snapshot_for_install`]; callers must not expose it as a
    /// normal live Package query before runtime finalization and publication.
    pub fn working_permission_packages_for_install(
        &self,
        user_id: u32,
    ) -> Result<Vec<PackagePermissionSnapshot>, String> {
        permission_packages_for_user_for_install(&self.working, user_id)
    }

    /// DomainVerification participant facts from the live pre-install generation.
    pub fn previous_domain_verification_package_facts(
        &self,
        package_name: &str,
    ) -> Result<domain_verification_consumer::PackageDomainVerificationPackageFacts, String> {
        domain_verification_package_facts_from_snapshot(&self.live, package_name)
    }

    /// Exact version/target-SDK pair from the live pre-install generation for a replacement.
    ///
    /// DomainVerification prepares both sides of a replacement while Package still holds the
    /// single install/mutation transaction.  Returning an error for a missing or inconsistent
    /// live Settings/manifest pair prevents callers from substituting the candidate's values for
    /// the old package.
    pub fn previous_package_install_facts(
        &self,
        package_name: &str,
    ) -> Result<PackageInstallPreviousPackageFacts, String> {
        let setting = self.live.settings.package(package_name).ok_or_else(|| {
            format!("Package replacing install has no live Settings record for {package_name:?}")
        })?;
        let manifests =
            self.live.manifests.as_ref().ok_or_else(|| {
                "Package replacing install has no live manifest authority".to_owned()
            })?;
        let manifest = manifests.package(package_name).ok_or_else(|| {
            format!("Package replacing install has no live manifest for {package_name:?}")
        })?;
        if setting.version_code() != manifest.version_code {
            return Err(format!(
                "Package replacing install live Settings/manifest version disagreement for {package_name:?}"
            ));
        }
        Ok(PackageInstallPreviousPackageFacts {
            version_code: setting.version_code(),
            target_sdk_version: manifest.target_sdk_version,
        })
    }

    /// Freezes API-34 `origUsers`/`newUsers`, AppsFilter, installer, and configuration recipient
    /// facts from this transaction's exact live and unpublished generations.
    pub fn post_commit_transition_facts(
        &self,
        package_name: &str,
        app_id: u32,
    ) -> Result<PackageInstallPostCommitTransitionFacts, String> {
        if !self.runtime_finalized {
            return Err(
                "Package post-commit transition facts require finalized install runtime state"
                    .to_owned(),
            );
        }
        let current_setting = self.working.settings.package(package_name).ok_or_else(|| {
            format!("Package post-commit candidate omits setting for {package_name:?}")
        })?;
        if current_setting.app_id() != app_id {
            return Err(format!(
                "Package post-commit candidate appId {} disagrees with reconciled {app_id} for {package_name:?}",
                current_setting.app_id()
            ));
        }
        let manifests =
            self.working.manifests.as_ref().ok_or_else(|| {
                "Package post-commit candidate has no manifest authority".to_owned()
            })?;
        let manifest = manifests.package(package_name).ok_or_else(|| {
            format!("Package post-commit candidate omits manifest for {package_name:?}")
        })?;
        let current_apps_filter = self.working.apps_filter.as_ref().ok_or_else(|| {
            "Package post-commit candidate has no AppsFilter authority".to_owned()
        })?;

        let previous_setting = self.live.settings.package(package_name);
        let origin_users = if previous_setting.is_some() {
            self.live
                .user_states
                .user_ids()
                .filter(|user_id| {
                    self.live
                        .user_states
                        .state(*user_id, package_name)
                        .map(|state| state.installed)
                        .unwrap_or(false)
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let origin_user_set = origin_users.iter().copied().collect::<BTreeSet<_>>();
        let new_users = self
            .working
            .user_states
            .user_ids()
            .filter(|user_id| {
                self.working
                    .user_states
                    .state(*user_id, package_name)
                    .map(|state| state.installed)
                    .unwrap_or(false)
            })
            .collect::<Vec<_>>();
        let all_new_users = origin_users.is_empty();
        let mut first_users = Vec::new();
        let mut first_instant_users = Vec::new();
        let mut update_users = Vec::new();
        let mut update_instant_users = Vec::new();
        for user_id in &new_users {
            let state = self
                .working
                .user_states
                .state(*user_id, package_name)
                .ok_or_else(|| format!("Package post-commit lost user {user_id}"))?;
            let first = all_new_users || !origin_user_set.contains(user_id);
            match (first, state.instant_app) {
                (true, true) => first_instant_users.push(*user_id),
                (true, false) => first_users.push(*user_id),
                (false, true) => update_instant_users.push(*user_id),
                (false, false) => update_users.push(*user_id),
            }
        }
        let first_user_broadcast_allow_list = current_apps_filter.visibility_allow_list(
            &self.working.settings,
            package_name,
            &first_users,
        );
        let update_user_broadcast_allow_list = current_apps_filter.visibility_allow_list(
            &self.working.settings,
            package_name,
            &update_users,
        );
        let replacement_broadcast_allow_list = if previous_setting.is_some() {
            let previous_apps_filter = self.live.apps_filter.as_ref().ok_or_else(|| {
                "Package pre-install generation has no AppsFilter authority".to_owned()
            })?;
            previous_apps_filter.visibility_allow_list(
                &self.live.settings,
                package_name,
                &update_users,
            )
        } else {
            None
        };
        let required_installer_package = self
            .working
            .required_installer_package
            .clone()
            .ok_or_else(|| "Package required-installer authority is incomplete".to_owned())?;
        let permission_controller_package = self
            .working
            .required_permission_controller_package
            .clone()
            .ok_or_else(|| "Package PermissionController authority is incomplete".to_owned())?;
        let required_verifier_packages = self
            .working
            .required_verifier_packages
            .clone()
            .ok_or_else(|| "Package required-verifier authority is incomplete".to_owned())?;
        let privacy_safety_label_device_eligible = !self
            .working
            .features
            .has("android.hardware.type.automotive", 0)
            && !self.working.features.has("android.software.leanback", 0)
            && !self.working.features.has("android.hardware.type.watch", 0);
        Ok(PackageInstallPostCommitTransitionFacts {
            package_generation: self.generation,
            downgrade: previous_setting
                .map(|previous| current_setting.version_code() < previous.version_code())
                .unwrap_or(false),
            previous_installer_package: previous_setting
                .and_then(|setting| setting.installer_package())
                .map(str::to_owned),
            first_users,
            first_instant_users,
            update_users,
            update_instant_users,
            static_shared_library_users: manifest
                .static_shared_library
                .then_some(new_users)
                .unwrap_or_default(),
            first_user_broadcast_allow_list,
            update_user_broadcast_allow_list,
            replacement_broadcast_allow_list,
            static_shared_library: manifest.static_shared_library,
            install_system: previous_setting
                .map(|previous| previous.is_system())
                .unwrap_or(false),
            all_new_users,
            required_installer_package: Some(required_installer_package),
            permission_controller_package: Some(permission_controller_package),
            required_verifier_packages,
            privacy_safety_label_device_eligible,
        })
    }

    /// DomainVerification participant facts from the unpublished candidate generation.
    pub fn working_domain_verification_package_facts(
        &self,
        package_name: &str,
    ) -> Result<domain_verification_consumer::PackageDomainVerificationPackageFacts, String> {
        domain_verification_package_facts_from_snapshot(&self.working, package_name)
    }

    /// Per-user package state from the live pre-install generation.
    pub fn previous_user_state(&self, user_id: u32) -> Result<&PackageUserStateRegistry, String> {
        self.live
            .user_states
            .registry(user_id)
            .ok_or_else(|| format!("Package install references unknown prior user {user_id}"))
    }

    /// Global appId from the live pre-install settings generation, including packages not
    /// installed for the initiating user.  This is the only appId-migration input exported to
    /// Permission's whole-batch install builder.
    pub fn previous_package_app_id(&self, package_name: &str) -> Option<u32> {
        self.live
            .settings
            .package(package_name)
            .map(|setting| setting.app_id())
    }

    /// Existing Android users in the exact Package restrictions generation being mutated.
    ///
    /// This is a short-lived transaction projection.  It does not claim UserManager ownership or
    /// cache a user list outside the Package mutation transaction.
    pub fn user_ids(&self) -> Vec<u32> {
        self.working.user_states.user_ids().collect()
    }

    /// Applies scan/reconcile metadata before Permission derives the matching whole-batch GID
    /// projection.  The candidate stays unpublished and lacks new `packages.list` rows until
    /// [`Self::apply_reconciled_runtime`] consumes that projection.
    pub fn apply_reconciled_metadata(
        &mut self,
        batch: &ReconciledInstallBatch,
        user_id: u32,
    ) -> Result<(), String> {
        if self.metadata_batch_identity.is_some() {
            return Err(
                "Package install metadata was already applied to this unpublished generation"
                    .to_owned(),
            );
        }
        let mut next_scan_order = self
            .working
            .permission_boot_scan_order
            .clone()
            .ok_or_else(|| "Package install boot scan order is incomplete".to_owned())?;
        for install in batch.installs() {
            if let Some(position) = next_scan_order
                .iter()
                .position(|package_name| package_name == install.package_name())
            {
                next_scan_order.remove(position);
            }
            next_scan_order.push(install.package_name().to_owned());
        }
        let newly_known_packages = batch
            .installs()
            .iter()
            .filter(|install| self.live.settings.package(install.package_name()).is_none())
            .map(|install| install.package_name().to_owned())
            .collect::<Vec<_>>();
        let mut user_state = self
            .working
            .user_states
            .registry(user_id)
            .cloned()
            .ok_or_else(|| format!("Package install references unknown user {user_id}"))?;
        let working = &mut *self.working;
        let manifests = working.manifests
            .as_mut()
            .ok_or_else(|| "Package install manifest authority is incomplete".to_owned())?;
        let shared_libraries =
            working.shared_libraries.as_mut().ok_or_else(|| {
                "Package install shared-library authority is incomplete".to_owned()
            })?;
        apply_reconciled_working_metadata(
            batch,
            &mut working.settings,
            &mut user_state,
            shared_libraries,
            manifests,
        )
        .map_err(|error| error.to_string())?;
        // ComponentResolver registration belongs to this same unpublished Package candidate.
        let registry = working.provider_registry
            .as_mut()
            .ok_or_else(|| "Package install provider registry is incomplete".to_owned())?;
        let registry = Arc::make_mut(registry);
        for install in batch.installs() {
            if let Some(identity) = working.resolver_identity.as_mut() {
                identity.record_package(install.package_name());
            }
            // InstallPackageHelper.commitPackagesLocked removes and adds each package
            // before advancing to the next one; don't remove the entire batch up front.
            registry.remove_package(install.package_name());
            let manifest = manifests.package(install.package_name()).ok_or_else(|| {
                format!("Package install lost manifest {:?}", install.package_name())
            })?;
            registry.register_package(manifest)?;
        }
        // A replacement may never retain the prior build's launcher/image receipt. The new
        // build/install association must explicitly attach its exact artifact to this unpublished
        // generation before publication; fresh non-Native installs remain outside this map.
        if let Some(artifacts) = self.working.native_application_artifacts.as_mut() {
            for install in batch.installs() {
                artifacts.remove(install.package_name());
            }
        }
        self.working.user_states.insert(user_id, user_state);
        for install in batch.installs() {
            if self.working.settings.package(install.package_name()).is_some_and(|setting| setting.is_system()) {
                self.working.user_states.clear_component_presentations_after_replace(install.package_name());
            }
        }
        if !newly_known_packages.is_empty() {
            // API-34 Settings.createNewSetting writes an explicit uninstalled/stopped state for
            // every other known user when a non-system package is installed for one user. The
            // PackageUserState default is installed=true, so omitting these rows would expose the
            // newly global PackageSetting to users that never requested the install.
            let other_user_ids = self
                .working
                .user_states
                .user_ids()
                .filter(|known_user_id| *known_user_id != user_id)
                .collect::<Vec<_>>();
            for other_user_id in other_user_ids {
                let mut other_user_state = self
                    .working
                    .user_states
                    .registry(other_user_id)
                    .cloned()
                    .ok_or_else(|| {
                        format!("Package install lost restrictions for user {other_user_id}")
                    })?;
                for package_name in &newly_known_packages {
                    other_user_state
                        .mark_uninstalled(package_name.clone())
                        .map_err(|error| error.to_string())?;
                }
                self.working
                    .user_states
                    .insert(other_user_id, other_user_state);
            }
        }
        self.working.permission_boot_scan_order = Some(next_scan_order);
        self.metadata_batch_identity = Some(reconciled_install_batch_identity(batch));
        self.metadata_user_id = Some(user_id);
        Ok(())
    }

    /// Finalizes ABI and Permission/SELinux runtime state for a prior metadata application.
    ///
    /// Calling this before `apply_reconciled_metadata`, or with a different reconciled batch, is
    /// rejected by this transaction; it never manufactures an intermediate `packages.list` row.
    pub fn apply_reconciled_runtime(
        &mut self,
        batch: &ReconciledInstallBatch,
        abi: &[PackageAbiProjection],
        runtime_info: &[InstallRuntimeInfo],
    ) -> Result<(), String> {
        let expected = self.metadata_batch_identity.as_ref().ok_or_else(|| {
            "Package install runtime finalization requires prior metadata reconciliation".to_owned()
        })?;
        if expected != &reconciled_install_batch_identity(batch) {
            return Err(
                "Package install runtime finalization changed the reconciled session-set batch"
                    .to_owned(),
            );
        }
        if self.runtime_attempted {
            return Err(
                "Package install runtime finalization was already attempted; discard this unpublished generation"
                    .to_owned(),
            );
        }
        // Runtime application can touch the candidate ABI settings before a later validation
        // fails.  Mark the transaction single-attempt before entering it so a caller must drop
        // the complete unpublished generation rather than retry atop a partial candidate.
        self.runtime_attempted = true;
        let working = &mut *self.working;
        let manifests = working.manifests
            .as_ref()
            .ok_or_else(|| "Package install manifest authority is incomplete".to_owned())?;
        let apps_filter = working.apps_filter
            .as_deref()
            .ok_or_else(|| "Package install AppsFilter authority is incomplete".to_owned())?;
        let next_apps_filter = apply_reconciled_working_runtime(
            batch,
            &mut working.settings,
            manifests,
            &mut working.packages,
            apps_filter,
            abi,
            runtime_info,
        )
        .map_err(|error| error.to_string())?;
        working.apps_filter = Some(Arc::new(next_apps_filter));
        self.runtime_finalized = true;
        Ok(())
    }

    /// Attaches build/install-produced Native images for members of this reconciled batch.
    ///
    /// The install owner calls this only after ABI runtime finalization, using the exact ABI
    /// environment from `PackageInstallSessionAuthorityHandoff`. Records are inserted into the
    /// unpublished generation and are not visible if any later filesystem or publication step
    /// fails. Unlike the boot inventory, this is an actual install commit: its Native image
    /// must already exist before the new Package generation can become visible.
    pub fn attach_reconciled_native_application_artifacts(
        &mut self,
        abi_environment: &PackageAbiEnvironment,
        artifacts: Vec<NativeApplicationArtifact>,
    ) -> Result<(), String> {
        if !self.runtime_finalized {
            return Err(
                "Native application artifacts require finalized Package install ABI facts"
                    .to_owned(),
            );
        }
        let expected = self.metadata_batch_identity.as_ref().ok_or_else(|| {
            "Native application artifacts require reconciled Package install metadata".to_owned()
        })?;
        let expected_names = expected
            .iter()
            .map(|(package_name, _, _)| package_name.as_str())
            .collect::<BTreeSet<_>>();
        let mut validated = Vec::with_capacity(artifacts.len());
        for artifact in artifacts {
            if !expected_names.contains(artifact.package_name()) {
                return Err(format!(
                    "Native application artifact package {:?} is not a member of this install batch",
                    artifact.package_name()
                ));
            }
            validate_native_application_artifact(&self.working, abi_environment, &artifact)?;
            #[cfg(target_os = "android")]
            validate_installed_native_application_artifact_files(&artifact)?;
            validated.push(artifact);
        }
        let registry = self
            .working
            .native_application_artifacts
            .as_mut()
            .ok_or_else(|| {
                "Package install cannot attach a Native artifact before the boot inventory"
                    .to_owned()
            })?;
        for artifact in validated {
            let package_name = artifact.package_name().to_owned();
            if registry.insert(package_name.clone(), artifact).is_some() {
                return Err(format!(
                    "Native application artifact package {package_name:?} was attached twice in one install generation"
                ));
            }
        }
        Ok(())
    }

    /// Applies the complete reconciled state to the still-unpublished Package generation.
    ///
    /// The compatibility form preserves existing callers while the real PackageInstaller path
    /// uses the metadata/runtime split to prepare exactly one Permission batch.
    pub fn apply_reconciled_batch(
        &mut self,
        batch: &ReconciledInstallBatch,
        user_id: u32,
        abi: &[PackageAbiProjection],
        runtime_info: &[InstallRuntimeInfo],
    ) -> Result<(), String> {
        self.apply_reconciled_metadata(batch, user_id)?;
        self.apply_reconciled_runtime(batch, abi, runtime_info)
    }

    /// Commits the complete already-materialized candidate with DomainVerification's prepared
    /// sibling fragments. The normal path validates Permission's matching receipt
    /// before [`Self::publish`]. A later journal failure retains the already durable
    /// Package prefix and lets the same owners finalize only their prior state.
    pub fn commit_prepared_install_filesystem(
        &mut self,
        batch: &ReconciledInstallBatch,
        user_id: u32,
        domain_verification_fragments: &PackageDomainVerificationSettingsFragments,
    ) -> Result<InstallCommitOutcome, InstallError> {
        let preconditions = (|| -> Result<(), String> {
            if !self.runtime_finalized {
                return Err(
                    "Package install filesystem commit requires finalized Permission/SELinux runtime facts"
                        .to_owned(),
                );
            }
            if self.metadata_user_id != Some(user_id) {
                return Err(
                    "Package install filesystem commit changed the metadata reconciliation user"
                        .to_owned(),
                );
            }
            let expected = self.metadata_batch_identity.as_ref().ok_or_else(|| {
                "Package install filesystem commit lacks metadata reconciliation".to_owned()
            })?;
            if expected != &reconciled_install_batch_identity(batch) {
                return Err(
                    "Package install filesystem commit changed the reconciled session-set batch"
                        .to_owned(),
                );
            }
            if self.filesystem_commit_attempted {
                return Err(
                    "Package install filesystem commit was already attempted; discard this unpublished generation"
                        .to_owned(),
                );
            }
            self.validate_publication()?;
            Ok(())
        })();
        preconditions.map_err(InstallError::precondition)?;
        // The filesystem transaction owns its rollback sequence, but a failure may still have
        // consumed a stage lease.  The enclosing PackageHandler work must discard this candidate
        // rather than attempt a second durable commit from the same transaction object.
        self.filesystem_commit_attempted = true;
        let outcome = commit_prepared_install_filesystem_with_domain_verification(
            batch,
            PreparedFilesystemCommitInputs::new(
                &self.live.user_states,
                &self.working.settings,
                &self.working.user_states,
                &self.working.packages,
                std::path::Path::new("/data/system"),
            ),
            domain_verification_fragments,
        );
        match outcome {
            Ok(outcome) => {
                self.filesystem_committed = true;
                Ok(outcome)
            }
            Err(error) => {
                if error.is_durable_commit() {
                    // The outer files already own this generation. The prevalidated
                    // same-owner live prefix must survive even if Binder handles the
                    // later journal failure and the process continues.
                    self.filesystem_committed = true;
                    self.publish_committed();
                }
                Err(error)
            }
        }
    }

    /// Publishes the already durable Package generation while the mutation lock is still held.
    pub fn publish(&mut self) -> Result<(), String> {
        if !self.filesystem_committed {
            return Err(
                "Package install snapshot publication requires one successful durable Package commit"
                    .to_owned(),
            );
        }
        self.validate_publication()?;
        self.publish_committed();
        Ok(())
    }

    fn validate_publication(&self) -> Result<(), String> {
        if self.published {
            return Err("Package install snapshot was published more than once".to_owned());
        }
        if let (Some(expected), Some(previous), Some(next)) = (
            self.metadata_batch_identity.as_ref(),
            self.live.native_application_artifacts.as_ref(),
            self.working.native_application_artifacts.as_ref(),
        ) {
            for (package_name, _, _) in expected {
                if previous.contains_key(package_name) && !next.contains_key(package_name) {
                    return Err(format!(
                        "Package install replaced Native package {package_name:?} without attaching its new build artifact"
                    ));
                }
            }
        }
        if let Some(batch) = &self.metadata_batch_identity {
            for (name, _, _) in batch {
                if self.working.manifests.as_ref().and_then(|packages| packages.package(name)).is_none() {
                    return Err(format!("Package property commit lost parsed package {name:?}"));
                }
            }
        }
        Ok(())
    }

    // Only called immediately after validate_publication on this exclusive working
    // generation. Filesystem persistence borrows its tables immutably and cannot
    // invalidate those constructor/precommit invariants.
    fn publish_committed(&mut self) {
        self.working.generation = self.generation;
        if let Some(batch) = &self.metadata_batch_identity {
            for (name, _, _) in batch {
                if let Some(package) = self.live.manifests.as_ref().and_then(|packages| packages.package(name)) {
                    let properties = package.application_properties.values()
                        .map(|property| property.0.clone()).collect::<Vec<_>>();
                    self.package_property.remove_application_properties(&properties);
                }
                let package = self.working.manifests.as_ref().and_then(|packages| packages.package(name))
                    .expect("Package property member prevalidated before durable publication");
                let properties = package.application_properties.values()
                    .map(|property| property.0.clone()).collect::<Vec<_>>();
                self.package_property.add_application_properties(&properties);
            }
        }
        self.live.replace_live_state(self.working.clone());
        self.published = true;
    }

    /// Whether this transaction has already replaced the live Package snapshot.
    pub fn was_published(&self) -> bool {
        self.published
    }
}

/// Package-owned projection consumed by Permission's narrow local adapter.
///
/// This is intentionally a Package type rather than a `native_permission_*` object.  It is
/// assembled under one live `PackageSnapshot` read lock and contains no Permission-owned grant,
/// AppOps, or User authority state.  Permission converts the fields it owns locally and must not
/// cache this projection across Package snapshot replacement.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackagePermissionSnapshot {
    package_name: String,
    user_id: u32,
    uid: u32,
    app_id: u32,
    target_sdk_version: i32,
    instant_app: bool,
    system_package: bool,
    vendor_package: bool,
    product_package: bool,
    system_ext_package: bool,
    oem_package: bool,
    odm_package: bool,
    updated_system_app: bool,
    privileged: bool,
    shared_user_name: Option<String>,
    installer_package: Option<String>,
    installer_uid: Option<u32>,
    permission_controller: bool,
    auto_revoke_policy: i32,
    request_legacy_external_storage: Option<bool>,
    preserve_legacy_external_storage: Option<bool>,
    signing_scheme_version: i32,
    current_signing_certificates: Vec<CertificateBytes>,
    past_signing_certificates: Vec<CertificateBytes>,
    past_signing_certificate_flags: Vec<u32>,
    disabled_system_package: Option<PackageDisabledSystemPermissionFacts>,
    active_apex: Option<PackageApexFacts>,
    requested_permissions: Vec<String>,
    implicit_permissions: Vec<String>,
    permission_definitions: Vec<ManifestPermissionDefinition>,
    permission_trees: Vec<ManifestPermissionDefinition>,
    permission_groups: Vec<String>,
}

impl PackagePermissionSnapshot {
    /// Actual ParsingPackageUtils implicit permission list from this same parsed package.
    pub fn implicit_permissions(&self) -> &[String] {
        &self.implicit_permissions
    }
    /// Exact active package name.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Android user for the user-scoped fields below.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// Full Android UID for this package and user.
    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// User-independent Package appId.
    pub fn app_id(&self) -> u32 {
        self.app_id
    }

    /// Manifest target SDK.
    pub fn target_sdk_version(&self) -> i32 {
        self.target_sdk_version
    }

    /// Per-user instant-app state.
    pub fn instant_app(&self) -> bool {
        self.instant_app
    }

    /// Persisted system-image package fact.
    pub fn system_package(&self) -> bool {
        self.system_package
    }

    /// Persisted vendor-image package fact.
    pub fn vendor_package(&self) -> bool {
        self.vendor_package
    }

    /// Persisted product-image package fact.
    pub fn product_package(&self) -> bool {
        self.product_package
    }

    /// Persisted system-ext image package fact.
    pub fn system_ext_package(&self) -> bool {
        self.system_ext_package
    }

    /// Persisted OEM image package fact.
    pub fn oem_package(&self) -> bool {
        self.oem_package
    }

    /// Persisted ODM image package fact.
    pub fn odm_package(&self) -> bool {
        self.odm_package
    }

    /// Persisted data update of a system-image package fact.
    pub fn updated_system_app(&self) -> bool {
        self.updated_system_app
    }

    /// Persisted privileged-app fact.
    pub fn privileged(&self) -> bool {
        self.privileged
    }

    /// Shared-user name when Package settings assigned one.
    pub fn shared_user_name(&self) -> Option<&str> {
        self.shared_user_name.as_deref()
    }

    /// Installer package recorded by Package settings.
    pub fn installer_package(&self) -> Option<&str> {
        self.installer_package.as_deref()
    }

    /// Installed current-user UID of the recorded installer, when Package can resolve it.
    pub fn installer_uid(&self) -> Option<u32> {
        self.installer_uid
    }

    /// Whether this package is the one Package-resolved privileged PermissionController.
    pub fn permission_controller(&self) -> bool {
        self.permission_controller
    }

    /// Exact manifest/install auto-revoke policy for this package.
    pub fn auto_revoke_policy(&self) -> i32 {
        self.auto_revoke_policy
    }

    /// Raw `android:requestLegacyExternalStorage` declaration. `None` means omitted.
    pub fn request_legacy_external_storage(&self) -> Option<bool> {
        self.request_legacy_external_storage
    }

    /// Raw `android:preserveLegacyExternalStorage` declaration. `None` means omitted.
    pub fn preserve_legacy_external_storage(&self) -> Option<bool> {
        self.preserve_legacy_external_storage
    }

    /// Persisted `SigningDetails.SignatureSchemeVersion` for this package or its shared UID.
    pub fn signing_scheme_version(&self) -> i32 {
        self.signing_scheme_version
    }

    /// Current Package signing certificates.
    pub fn current_signing_certificates(&self) -> &[CertificateBytes] {
        &self.current_signing_certificates
    }

    /// Historical Package signing certificates.
    pub fn past_signing_certificates(&self) -> &[CertificateBytes] {
        &self.past_signing_certificates
    }

    /// Capability flags associated with historical Package signing certificates.
    pub fn past_signing_certificate_flags(&self) -> &[u32] {
        &self.past_signing_certificate_flags
    }

    /// Persisted factory system-package facts for an updated system application.
    pub fn disabled_system_package(&self) -> Option<&PackageDisabledSystemPermissionFacts> {
        self.disabled_system_package.as_ref()
    }

    /// Exact active-APEX provenance for this package, or `None` for a non-APEX APK.
    pub fn active_apex(&self) -> Option<&PackageApexFacts> {
        self.active_apex.as_ref()
    }

    /// Requested permissions in manifest declaration order.
    pub fn requested_permissions(&self) -> &[String] {
        &self.requested_permissions
    }

    /// Raw manifest permission definitions owned by this package.
    pub fn permission_definitions(&self) -> &[ManifestPermissionDefinition] {
        &self.permission_definitions
    }

    /// Raw manifest permission-tree declarations in their accepted declaration order.
    pub fn permission_trees(&self) -> &[ManifestPermissionDefinition] {
        &self.permission_trees
    }

    /// Raw manifest permission-group names owned by this package.
    pub fn permission_groups(&self) -> &[String] {
        &self.permission_groups
    }
}

/// Atomic raw Package input for one Permission owner operation.
///
/// The Package owner constructs this entire value while holding one live `PackageSnapshot` read
/// lock. It includes the requested user/package projection, final boot scan order, all
/// `KnownPackages` identities, platform signing lineage, and exact active-APEX provenance so a
/// Permission adapter never combines facts from separate Package snapshot generations. It
/// deliberately contains no Permission flags, grant result, AppOps decision/state,
/// StorageManager, or User policy state and must not be cached by its consumer. The
/// resource-derived AppOps indicator input below is Package data, not an AppOps decision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackagePermissionRawSnapshot {
    target_user_id: u32,
    target_package: Option<PackagePermissionSnapshot>,
    boot_packages_in_scan_order: Vec<PackagePermissionSnapshot>,
    package_state_order: Vec<usize>,
    known_packages: PackageKnownPackagesRaw,
    platform_signing_facts: PackageSigningFacts,
    active_apex_provenance: BTreeMap<String, PackageApexFacts>,
}

impl PackagePermissionRawSnapshot {
    /// Android user used for the optional target-package projection.
    pub fn target_user_id(&self) -> u32 {
        self.target_user_id
    }

    /// Requested installed target package. `None` is the authoritative unknown/uninstalled
    /// result for the requested user.
    pub fn target_package(&self) -> Option<&PackagePermissionSnapshot> {
        self.target_package.as_ref()
    }

    /// Active Package scan sequence for registering boot declarations (system-user projection).
    pub fn boot_packages_in_scan_order(&self) -> &[PackagePermissionSnapshot] {
        &self.boot_packages_in_scan_order
    }

    /// PMS.forEachPackage: active packages in Settings' ArrayMap order, from this same snapshot.
    /// Indices share the existing projections instead of copying their manifest/signing data.
    pub fn packages_in_state_order(&self) -> impl Iterator<Item = &PackagePermissionSnapshot> {
        self.package_state_order
            .iter()
            .map(|index| &self.boot_packages_in_scan_order[*index])
    }

    /// Raw AOSP `KnownPackages` identities from this same Package snapshot generation.
    pub fn known_packages(&self) -> &PackageKnownPackagesRaw {
        &self.known_packages
    }

    /// Platform (`android`) signing lineage from this same Package snapshot generation.
    pub fn platform_signing_facts(&self) -> &PackageSigningFacts {
        &self.platform_signing_facts
    }

    /// Exact active-APEX provenance selected by Package scan/reconciliation. Absence of a name
    /// is the authoritative non-APEX result, not a path-derived guess.
    pub fn active_apex_provenance(&self) -> &BTreeMap<String, PackageApexFacts> {
        &self.active_apex_provenance
    }
}

/// Raw Package state for a data-updated system application supplied to grant policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageDisabledSystemPermissionFacts {
    /// Whether the factory package is on a system partition.
    pub system_package: bool,
    /// Whether the factory package is on the vendor partition.
    pub vendor_package: bool,
    /// Whether the factory package is on the product partition.
    pub product_package: bool,
    /// Whether the factory package is on the system-ext partition.
    pub system_ext_package: bool,
    /// Whether the factory package is on the OEM partition.
    pub oem_package: bool,
    /// Whether the factory package is on the ODM partition.
    pub odm_package: bool,
    /// Whether the factory package is installed as privileged.
    pub privileged: bool,
    /// Factory manifest requested permissions in declaration order.
    pub requested_permissions: Vec<String>,
    /// Factory manifest permission definitions in accepted declaration order. Permission uses
    /// their exact name/protection-level pairs when deciding whether deleting a data update may
    /// remove grants for a permission still declared by the disabled system APK.
    pub permission_definitions: Vec<ManifestPermissionDefinition>,
    /// Factory APK signing scheme version persisted by PackageManager.
    pub signing_scheme_version: i32,
    /// Factory package's current signing certificates in persisted order.
    pub current_signing_certificates: Vec<CertificateBytes>,
    /// Factory package's past signing certificates in persisted lineage order.
    pub past_signing_certificates: Vec<CertificateBytes>,
    /// Capability flags paired with the factory package's past certificates.
    pub past_signing_certificate_flags: Vec<u32>,
}

/// Scoped PackageManager freezer entry. Dropping the last guard removes the package from the
/// transient frozen snapshot, matching API-34 `PackageFreezer` reference counting.
pub struct PackageFreezeGuard {
    package_name: String,
    mutation_lock: PackageMutationLock,
    frozen_packages: Arc<Mutex<BTreeMap<String, u32>>>,
    closed: bool,
}

impl PackageFreezeGuard {
    /// Explicitly releases this freezer entry; dropping an open guard performs the same action.
    pub fn close(mut self) {
        self.release();
    }

    fn release(&mut self) {
        if self.closed {
            return;
        }
        self.mutation_lock.with_lock(|| {
            let mut frozen = self
                .frozen_packages
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let remaining = frozen
                .get(&self.package_name)
                .copied()
                .unwrap_or_default()
                .saturating_sub(1);
            if remaining == 0 {
                frozen.remove(&self.package_name);
            } else {
                frozen.insert(self.package_name.clone(), remaining);
            }
        });
        self.closed = true;
    }
}

impl Drop for PackageFreezeGuard {
    fn drop(&mut self) {
        self.release();
    }
}

/// The declaration fields of PackageInfo consumed by the Health framework client.
/// `None` at the outer query boundary means no PackageInfo; `permissions: None` means an
/// existing PackageInfo with the original null declaration array, not an empty array.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageDeclaredPermissions {
    /// PackageInfo's external name, including static-library name normalization.
    pub package_name: String,
    /// All parsed permissions and permission trees in original declaration order.
    pub permissions: Option<Vec<PackagePermissionDeclaration>>,
    /// Requested permission names, separate from declarations; absent when there are none.
    pub requested_permissions: Option<Vec<String>>,
}

/// Native projection of a declared PermissionInfo, not a Permission registry definition.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackagePermissionDeclaration {
    /// Parsed declaration name.
    pub name: String,
    /// Nullable parsed declaration group.
    pub group: Option<String>,
    /// Parsed flags with FLAG_INSTALLED derived from the Permission owner.
    pub flags: u32,
}

impl PackageSnapshotAuthority {
    /// `PackageManagerInternalBase.grantImplicitAccess` for NMS's null-Intent listener grant.
    /// Package identity and instant state come from one selected Computer. The grant itself
    /// updates the live AppsFilter owner, whose next Computer snapshot sees the changed
    /// implicit-query relation; a previously retained Computer keeps its old snapshot.
    pub(crate) fn grant_implicit_access_null_intent(
        &self,
        user_id: i32,
        recipient_app_id: i32,
        visible_uid: i32,
        direct: bool,
        retain_on_update: bool,
    ) -> Result<(), CallbackFailure> {
        #[derive(Debug)]
        struct GrantInvariant(String);
        impl std::fmt::Display for GrantInvariant {
            fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                out.write_str(&self.0)
            }
        }
        impl std::error::Error for GrantInvariant {}
        fn invariant(message: String) -> CallbackFailure {
            CallbackFailure::new(GrantInvariant(message))
        }
        let computer = self.computer_snapshots.unfiltered(self).map_err(invariant)?;
        // PMS Java reads visiblePackage first, then computes UserHandle.getUid and reads the
        // recipient Package. Either missing package returns before instant/grant side effects.
        let visible_package = computer.package_for_uid_internal(visible_uid)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let recipient_uid = native_framework::native_user_handle::get_uid(user_id, recipient_app_id);
        let Some(visible_package) = visible_package else { return Ok(()); };
        if computer.package_for_uid_internal(recipient_uid)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?.is_none() {
            return Ok(());
        }
        // isInstantAppInternal is asked for this selected package/user with visibleUid as
        // caller. Its own appId passes the original same-app visibility branch.
        let instant = u32::try_from(user_id).ok().and_then(|user| computer.state.user_states
            .state(user, &visible_package)).map_or(false, |state| state.instant_app);
        if instant {
            if !direct { return Ok(()); }
            // NMS uses direct=false; Home IMMS's direct caller selects a normal package.
            // An instant-app caller must use the original InstantAppRegistry grant.
            return Err(invariant("direct instant-app implicit grant is not paired".to_owned()));
        }
        let changed = {
            let mut live = self.snapshot.write().map_err(|_|
                invariant("Package AppsFilter live snapshot lock poisoned".to_owned()))?;
            let filter = live.apps_filter.as_mut().ok_or_else(||
                invariant("Package AppsFilter authority unavailable".to_owned()))?;
            let changed = Arc::make_mut(filter).grant_implicit_access(recipient_uid, visible_uid,
                retain_on_update);
            if changed { live.on_computer_state_changed(); }
            changed
        };
        if changed {
            // The original PMS invalidates the shared Framework packages-for-UID cache only
            // after AppsFilter reports a newly granted relation.
            native_framework::native_package_framework_cache::invalidate_packages_for_uid_cache()
                .map_err(CallbackFailure::new)?;
        }
        Ok(())
    }

    /// PackageManagerInternalBase.resolveIntentExported: select the same snapped Computer and
    /// ComponentResolver as other Package consumers. The Package metadata adapter supplies the
    /// same live User query; explicit direct-boot bits never invoke it. The caller has already
    /// captured its Computer before the original user-existence check. This Intent is used by ATMS
    /// Home; a null result is a genuine no-match and never a synthetic Home choice.
    #[allow(clippy::too_many_arguments)] // Mirrors the original resolveIntent caller context.
    pub(crate) fn resolve_intent_exported_activity(
        &self,
        computer: &computer::Computer,
        intent: native_framework::native_intent::IntentQuery,
        mut flags: u32,
        private_flags: i64,
        user_id: u32,
        filter_calling_uid: i32,
        user_is_unlocking_or_unlocked: &(dyn Fn(u32) -> Result<bool, String> + Send + Sync),
        device_provisioned: &(dyn Fn() -> Result<bool, CallbackFailure> + Send + Sync),
    ) -> binder::Result<Option<ExportedResolvedActivity>> {
        let illegal = |message: String| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some(message));
        if private_flags & !0x3 != 0 {
            return Err(illegal(format!(
                "Package resolveIntentExported private flags {private_flags:#x} are not paired")));
        }
        // This reached Home intent is not an implicit camera request. Keep Resolve's safe-
        // mode/normal-caller flag stage separate from Component's direct-boot completion.
        if self.safe_mode.load(std::sync::atomic::Ordering::Relaxed) {
            flags |= crate::native_package_state::component_resolver::MATCH_SYSTEM_ONLY;
        }
        flags &= !(0x0100_0000 | 0x0200_0000);
        self.resolve_activity_on_computer(computer, intent, flags, private_flags, user_id,
            filter_calling_uid, user_is_unlocking_or_unlocked, false, device_provisioned, || {})
    }

    /// ResolveIntentHelper's shared query/preferred/ResolverActivity body. The ordinary
    /// Context Binder entry supplies its already-selected Computer and queryMayBeFiltered;
    /// the exported Home entry retains its own original capture and false value.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resolve_activity_on_computer(
        &self,
        computer: &computer::Computer,
        intent: native_framework::native_intent::IntentQuery,
        flags: u32,
        private_flags: i64,
        user_id: u32,
        filter_calling_uid: i32,
        user_is_unlocking_or_unlocked: &(dyn Fn(u32) -> Result<bool, String> + Send + Sync),
        query_may_be_filtered: bool,
        device_provisioned: &(dyn Fn() -> Result<bool, CallbackFailure> + Send + Sync),
        query_completed: impl FnOnce(),
    ) -> binder::Result<Option<ExportedResolvedActivity>> {
        use crate::native_package_state::component_resolver::{
            ComponentQuery, ComponentResolver, MATCH_DIRECT_BOOT_AWARE,
            MATCH_DIRECT_BOOT_UNAWARE,
        };
        use crate::native_package_state::manifest::ComponentKind;
        let illegal = |message: String| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some(message));
        let snapshot = &computer.state;
        if !snapshot.user_states.contains_user(user_id) {
            query_completed();
            return Ok(None);
        }
        let direct_boot_flags = if flags & (MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE) == 0 {
            MATCH_DIRECT_BOOT_AWARE | if user_is_unlocking_or_unlocked(user_id).map_err(illegal)? {
                MATCH_DIRECT_BOOT_UNAWARE
            } else { 0 }
        } else { 0 };
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| illegal(
            "Package manifest authority unavailable for exported activity resolution".to_owned()))?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| illegal(
            "Package AppsFilter authority unavailable for exported activity resolution".to_owned()))?;
        let resolver = ComponentResolver::new(
            &snapshot.settings, manifests, &snapshot.user_states, apps_filter,
        );
        let candidates = resolver.query(&ComponentQuery {
            intent: intent.clone(), kind: ComponentKind::Activity, flags: flags | direct_boot_flags,
            user_id, calling_uid: filter_calling_uid,
        }).into_iter().filter(|component| intent.component.is_some() || user_id == 0
            || component.component_flags & 0x2000_0000 == 0).collect::<Vec<_>>();
        // The inner Trace.traceEnd is a normal-completion suffix, not a finally.
        // On query failure only the caller's original outer finally ends one trace.
        query_completed();
        self.choose_activity_on_computer(computer, &resolver, &intent, flags, private_flags, user_id,
            filter_calling_uid, query_may_be_filtered, device_provisioned, candidates)
    }

    /// ResolveIntentHelper.chooseBestActivity using the caller's captured Computer and query result.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn choose_activity_on_computer(
        &self,
        computer: &computer::Computer,
        resolver: &crate::native_package_state::component_resolver::ComponentResolver<'_>,
        intent: &native_framework::native_intent::IntentQuery,
        flags: u32,
        private_flags: i64,
        user_id: u32,
        filter_calling_uid: i32,
        query_may_be_filtered: bool,
        device_provisioned: &(dyn Fn() -> Result<bool, CallbackFailure> + Send + Sync),
        candidates: Vec<crate::native_package_state::component_resolver::ResolvedComponent>,
    ) -> binder::Result<Option<ExportedResolvedActivity>> {
        use crate::native_package_state::component_resolver::{ComponentQuery, MATCH_DEFAULT_ONLY,
            MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE, MATCH_DISABLED_COMPONENTS};
        use crate::native_package_state::manifest::ComponentKind;
        const NON_BROWSER_ONLY: i64 = 1;
        const NON_RESOLVER_ONLY: i64 = 2;
        let illegal = |message: String| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some(message));
        let snapshot = &computer.state;
        let selected_info = |component: crate::native_package_state::component_resolver::ResolvedComponent| {
            let application_resources = package_binder::application_resources_from_snapshot(
                snapshot, self, &component.package_name, user_id, filter_calling_uid)?;
            let original_info = component.application_info.as_ref().ok_or_else(|| illegal(
                "ActivityInfo ApplicationInfo constructor was not issued at resolution".to_owned()))?;
            if !original_info.get().initialize_generated(component.uid as i32,
                component.application_flags as i32,
                native_framework::native_application_info_client::GeneratedApplicationFields {
                    name: component.application_name.as_ref().map(|value| value.to_utf16_vec()),
                    package_name: component.application_package_name.to_utf16_vec(),
                    private_flags: component.application_private_flags as i32,
                    target_sdk_version: component.target_sdk_version,
                    enabled: component.application_enabled,
                    category: -1,
                    label_resource_id: component.application_label_resource_id as i32,
                    non_localized_label: component.application_non_localized_label.as_ref()
                        .map(|value| value.to_utf16_vec()),
                    icon_resource_id: component.application_icon_resource_id as i32,
                    resources: Some(application_resources.clone()),
                }) {
                return Err(illegal("ActivityInfo ApplicationInfo generation completed twice".to_owned()));
            }
            Ok(ExportedResolvedActivity { component, package_generation: snapshot.generation,
                application_resources })
        };
        if !resolve_intent_helper::needs_preferred_activity(&candidates) {
            return candidates.into_iter().next()
                .filter(|activity| private_flags & NON_BROWSER_ONLY == 0 || !activity.handles_all_web_data)
                .map(selected_info).transpose();
        }
        // ComputerEngine.findPreferredActivityInternal reads Settings only for a tied chooser,
        // after queryIntentActivities. No Package mLock or snapshot write guard is held here.
        let provisioned = device_provisioned()
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
        let user = snapshot.user_states.registry(user_id).ok_or_else(|| illegal(
            "Package preferred activity user disappeared from Computer".to_owned()))?;
        let setup_wizard = snapshot.setup_wizard_package.as_ref().and_then(Option::as_deref);
        let decision = resolve_intent_helper::choose_best_activity(
            &candidates, intent, user, flags & MATCH_DEFAULT_ONLY != 0, provisioned,
            setup_wizard, query_may_be_filtered,
        );
        let selected = self.apply_preferred_activity_decision(decision, user_id)?;
        let component = if let Some(component) = selected {
            if private_flags & NON_BROWSER_ONLY != 0 && component.handles_all_web_data {
                return Ok(None);
            }
            component
        } else {
            if private_flags & NON_RESOLVER_ONLY != 0
                || (private_flags & NON_BROWSER_ONLY != 0
                    && candidates.iter().all(|activity| activity.handles_all_web_data)) {
                return Ok(None);
            }
            // The original ResolveIntentHelper returns PMS.mResolveInfo when no preference wins.
            // That identity was established by the Package scan, not chosen by ATMS or a name
            // heuristic. Query its ActivityInfo on this same Computer snapshot.
            let component = snapshot.resolver_identity.as_ref()
                .and_then(resolve_intent_helper::ResolverIdentity::component)
                .ok_or_else(|| illegal("Package resolver identity is not initialized".to_owned()))?;
            resolver.query(&ComponentQuery {
                intent: native_framework::native_intent::IntentQuery { component: Some(component.clone()),
                    ..Default::default() },
                kind: ComponentKind::Activity,
                flags: flags | MATCH_DISABLED_COMPONENTS | MATCH_DIRECT_BOOT_AWARE
                    | MATCH_DIRECT_BOOT_UNAWARE,
                user_id, calling_uid: filter_calling_uid,
            }).into_iter().next().ok_or_else(|| illegal(
                "Package resolver ActivityInfo is absent from this Computer".to_owned()))?
        };
        selected_info(component).map(Some)
    }

    /// `createContextAsUser(callingUid.user).getPackageManager().getServiceInfo` for the exact
    /// component and both direct-Boot flags used by JobSchedulerStub.enforceValidJobRequest.
    /// Caller visibility is checked against the captured ingress UID before identity clearing;
    /// absence/filtered/disabled components return None for the Job owner to map to its original
    /// IllegalArgumentException. Package authority failures remain errors, never no-match.
    pub fn job_service_info_for_caller(
        &self,
        package: &str,
        class_name: &str,
        calling_uid: u32,
    ) -> Result<Option<JobServiceInfoForCaller>, String> {
        use crate::native_package_state::component_resolver::{
            ComponentQuery, ComponentResolver, IntentQuery, MATCH_DIRECT_BOOT_AWARE,
            MATCH_DIRECT_BOOT_UNAWARE, MATCH_INSTANT,
        };
        use crate::native_package_state::manifest::ComponentKind;

        let user_id = calling_uid / PER_USER_RANGE;
        let caller = i32::try_from(calling_uid)
            .map_err(|_| format!("Job caller UID {calling_uid} exceeds Android range"))?;
        let snapshot = self.snapshot.read()
            .map_err(|_| "Package snapshot read lock poisoned for Job service query".to_owned())?;
        if !snapshot.user_states.contains_user(user_id) { return Ok(None); }
        let manifests = snapshot.manifests.as_ref().ok_or_else(||
            "Package manifest authority unavailable for Job service query".to_owned())?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(||
            "Package AppsFilter authority unavailable for Job service query".to_owned())?;
        // Explicit getServiceInfo does not use queryIntentServices' instant-app result filter.
        // AppsFilter still applies the original caller-visible package/component policy.
        let query = ComponentQuery {
            intent: IntentQuery {
                component: Some(native_framework::native_intent::ComponentName::new(
                    package.to_owned(), class_name.to_owned())),
                ..Default::default()
            },
            kind: ComponentKind::Service,
            flags: MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE | MATCH_INSTANT,
            user_id,
            calling_uid: caller,
        };
        let result = ComponentResolver::new(
            &snapshot.settings, manifests, &snapshot.user_states, apps_filter)
            .query(&query).into_iter().next();
        let Some(service) = result else { return Ok(None); };
        let installed = snapshot.user_states.registry(user_id)
            .map_or(false, |state| state.state(package).installed);
        if snapshot.visibility_state.is_hidden_until_installed(package) && !installed {
            return Ok(None);
        }
        let uid = i32::try_from(service.uid)
            .map_err(|_| format!("Job service UID {} exceeds Android range", service.uid))?;
        Ok(Some(JobServiceInfoForCaller { uid, permission: service.permission }))
    }

    /// `JobStatus`'s post-clear-identity `AppGlobals.getPackageManager().getPackageUid` with
    /// flags=0. A missing or uninstalled source package returns -1 so JobStatus can apply its
    /// original calling-UID/service-package fallback; Package inconsistency is not disguised as
    /// absence. The lookup reads the same Package snapshot as service validation.
    pub fn job_source_package_uid(&self, package: &str, user_id: i32) -> Result<i32, String> {
        let user_id = u32::try_from(user_id)
            .map_err(|_| format!("negative Job source user {user_id}"))?;
        let snapshot = self.snapshot.read()
            .map_err(|_| "Package snapshot read lock poisoned for Job source UID".to_owned())?;
        package_uid_from_snapshot(&snapshot, package, user_id, true)?
            .map(|uid| i32::try_from(uid)
                .map_err(|_| format!("Job source UID {uid} exceeds Android range")))
            .transpose()
            .map(|uid| uid.unwrap_or(-1))
    }

    /// PMS.isFirstBoot: the constructor's Settings.readLPw outcome, not a fresh
    /// filesystem probe or an inference from this immutable snapshot's contents.
    /// Partial/test snapshots have no boot result and cannot claim a value.
    pub fn is_first_boot(&self) -> Result<bool, String> {
        self.snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for first-boot query".to_owned())?
            .first_boot
            .ok_or_else(|| "Package first-boot classification is not complete".to_owned())
    }

    /// The component branch of setEnabledSettingInternalLocked, up to the original instant
    /// installer refresh. Its caller must already hold the reentrant PMS mutation monitor and
    /// perform User/caller/component validation. A true result still requires the caller's
    /// installer refresh, persistence scheduling and PACKAGE_CHANGED dispatch; it is not an
    /// externally publishable setComponentEnabledSetting implementation by itself.
    pub fn set_component_override_after_access_check(
        &self,
        package_name: &str,
        class_name: &str,
        new_state: crate::native_package_state::user_state::ComponentEnabledState,
        user_id: u32,
    ) -> Result<bool, String> {
        self.mutation_lock.with_lock(|| {
            let changed = {
                let mut snapshot = self
                    .snapshot
                    .write()
                    .map_err(|_| "Package snapshot write lock poisoned".to_owned())?;
                if snapshot.settings.package(package_name).is_none() {
                    return Err(format!("Package setting disappeared for {package_name}"));
                }
                let next_generation = snapshot
                    .generation
                    .checked_add(1)
                    .ok_or_else(|| "Package snapshot generation overflow".to_owned())?;
                let user = snapshot
                    .user_states
                    .registry_mut(user_id)
                    .ok_or_else(|| format!("Package restrictions missing for user {user_id}"))?;
                let changed = user
                    .set_component_enabled_state(package_name, class_name, new_state)
                    .map_err(|error| error.to_string())?;
                // Publish an actual component-state mutation through the same Package snapshot.
                // Lazy allocation of empty Java user-state/ArraySet objects is not a second
                // Native component transition and does not advance ChangedPackagesTracker.
                if changed {
                    snapshot.generation = next_generation;
                    snapshot.on_computer_state_changed();
                }
                changed
            };
            if changed {
                #[cfg(target_os = "android")]
                native_framework::native_package_framework_cache::invalidate_package_info_cache()?;
                self.changed_packages
                    .update_sequence_number(package_name, &[user_id]);
            }
            Ok(changed)
        })
    }

    /// GET_PERMISSIONS-only `getPackageInfoInternalBody` / `generatePackageInfo` projection.
    /// This internal body is not a public/Binder access check: its caller must first perform
    /// the original User existence, updateFlagsForPackage and cross-user enforcement steps.
    /// `user_id` is the Context target user, never inferred from the Binder caller.
    pub(crate) fn declared_permissions_body_after_access_check(
        snapshot: &PackageSnapshot,
        package_name: &str,
        user_id: u32,
        filter_calling_uid: i32,
        users: &crate::native_user_client::UserSnapshotAuthority,
        permission_source: &dyn crate::native_permission_client::PackageInfoPermissionSource,
    ) -> Result<Option<PackageDeclaredPermissions>, String> {
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        let calling_uid = i32::try_from(caller.calling_uid())
            .map_err(|_| "Binder caller UID exceeds signed range".to_owned())?;
        let (package_name, external_name, mut declarations, requests, available) = {
            let package_name =
                snapshot.resolve_internal_package_name(package_name, None, calling_uid)?;
            // APEX containers live in the separate active_apex_manifests authority and are
            // excluded with these flags. APKs shipped inside an APEX remain ordinary packages.
            let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
                "Package manifest authority is incomplete for declared permissions".to_owned()
            })?;
            let Some(manifest) = manifests.package(&package_name) else { return Ok(None); };
            if snapshot.settings.package(&package_name).is_none() {
                return Ok(None);
            }
            if snapshot.filter_shared_library_metadata(
                &package_name,
                filter_calling_uid,
                user_id,
            )? {
                return Ok(None);
            }
            let visibility = snapshot.visibility().map_err(|error| error.to_string())?;
            if visibility
                .filter_app_access(&package_name, filter_calling_uid, user_id, false)
                .map_err(|error| error.to_string())?
            {
                return Ok(None);
            }
            // generatePackageInfo repeats the user and visibility checks before Permission.
            if !users.exists(user_id)? {
                return Ok(None);
            }
            let generation_caller = binder::ThreadState::get_calling_uid() as i32;
            if visibility
                .filter_app_access(&package_name, generation_caller, user_id, false)
                .map_err(|error| error.to_string())?
            {
                return Ok(None);
            }
            let declarations: Vec<_> = manifest
                .permission_definitions
                .iter()
                .map(|definition| PackagePermissionDeclaration {
                    name: definition.name.clone(),
                    group: definition.group.clone(),
                    flags: definition.flags,
                })
                .collect();
            let available = snapshot
                .user_states
                .is_available_for_installed_query(user_id, &package_name);
            let external_name = if manifest.static_shared_library_name.is_some() {
                manifest.manifest_package_name.clone()
            } else {
                manifest.package_name.clone()
            };
            (
                package_name,
                external_name,
                declarations,
                manifest.requested_permissions.names().to_vec(),
                available,
            )
        };
        // No Package lock survives into Permission: getGrantedPermissions re-enters Package
        // for current Settings facts. Neither callback may be skipped because generation will
        // later return null for an unavailable package, and their errors must propagate.
        if !declarations.is_empty() {
            let installed = permission_source.installed_permissions(&package_name)?;
            for declaration in &mut declarations {
                if installed.contains(&declaration.name) {
                    declaration.flags |= 0x4000_0000;
                }
            }
        }
        if !requests.is_empty() {
            permission_source.granted_permissions(&package_name, user_id)?;
        }
        if !available {
            return Ok(None);
        }
        Ok(Some(PackageDeclaredPermissions {
            package_name: external_name,
            permissions: (!declarations.is_empty()).then_some(declarations),
            requested_permissions: (!requests.is_empty()).then_some(requests),
        }))
    }

    /// PackageManagerInternal.getPackageStateInternal facts for Permission's granted-set read.
    /// This is not the installed-package/allowlist reconciliation projection: settings-only,
    /// uninstalled and unknown-user default states must still reach the Permission UID lookup.
    pub fn permission_grant_query_facts(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<(u32, bool)>, String> {
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        let calling_uid = i32::try_from(caller.calling_uid())
            .map_err(|_| "Binder caller UID exceeds signed range".to_owned())?;
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for granted permissions".to_owned()
        })?;
        let package_name =
            snapshot.resolve_internal_package_name(package_name, None, calling_uid)?;
        let Some(setting) = snapshot.settings.package(&package_name) else {
            return Ok(None);
        };
        Ok(Some((
            setting.app_id(),
            snapshot
                .user_states
                .state(user_id, &package_name)
                .unwrap_or_default()
                .instant_app,
        )))
    }

    /// Live PackageManager feature read used by ATMS `onSystemReady`.
    #[cfg(target_os = "android")]
    pub fn activity_task_manager_has_system_feature(
        &self,
        feature_name: &str,
    ) -> Result<bool, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for ATMS feature query".to_owned())?;
        Ok(snapshot.features.has(feature_name, 0))
    }

    /// PackageManager's recents ApplicationInfo UID query with disabled/uninstalled matching.
    #[cfg(target_os = "android")]
    pub fn activity_task_manager_application_uid_including_uninstalled_disabled(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<u32>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for ATMS recents query".to_owned())?;
        package_uid_from_snapshot(&snapshot, package_name, user_id, false)
    }

    /// Revalidates a post-install generation against Package's one live authority.
    ///
    /// The post-commit builder calls this only after the matching transaction has published.
    /// A stale or zero generation is rejected before any D03 envelope can be constructed.
    #[cfg(target_os = "android")]
    pub fn install_generation_is_current(&self, generation: u64) -> Result<bool, String> {
        if generation == 0 {
            return Ok(false);
        }
        Ok(self
            .snapshot
            .read()
            .map_err(|_| {
                "Package snapshot read lock poisoned for install generation revalidation".to_owned()
            })?
            .generation
            == generation)
    }

    /// Reads the active installer's current and past signer certificates from one live snapshot.
    ///
    /// An absent active package matches `PackageManagerInternal.getPackage()` returning null.
    /// An active package without its Package-owned Settings row is an authority failure, never a
    /// fabricated untrusted result.
    #[cfg(target_os = "android")]
    pub fn checksum_installer_signing(
        &self,
        package_name: &str,
    ) -> Result<Option<PackageChecksumInstallerSigning>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for APK checksums".to_owned())?;
        if snapshot.packages.package(package_name).is_none() {
            return Ok(None);
        }
        let setting = snapshot.settings.package(package_name).ok_or_else(|| {
            format!("active checksum installer {package_name:?} has no Package Settings record")
        })?;
        Ok(Some(PackageChecksumInstallerSigning {
            current: setting.current_signing_certificates().to_vec(),
            past: setting.past_signing_certificates().to_vec(),
        }))
    }

    /// Builds StorageManagerInternal's complete Package-side process-storage input under one
    /// live snapshot read lock.
    ///
    /// The returned rows include every known user crossed with every active Package setting,
    /// including uninstalled user rows and every package sharing an appId. No field is recovered
    /// from a UID, package-name convention, filesystem path, or Storage-owned state.
    fn process_storage_facts(&self) -> Result<PackageProcessStorageProjection, String> {
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for process-storage facts".to_owned()
        })?;
        package_process_storage_projection(&snapshot)
    }

    /// Returns whether `generation` still names Package's complete current snapshot.
    ///
    /// Callers must reject zero before adapting facts, and must re-pull the complete projection
    /// after `false`; mixing old package rows with a new generation is not permitted.
    fn process_storage_generation_is_current(&self, generation: u64) -> Result<bool, String> {
        if generation == 0 {
            return Ok(false);
        }
        Ok(self
            .snapshot
            .read()
            .map_err(|_| {
                "Package snapshot read lock poisoned for process-storage generation revalidation"
                    .to_owned()
            })?
            .generation
            == generation)
    }

    /// Reads API-34 `isSystemApp` facts for one integrity-verification batch from exactly one
    /// current Package snapshot.
    ///
    /// This is intentionally narrower than a Package snapshot export.  A package absent from the
    /// active `PackageRegistry` is not pre-installed, matching `Computer.getPackage()` returning
    /// null.  A partially reconstructed active package is an authority error rather than a
    /// fabricated `false` answer.
    pub fn integrity_current_package_facts(
        &self,
        package_names: &[String],
    ) -> Result<PackageIntegrityCurrentPackageFacts, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for integrity facts".to_owned())?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is incomplete for integrity verification".to_owned()
        })?;
        let mut preinstalled = BTreeMap::new();
        for package_name in package_names {
            if package_name.is_empty() {
                return Err("Package integrity facts received an empty package name".to_owned());
            }
            if preinstalled.contains_key(package_name) {
                return Err(format!(
                    "Package integrity facts received duplicate package {package_name:?}"
                ));
            }
            let package = snapshot.packages.package(package_name);
            let manifest = manifests.package(package_name);
            let is_preinstalled = match (package, manifest) {
                (None, None) => false,
                (Some(_), Some(_)) => snapshot
                    .settings
                    .package(package_name)
                    .ok_or_else(|| {
                        format!(
                            "active Package integrity package {package_name:?} has no Settings record"
                        )
                    })?
                    .is_system(),
                (Some(_), None) | (None, Some(_)) => {
                    return Err(format!(
                        "active Package integrity facts are incomplete for {package_name:?}"
                    ))
                }
            };
            preinstalled.insert(package_name.clone(), is_preinstalled);
        }
        Ok(PackageIntegrityCurrentPackageFacts {
            generation: snapshot.generation,
            preinstalled,
        })
    }

    /// Takes the exact live Package facts used by `VerifyingSession` for one verifier request.
    ///
    /// The caller supplies User's current direct-Boot state because Package does not own CE-key
    /// unlock. A stale generation is rejected instead of mixing the install candidate's frozen
    /// facts with a newer verifier/package receiver topology.
    #[cfg(target_os = "android")]
    pub fn apk_verifier_snapshot(
        &self,
        expected_generation: u64,
        candidate_package: &str,
        verifier_user_id: i32,
        direct_boot_unlocked: bool,
        required_verifier_override: Option<&[String]>,
        sufficient_package_names: &[String],
    ) -> Result<PackageApkVerifierSnapshot, String> {
        let verifier_user_id = u32::try_from(verifier_user_id)
            .map_err(|_| "Package APK verifier received a negative user ID".to_owned())?;
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for ordinary APK verification".to_owned()
        })?;
        if expected_generation == 0 || snapshot.generation != expected_generation {
            return Err(format!(
                "Package APK verifier snapshot changed from generation {expected_generation} to {}",
                snapshot.generation
            ));
        }
        if !snapshot.user_states.contains_user(verifier_user_id) {
            return Err(format!(
                "Package APK verifier references unknown user {verifier_user_id}"
            ));
        }
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is incomplete for ordinary APK verification".to_owned()
        })?;
        let user = snapshot
            .user_states
            .registry(verifier_user_id)
            .ok_or_else(|| format!("Package APK verifier lost user {verifier_user_id}"))?;
        let default_required_names = snapshot
            .required_verifier_packages
            .as_ref()
            .ok_or_else(|| "Package required-verifier authority is incomplete".to_owned())?;
        let required_names = required_verifier_override.unwrap_or(default_required_names);
        let mut required_verifiers = Vec::new();
        for package_name in required_names {
            if package_name.is_empty() {
                continue;
            }
            let Some(manifest) = manifests.package(package_name) else {
                // API-34 drops missing ADB-override candidates before deciding whether the
                // override is usable, and later drops missing default verifiers through
                // `isApplicationEffectivelyEnabled`.
                continue;
            };
            if snapshot.settings.package(package_name).is_none()
                || snapshot.packages.package(package_name).is_none()
            {
                continue;
            }
            if !user
                .is_application_enabled(package_name, manifest.application_enabled.unwrap_or(true))
            {
                continue;
            }
            let uid = package_uid_from_snapshot(&snapshot, package_name, verifier_user_id, true)?
                .and_then(|uid| i32::try_from(uid).ok())
                .unwrap_or(-1);
            required_verifiers.push(PackageApkRequiredVerifier {
                package_name: package_name.clone(),
                uid,
            });
        }

        let direct_boot_flags = crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_AWARE
            | if direct_boot_unlocked {
                crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_UNAWARE
            } else {
                0
            };
        let resolver = crate::native_package_state::component_resolver::ComponentResolver::new(
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            snapshot.apps_filter.as_ref().ok_or_else(|| {
                "Package AppsFilter is incomplete for APK verification".to_owned()
            })?,
        );
        let receivers = resolver
            .query(&crate::native_package_state::component_resolver::ComponentQuery {
                intent: crate::native_package_state::component_resolver::IntentQuery {
                    action: Some("android.intent.action.PACKAGE_NEEDS_VERIFICATION".to_owned()),
                    data: native_framework::native_intent::IntentData {
                        mime_type: Some("application/vnd.android.package-archive".to_owned()),
                        ..native_framework::native_intent::IntentData::default()
                    },
                    ..crate::native_package_state::component_resolver::IntentQuery::default()
                },
                kind: crate::native_package_state::manifest::ComponentKind::Receiver,
                flags: direct_boot_flags,
                user_id: verifier_user_id,
                calling_uid: 1_000,
            })
            .into_iter()
            .map(|receiver| {
                Ok(PackageApkVerifierReceiver {
                    package_name: receiver.package_name,
                    class_name: receiver.class_name,
                    uid: i32::try_from(receiver.uid).map_err(|_| {
                        "Package APK verifier receiver UID exceeds signed range".to_owned()
                    })?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;

        let mut sufficient_packages = Vec::with_capacity(sufficient_package_names.len());
        for package_name in sufficient_package_names {
            if package_name.is_empty() {
                return Err("Package APK sufficient verifier has an empty package name".to_owned());
            }
            let Some(setting) = snapshot.settings.package(package_name) else {
                continue;
            };
            if snapshot.packages.package(package_name).is_none() {
                continue;
            }
            let signing = package_signing_facts(&snapshot.settings, setting)?;
            let sole_signer_public_key_der = match signing.current_signing_certificates.as_slice() {
                [certificate_der] => openssl::x509::X509::from_der(certificate_der)
                    .ok()
                    .and_then(|certificate| certificate.public_key().ok())
                    .and_then(|public_key| public_key.public_key_to_der().ok()),
                _ => None,
            };
            sufficient_packages.push(PackageApkSufficientVerifierPackage {
                package_name: package_name.clone(),
                verifier_uid: i32::try_from(setting.app_id()).map_err(|_| {
                    format!("sufficient verifier {package_name:?} appId exceeds signed range")
                })?,
                sole_signer_public_key_der,
            });
        }
        Ok(PackageApkVerifierSnapshot {
            generation: snapshot.generation,
            candidate_exists: snapshot.settings.package(candidate_package).is_some(),
            required_verifiers,
            receivers,
            sufficient_packages,
        })
    }

    /// Executes App Integrity's exact `PackageManager.getPackagesForUid` projection against the
    /// live Package snapshot and the still-active Binder caller identity.
    ///
    /// App Integrity only invokes this for its rule-provider caller itself or, after its Handler
    /// clears identity, as system_server for installer/originating UIDs. Any other cross-user use
    /// fails closed rather than bypassing `IPackageManagerBase.enforceCrossUserOrProfilePermission`.
    pub fn app_integrity_packages_for_uid(
        &self,
        requested_uid: i32,
        calling_uid: i32,
    ) -> Result<Vec<String>, String> {
        let requested_uid = u32::try_from(requested_uid)
            .map_err(|_| "App Integrity requested a negative package UID".to_owned())?;
        let calling_uid = u32::try_from(calling_uid)
            .map_err(|_| "App Integrity has a negative Binder caller UID".to_owned())?;
        let requested_user_id = requested_uid / PER_USER_RANGE;
        let calling_user_id = calling_uid / PER_USER_RANGE;
        let calling_app_id = calling_uid % PER_USER_RANGE;
        if calling_user_id != requested_user_id && calling_uid != 0 && calling_app_id != 1_000 {
            return Err(format!(
                "App Integrity caller UID {calling_uid} cannot query packages for cross-user UID {requested_uid}"
            ));
        }
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for App Integrity packages-for-UID".to_owned()
        })?;
        if !snapshot.user_states.contains_user(requested_user_id) {
            return Ok(Vec::new());
        }
        let visibility = snapshot.visibility().map_err(|error| error.to_string())?;
        if visibility
            .caller(calling_uid as i32)
            .map_err(|error| error.to_string())?
            .is_instant_app()
        {
            return Ok(Vec::new());
        }
        let normalized_uid = if is_sdk_sandbox_uid(requested_uid as i32) {
            u32::try_from(
                snapshot
                    .uid_owners
                    .base_sdk_sandbox_uid()
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|_| "Package SDK sandbox owner UID is negative".to_owned())?
        } else {
            requested_uid
        };
        let app_id = normalized_uid % PER_USER_RANGE;
        let mut packages = Vec::new();
        for (package_name, setting) in snapshot.settings.packages_in_array_map_order() {
            if setting.app_id() == app_id
                && snapshot.packages.package(package_name).is_some()
                && snapshot
                    .user_states
                    .state(requested_user_id, package_name)
                    .map(|state| state.installed)
                    .unwrap_or(false)
                && !visibility
                    .filter_app_access(package_name, calling_uid as i32, requested_user_id, false)
                    .map_err(|error| error.to_string())?
            {
                packages.push(package_name.to_owned());
            }
        }
        Ok(packages)
    }

    /// Live Package half of `ApplicationInfo.isSystemApp` for App Integrity configuration.
    pub fn app_integrity_is_system_app(&self, package_name: &str) -> Result<bool, String> {
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for App Integrity system-app query".to_owned()
        })?;
        match (
            snapshot.packages.package(package_name),
            snapshot
                .manifests
                .as_ref()
                .and_then(|manifests| manifests.package(package_name)),
        ) {
            (None, None) => Ok(false),
            (Some(_), Some(_)) => snapshot
                .settings
                .package(package_name)
                .map(|setting| setting.is_system())
                .ok_or_else(|| {
                    format!(
                        "active App Integrity package {package_name:?} has no Package Settings row"
                    )
                }),
            _ => Err(format!(
                "active App Integrity package facts are incomplete for {package_name:?}"
            )),
        }
    }

    /// SHA-256 fingerprints of an active installer's current signer DER sequence.
    pub fn app_integrity_installer_certificate_hashes(
        &self,
        package_name: &str,
    ) -> Result<Option<Vec<String>>, String> {
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for App Integrity signer query".to_owned()
        })?;
        if snapshot.packages.package(package_name).is_none() {
            return Ok(None);
        }
        let setting = snapshot.settings.package(package_name).ok_or_else(|| {
            format!("active App Integrity installer {package_name:?} has no Package Settings row")
        })?;
        let signing = package_signing_facts(&snapshot.settings, setting)?;
        let hashes = signing
            .current_signing_certificates()
            .iter()
            .map(|certificate| {
                let digest = openssl::sha::sha256(certificate);
                let mut encoded = String::with_capacity(digest.len() * 2);
                for byte in digest {
                    use std::fmt::Write as _;
                    let _ = write!(encoded, "{byte:02X}");
                }
                encoded
            })
            .collect();
        Ok(Some(hashes))
    }

    /// Returns the API-34 runtime-permission restore fact derived from Package's persisted
    /// internal-volume version before the current boot transaction updated it.
    ///
    /// First boot and an existing Android R-or-newer database return `false`; an existing
    /// pre-R database returns `true`. A partial snapshot or an invalid/missing persisted version
    /// never becomes a host-selected default and instead blocks Permission boot.
    pub fn permission_upgrade_from_pre_r(&self) -> Result<bool, String> {
        self.snapshot
            .read()
            .map_err(|_| {
                "Package snapshot read lock poisoned for Permission upgrade query".to_owned()
            })?
            .permission_upgrade_from_pre_r
            .ok_or_else(|| {
                "Package boot snapshot has no persisted-version fact for Permission restore"
                    .to_owned()
            })
    }

    /// Records one `PackageManagerInternal.notifyPackageUse` timestamp under the PMS mutation
    /// monitor. Unknown packages are ignored, matching API 34.
    pub fn notify_package_use(&self, package_name: &str, reason: usize) -> Result<bool, String> {
        let time_millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| format!("Package usage wall clock precedes Unix epoch: {error}"))?
            .as_millis()
            .try_into()
            .map_err(|_| "Package usage wall clock exceeds i64 milliseconds".to_owned())?;
        self.notify_package_use_at(package_name, reason, time_millis)
    }

    /// Deterministic form used by the owner and tests; callers must supply wall-clock millis.
    pub fn notify_package_use_at(
        &self,
        package_name: &str,
        reason: usize,
        time_millis: i64,
    ) -> Result<bool, String> {
        self.mutation_lock.with_lock(|| {
            let snapshot = self
                .snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
            let mut usage = self
                .package_usage
                .lock()
                .map_err(|_| "Package usage lock poisoned".to_owned())?;
            usage.ensure_ready()?;
            usage.notify(&snapshot.settings, package_name, reason, time_millis)
        })
    }

    /// Reports whether API-34 package-usage history was loaded from its authoritative file.
    pub fn is_historical_package_usage_available(&self) -> Result<bool, String> {
        let usage = self
            .package_usage
            .lock()
            .map_err(|_| "Package usage lock poisoned".to_owned())?;
        usage.ensure_ready()?;
        Ok(usage.historical_available())
    }

    /// Schedules API-34's coalesced `WRITE_PACKAGE_LIST` token on PackageHandler.
    pub fn schedule_package_list_write(&self) -> Result<(), String> {
        let persistence = self
            .package_list_persistence
            .lock()
            .map_err(|_| "Package list persistence lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "Package list persistence is not attached".to_owned())?;
        self.mutation_lock.with_lock(|| persistence.schedule())
    }

    /// Runs one Package install transaction under the private API-34 `mInstallLock` analogue.
    ///
    /// This is public only for the sibling Package install crate; Integration must pass it as an
    /// opaque authority and never invoke it as a host-owned transaction boundary.
    pub fn with_install_lock<R>(&self, action: impl FnOnce() -> R) -> R {
        self.install_lock.with_lock(action)
    }

    /// Runs one unpublished Package generation under PMS's mutation monitor and snapshot write
    /// lock. The caller must already hold [`Self::with_install_lock`], preserving API-34 lock
    /// order without exposing either guard to Integration.
    #[cfg(target_os = "android")]
    pub fn with_install_snapshot_transaction<R>(
        &self,
        generation: u64,
        action: impl FnOnce(&mut PackageInstallSnapshotTransaction<'_>) -> Result<R, String>,
    ) -> Result<R, String> {
        if generation == 0 {
            return Err("Package install generation is zero".to_owned());
        }
        self.mutation_lock.with_lock(|| {
            let live = self
                .snapshot
                .write()
                .map_err(|_| "Package install snapshot write lock poisoned".to_owned())?;
            if generation <= live.generation {
                return Err(format!(
                    "Package install generation {generation} does not follow live generation {}",
                    live.generation
                ));
            }
            let mut working = live.clone();
            working.generation = generation;
            let mut transaction = PackageInstallSnapshotTransaction {
                package_property: self.package_property.clone(),
                live,
                working,
                generation,
                metadata_batch_identity: None,
                metadata_user_id: None,
                runtime_attempted: false,
                runtime_finalized: false,
                filesystem_commit_attempted: false,
                filesystem_committed: false,
                published: false,
            };
            action(&mut transaction)
        })
    }

    /// Reserves and runs the next unpublished Package generation under the same `mInstallLock`
    /// / mutation-monitor path as every other Package install.
    ///
    /// The generation is selected only after the live snapshot write guard is held.  An
    /// Integration caller therefore cannot race another Package mutation by reading a generation
    /// and later supplying a stale `current + 1` value.
    #[cfg(target_os = "android")]
    pub fn with_next_install_snapshot_transaction<R, E>(
        &self,
        action: impl FnOnce(&mut PackageInstallSnapshotTransaction<'_>) -> Result<R, E>,
    ) -> Result<R, E>
    where
        E: From<String>,
    {
        self.mutation_lock.with_lock(|| {
            let live = self
                .snapshot
                .write()
                .map_err(|_| E::from("Package install snapshot write lock poisoned".to_owned()))?;
            let generation = live
                .generation
                .checked_add(1)
                .filter(|generation| *generation != 0)
                .ok_or_else(|| E::from("Package install generation overflowed".to_owned()))?;
            let mut working = live.clone();
            working.generation = generation;
            let mut transaction = PackageInstallSnapshotTransaction {
                package_property: self.package_property.clone(),
                live,
                working,
                generation,
                metadata_batch_identity: None,
                metadata_user_id: None,
                runtime_attempted: false,
                runtime_finalized: false,
                filesystem_commit_attempted: false,
                filesystem_committed: false,
                published: false,
            };
            action(&mut transaction)
        })
    }

    /// Validates a Package name before User derives a filesystem or per-package restrictions key.
    pub fn user_validate_package_name(&self, package_name: &str) -> Result<(), String> {
        crate::native_package_state::manifest::validate_android_package_name(package_name)
            .map_err(|error| format!("invalid Android package name {package_name:?}: {error}"))
    }

    /// Resolves an installed package UID for UserManager's same-app restriction checks.
    pub fn user_package_uid(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<Option<u32>, String> {
        let user_id =
            u32::try_from(user_id).map_err(|_| format!("negative Android user ID {user_id}"))?;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        package_uid_from_snapshot(&snapshot, package_name, user_id, true)
    }

    /// Resolves the UID used by DevicePolicy `Owners` fanout.  This is a trusted process-local
    /// PackageManagerInternal read with `MATCH_ALL | MATCH_KNOWN_PACKAGES`: caller visibility and
    /// the per-user installed bit do not filter an otherwise live Package/Settings record.
    pub fn device_policy_owner_package_uid(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<Option<i32>, String> {
        let user_id = u32::try_from(user_id)
            .map_err(|_| format!("DevicePolicy received negative Android user ID {user_id}"))?;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for DevicePolicy".to_owned())?;
        package_uid_from_snapshot(&snapshot, package_name, user_id, false)?
            .map(|uid| {
                i32::try_from(uid)
                    .map_err(|_| format!("DevicePolicy owner UID {uid} exceeds Android range"))
            })
            .transpose()
    }

    /// Resolves the full installed UID used by DeviceIdle's package-based temporary allowlist.
    /// A missing package/user installation is the ordinary `NameNotFoundException` projection.
    pub fn device_idle_package_uid(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<Option<i32>, String> {
        let user_id = u32::try_from(user_id)
            .map_err(|_| format!("DeviceIdle received negative Android user ID {user_id}"))?;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for DeviceIdle".to_owned())?;
        package_uid_from_snapshot(&snapshot, package_name, user_id, true)?
            .map(|uid| {
                i32::try_from(uid)
                    .map_err(|_| format!("DeviceIdle package UID {uid} exceeds Android range"))
            })
            .transpose()
    }

    /// Implements DeviceIdle's `getApplicationInfo(..., MATCH_ANY_USER)` app-id lookup.
    pub fn device_idle_package_app_id_any_user(
        &self,
        package_name: &str,
    ) -> Result<Option<i32>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for DeviceIdle".to_owned())?;
        if snapshot.packages.package(package_name).is_none()
            || !snapshot.user_states.user_ids().any(|user_id| {
                snapshot
                    .user_states
                    .state(user_id, package_name)
                    .map(|state| state.installed)
                    .unwrap_or(false)
            })
        {
            return Ok(None);
        }
        snapshot
            .settings
            .package(package_name)
            .map(|setting| {
                i32::try_from(setting.app_id()).map_err(|_| {
                    format!("DeviceIdle package {package_name:?} appId exceeds Android range")
                })
            })
            .transpose()
    }

    /// Resolves a Package app-id only when its active setting is a system package.
    pub fn device_idle_system_package_app_id(
        &self,
        package_name: &str,
    ) -> Result<Option<i32>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for DeviceIdle".to_owned())?;
        if snapshot.packages.package(package_name).is_none() {
            return Ok(None);
        }
        snapshot
            .settings
            .package(package_name)
            .filter(|setting| setting.is_system())
            .map(|setting| {
                i32::try_from(setting.app_id()).map_err(|_| {
                    format!(
                        "DeviceIdle system package {package_name:?} appId exceeds Android range"
                    )
                })
            })
            .transpose()
    }

    /// Original PackageManagerInternal.filterAppAccess(uid, callingUid), from one
    /// snapped Computer. SettingBase membership, including uninstalled-with-data
    /// shared-user members, is not an installed ApplicationInfo enumeration.
    pub fn filter_app_access_uid(&self, uid: i32, calling_uid: i32)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        if crate::native_package_state::uid_state::is_sdk_sandbox_uid(uid) {
            if calling_uid == uid { return Ok(false); }
            // Preserve the API-34 ComputerEngine comparison as written, rather
            // than substituting a different caller predicate in this migration.
            let client_app_uid = uid.wrapping_sub(10_000);
            if client_app_uid == uid { return Ok(false); }
            return Ok(true);
        }
        let user_id = native_framework::native_user_handle::get_user_id(uid);
        let app_id = native_framework::native_user_handle::get_app_id(uid);
        let Ok(app_id) = u32::try_from(app_id) else { return Ok(true); };
        let computer = self.computer_snapshots.unfiltered(self).map_err(|message|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message)))?;
        let snapshot = &computer.state;
        let names: Vec<_> = snapshot.settings
            .active_package_names_for_app_id_in_membership_order(app_id).collect();
        let visibility = snapshot.visibility()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        if snapshot.settings.shared_user_name(app_id).is_none() {
            let Some(name) = names.first() else { return Ok(true); };
            return visibility.filter_app_access(name, calling_uid, user_id as u32, true)
                .map_err(CallbackFailure::new);
        }
        // SharedUserSetting first applies its package visibility predicate, then
        // applies the separate installed/hidden test. These read-only predicates
        // have no callbacks or mutation; no installed-only set is substituted.
        let mut filtered = true;
        for name in names.iter().rev() {
            if !visibility.filter_app_access(name, calling_uid, user_id as u32, false)
                .map_err(CallbackFailure::new)? {
                filtered = false;
                break;
            }
        }
        if filtered { return Ok(true); }
        if matches!(calling_uid, 0 | 1000 | 2000) { return Ok(false); }
        for name in names {
            if snapshot.user_states.state(user_id as u32, &name).unwrap_or_default().installed
                || snapshot.visibility_state.is_hidden_until_installed(&name) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Runs PackageManagerInternal's caller visibility filter for DeviceIdle Binder queries.
    pub fn device_idle_filter_app_access(
        &self,
        package_name: &str,
        calling_uid: i32,
        calling_user_id: i32,
    ) -> Result<bool, String> {
        let user_id = u32::try_from(calling_user_id).map_err(|_| {
            format!("DeviceIdle received negative calling user ID {calling_user_id}")
        })?;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for DeviceIdle".to_owned())?;
        snapshot
            .visibility()
            .map_err(|error| error.to_string())?
            .filter_app_access(package_name, calling_uid, user_id, true)
            .map_err(|error| error.to_string())
    }

    /// Returns the API-34 AppStandby boot cache input for system user 0.
    ///
    /// Package owns both halves of this projection: the installed system-package set selected by
    /// `HEADLESS_APP_CHECK_FLAGS` and MAIN/LAUNCHER component resolution with those same flags.
    /// AppStandby remains the owner of the resulting cache and its lifecycle.
    pub fn app_standby_headless_system_packages(&self) -> Result<Vec<String>, String> {
        use crate::native_package_state::component_resolver::{
            ComponentQuery, ComponentResolver, IntentQuery, MATCH_DIRECT_BOOT_AWARE,
            MATCH_DIRECT_BOOT_UNAWARE, MATCH_DISABLED_COMPONENTS, MATCH_SYSTEM_ONLY,
        };
        use crate::native_package_state::manifest::ComponentKind;

        const SYSTEM_USER: u32 = 0;
        const SYSTEM_UID: i32 = 1_000;
        let flags = MATCH_DIRECT_BOOT_AWARE
            | MATCH_DIRECT_BOOT_UNAWARE
            | MATCH_DISABLED_COMPONENTS
            | MATCH_SYSTEM_ONLY;
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for AppStandby headless cache".to_owned()
        })?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is incomplete for AppStandby headless cache".to_owned()
        })?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
            "Package AppsFilter is incomplete for AppStandby headless cache".to_owned()
        })?;
        let system_user = snapshot.user_states.registry(SYSTEM_USER).ok_or_else(|| {
            "Package system-user state is unavailable for AppStandby headless cache".to_owned()
        })?;

        let mut launcher_intent = IntentQuery {
            action: Some("android.intent.action.MAIN".to_owned()),
            ..IntentQuery::default()
        };
        launcher_intent
            .categories
            .insert("android.intent.category.LAUNCHER".to_owned());
        let launcher_packages = ComponentResolver::new(
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            apps_filter,
        )
        .query(&ComponentQuery {
            intent: launcher_intent,
            kind: ComponentKind::Activity,
            flags,
            user_id: SYSTEM_USER,
            calling_uid: SYSTEM_UID,
        })
        .into_iter()
        .map(|component| component.package_name)
        .collect::<BTreeSet<_>>();

        Ok(snapshot
            .settings
            .packages()
            .filter(|(package_name, setting)| {
                setting.is_system()
                    && snapshot.packages.package(package_name).is_some()
                    && manifests.package(package_name).is_some()
                    && system_user.state(package_name).installed
                    && !system_user.is_hidden(package_name)
                    && !launcher_packages.contains(*package_name)
            })
            .map(|(package_name, _)| package_name.to_owned())
            .collect())
    }

    /// Returns PackageManager's installed system packages for AppStandby's user-zero default
    /// initialization. This is the package-name projection of
    /// `getInstalledPackagesAsUser(MATCH_DISABLED_COMPONENTS, USER_SYSTEM)` followed by
    /// `ApplicationInfo.isSystemApp()`.
    pub fn app_standby_system_packages(&self) -> Result<Vec<String>, String> {
        const SYSTEM_USER: u32 = 0;
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for AppStandby system-package inventory".to_owned()
        })?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is incomplete for AppStandby system-package inventory"
                .to_owned()
        })?;
        let user = snapshot.user_states.registry(SYSTEM_USER).ok_or_else(|| {
            "Package system-user state is unavailable for AppStandby system-package inventory"
                .to_owned()
        })?;
        Ok(snapshot
            .settings
            .packages()
            .filter(|(package_name, setting)| {
                setting.is_system()
                    && snapshot.packages.package(package_name).is_some()
                    && manifests.package(package_name).is_some()
                    && user.state(package_name).installed
                    && !user.is_hidden(package_name)
            })
            .map(|(package_name, _)| package_name.to_owned())
            .collect())
    }

    /// Projects the complete active PackageState set consumed by
    /// `UserSystemPackageInstaller.getInstallablePackagesForUserType`. The order is Package's
    /// live ArrayMap order, and static-overlay/APEX facts come from the same reconciled snapshot;
    /// User does not rescan APK paths or infer system provenance.
    pub fn user_system_packages(&self) -> Result<Vec<UserSystemPackage>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for User system-package projection"
                .to_owned()
        })?;
        let apex_manifests = snapshot.active_apex_manifests.as_ref().ok_or_else(|| {
            "Package active-APEX authority is not complete for User system-package projection"
                .to_owned()
        })?;
        snapshot
            .settings
            .packages_in_array_map_order()
            .filter_map(|(package_name, setting)| {
                // Original forEachPackageState ignores null pkg and non-system settings before
                // reading overlay or APEX properties.
                if !setting.is_system() {
                    return None;
                }
                manifests
                    .package(package_name)
                    .or_else(|| apex_manifests.package(package_name))
                    .map(|manifest| (package_name, setting, manifest))
            })
            .map(|(package_name, setting, manifest)| {
                let static_overlay_target = if manifest.overlay_is_static {
                    Some(manifest.overlay_target.clone().ok_or_else(|| {
                        format!("static overlay package {package_name:?} has no overlay target")
                    })?)
                } else {
                    None
                };
                Ok(UserSystemPackage {
                    package_name: manifest.package_name.clone(),
                    manifest_package_name: manifest.manifest_package_name.clone(),
                    static_overlay_target,
                    is_system: setting.is_system(),
                    // AndroidPackage.isApex is the container flag, not APK-in-APEX provenance.
                    is_apex: apex_manifests.package(package_name).is_some(),
                })
            })
            .collect()
    }

    /// Package's real new-user install/restriction transaction has not been composed with its
    /// required AppData/installd, Permission, and broadcast phases. Refuse the User lifecycle
    /// call rather than fabricating installed state for a new user.
    pub fn user_create_new_user(
        &self,
        user_id: i32,
        _user_type_installable_packages: Option<&BTreeSet<String>>,
        _disallowed_packages: &[String],
    ) -> Result<(), String> {
        Err(format!(
            "Package createNewUser for user {user_id} is blocked: the Native Package AppData/installd, Permission reconciliation, and package-broadcast transaction has not been composed"
        ))
    }

    /// See [`Self::user_create_new_user`]; Package cannot acknowledge a User lifecycle event
    /// until its PackageInstaller/permission/app-data transaction exists.
    pub fn user_on_new_user_created(
        &self,
        user_id: i32,
        _converted_from_pre_created: bool,
    ) -> Result<(), String> {
        Err(format!(
            "Package onNewUserCreated for user {user_id} is blocked: Native Package user-lifecycle transaction is not composed"
        ))
    }

    /// Cross-profile intent filters are Package resolver state. They remain fail-closed until
    /// the D03 resolver mutation/broadcast transaction is wired to this owner.
    pub fn user_add_default_cross_profile_intent_filter(
        &self,
        source_user_id: i32,
        target_user_id: i32,
        _filter: &impl std::fmt::Debug,
        _flags: u32,
    ) -> Result<(), String> {
        Err(format!(
            "Package default cross-profile filter {source_user_id}->{target_user_id} is blocked: Native resolver mutation/broadcast authority is not composed"
        ))
    }

    /// Non-device fixtures have no Android installd authority.
    #[cfg(not(target_os = "android"))]
    pub fn user_reconcile_apps_data(&self, user_id: i32, _flags: i32, _migrate: bool)
        -> Result<(), String> {
        Err(format!("Package reconcileAppsData for user {user_id} requires Android authorities"))
    }

    /// User cleanup spans Package restrictions, app data, Keystore, Permission, and code/data
    /// transactions. It must remain fail-closed until those Package owner phases are composed.
    pub fn user_cleanup_user(&self, user_id: i32) -> Result<(), String> {
        Err(format!(
            "Package cleanupUser for user {user_id} is blocked: Native Package removal/AppData/Keystore transaction is not composed"
        ))
    }

    /// Projects one installed Package record for Permission under the live Package snapshot.
    ///
    /// `None` is an ordinary unknown/uninstalled package result.  A missing reconciled manifest
    /// for an otherwise active record is a Package readiness failure and is never turned into an
    /// empty Permission package.
    pub fn permission_package_snapshot(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<PackagePermissionSnapshot>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        package_permission_snapshot(&snapshot, package_name, user_id, true)
    }

    /// The narrow `PackageInfo`/`ApplicationInfo` fact set consumed solely by the API-34
    /// PermissionPolicy adapter.
    ///
    /// Keep this separate from the broader Permission raw snapshot: PermissionPolicy only needs
    /// the live package/user identity, manifest target SDK, requested-permission order, and the
    /// two manifest legacy-storage declarations. It must not be made dependent on unrelated
    /// signing, APEX, PermissionController, or disabled-system-package facts.
    #[cfg(target_os = "android")]
    pub(crate) fn permission_policy_package_for_user(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<PackagePermissionPolicyPackageSnapshot>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        permission_policy_package_for_user(&snapshot, package_name, user_id)
    }

    /// Package Settings identity for a live PermissionPolicy grant read.
    #[cfg(target_os = "android")]
    pub fn permission_policy_package_app_id(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<u32>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        Ok(permission_policy_package_state(&snapshot, package_name, user_id)?
            .map(|(_, _, app_id)| app_id))
    }

    /// Returns Package's final reconciled boot scan order for PermissionPolicy's all-package
    /// pass. The order is never reconstructed from an index or name sort.
    #[cfg(target_os = "android")]
    pub(crate) fn permission_policy_package_names_in_scan_order(
        &self,
    ) -> Result<Vec<String>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        permission_policy_package_names_in_scan_order(&snapshot)
    }

    /// Returns `Computer.getSharedUserPackagesForPackage` names in the Settings-owned shared
    /// member order. The queried package need not be installed for the selected user.
    #[cfg(target_os = "android")]
    pub(crate) fn permission_policy_shared_uid_package_names_for_package(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Vec<String>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        permission_policy_shared_uid_package_names_for_package(&snapshot, package_name, user_id)
    }

    /// Returns the complete `PackageManager.getPackagesForUid` name union without selecting an
    /// arbitrary representative package.
    #[cfg(target_os = "android")]
    pub(crate) fn permission_policy_package_names_for_uid(
        &self,
        uid: u32,
    ) -> Result<Vec<String>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        permission_policy_package_names_for_uid(&snapshot, uid)
    }

    /// Mirrors the policy receiver's `PackageManagerInternal.getPackage(uid) != null` presence
    /// test without exposing that first-package selection to callers.
    #[cfg(target_os = "android")]
    pub(crate) fn permission_policy_has_package_for_uid(&self, uid: u32) -> Result<bool, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        permission_policy_has_package_for_uid(&snapshot, uid)
    }

    /// Returns the one complete Package/User snapshot user sequence consumed by Settings'
    /// synchronous runtime-permission recovery.  It is intentionally not a User registry copy;
    /// the caller only borrows this live list during the unpublished Package boot transaction.
    #[cfg(target_os = "android")]
    pub(crate) fn permission_policy_runtime_permissions_user_ids(
        &self,
    ) -> Result<Vec<u32>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let user_ids = snapshot.user_states.user_ids().collect::<Vec<_>>();
        if user_ids.is_empty() {
            return Err(
                "Package Settings runtime-permissions recovery has no validated Android users"
                    .to_owned(),
            );
        }
        Ok(user_ids)
    }

    /// Returns the live Package publication generation for one synchronous Settings
    /// runtime-permission recovery transaction. The caller must acknowledge this same generation
    /// after applying its document and before exposing an upgrade-needed result.
    #[cfg(target_os = "android")]
    pub(crate) fn permission_policy_runtime_permissions_generation(&self) -> Result<u64, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if snapshot.generation == 0 {
            return Err(
                "Package runtime-permissions recovery cannot use unpublished generation zero"
                    .to_owned(),
            );
        }
        Ok(snapshot.generation)
    }

    /// Resolves the actual scanned PermissionController package version and the already
    /// validated PackagePartitions fingerprint after per-user Settings recovery.
    ///
    /// This mirrors `PackageManagerService`'s `setPermissionControllerVersion(
    /// getPackageInfo(requiredPermissionController).getLongVersionCode())` handoff.  It accepts
    /// no product package name or host-provided build fingerprint.
    #[cfg(target_os = "android")]
    pub(crate) fn permission_policy_runtime_permissions_boot_facts(
        &self,
    ) -> Result<
        permission_policy_projection::PackagePermissionPolicyRuntimePermissionsBootFacts,
        String,
    > {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let user_ids = snapshot.user_states.user_ids().collect::<Vec<_>>();
        if user_ids.is_empty() {
            return Err(
                "Package Settings runtime-permissions recovery has no validated Android users"
                    .to_owned(),
            );
        }
        let permission_controller_package = snapshot
            .required_permission_controller_package
            .as_deref()
            .ok_or_else(|| "Package PermissionController authority is incomplete".to_owned())?;
        let setting = snapshot
            .settings
            .package(permission_controller_package)
            .ok_or_else(|| {
                format!(
                    "resolved PermissionController {permission_controller_package:?} has no Package setting"
                )
            })?;
        let record = snapshot
            .packages
            .package(permission_controller_package)
            .ok_or_else(|| {
                format!(
                    "resolved PermissionController {permission_controller_package:?} has no active Package record"
                )
            })?;
        if record.app_id() != setting.app_id() {
            return Err(format!(
                "resolved PermissionController {permission_controller_package:?} has registry appId {} but Settings appId {}",
                record.app_id(),
                setting.app_id()
            ));
        }
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for PermissionController version".to_owned()
        })?;
        let manifest = manifests.package(permission_controller_package).ok_or_else(|| {
            format!(
                "resolved PermissionController {permission_controller_package:?} has no reconciled Package manifest"
            )
        })?;
        if setting.version_code() != manifest.version_code {
            return Err(format!(
                "resolved PermissionController {permission_controller_package:?} has Settings version {} but manifest version {}",
                setting.version_code(),
                manifest.version_code
            ));
        }
        let package_partitions_fingerprint = snapshot
            .settings
            .internal_version()
            .and_then(|version| version.partition_fingerprint)
            .filter(|fingerprint| !fingerprint.is_empty())
            .ok_or_else(|| {
                "validated Package snapshot has no PackagePartitions fingerprint for runtime-permissions"
                    .to_owned()
            })?;
        Ok(
            permission_policy_projection::PackagePermissionPolicyRuntimePermissionsBootFacts::new(
                user_ids,
                snapshot.generation,
                package_partitions_fingerprint,
                manifest.version_code,
            ),
        )
    }

    /// Captures one generation-bound Package identity request for Permission's grant projection.
    #[cfg(target_os = "android")]
    pub(crate) fn permission_policy_runtime_permissions_grant_state_request(
        &self,
        user_id: u32,
    ) -> Result<permission_policy_projection::PackageRuntimePermissionGrantStateRequest, String>
    {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if !snapshot.user_states.contains_user(user_id) {
            return Err(format!(
                "Package Settings runtime-permissions recovery references unknown user {user_id}"
            ));
        }
        let identities = permission_policy_runtime_permission_identities(&snapshot)?;
        let upgrade_from_pre_r = snapshot.permission_upgrade_from_pre_r.ok_or_else(|| {
            "Package Settings has no original pre-scan SDK recovery fact".to_owned()
        })?;
        permission_policy_projection::PackageRuntimePermissionGrantStateRequest::new(
            user_id,
            snapshot.generation,
            identities,
            upgrade_from_pre_r,
        )
    }

    /// Revalidates the exact Package generation after a Permission callback and before Package
    /// acknowledges recovery or stages a physical write.
    #[cfg(target_os = "android")]
    pub(crate) fn permission_policy_runtime_permissions_assert_generation(
        &self,
        expected_generation: u64,
    ) -> Result<(), String> {
        let actual_generation = self.permission_policy_runtime_permissions_generation()?;
        if actual_generation == expected_generation {
            Ok(())
        } else {
            Err(format!(
                "Package runtime-permissions generation changed from {expected_generation} to {actual_generation}"
            ))
        }
    }

    /// Takes one coherent, raw Package projection for a Permission owner operation.
    ///
    /// This is the only multi-fact Package entry point Permission should use when it needs a
    /// target package together with boot scan order, `KnownPackages`, platform signing, or APEX
    /// provenance. Every field is assembled while the same live snapshot read lock is held, so
    /// Permission cannot accidentally cross a Package snapshot replacement through sequential
    /// narrow calls. `target_package_name = None` is useful for boot reconciliation; an unknown
    /// or uninstalled target has the same `None` result as `permission_package_snapshot`.
    pub fn permission_raw_snapshot(
        &self,
        target_package_name: Option<&str>,
        target_user_id: u32,
    ) -> Result<PackagePermissionRawSnapshot, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let target_package = target_package_name
            .map(|package_name| {
                package_permission_snapshot(&snapshot, package_name, target_user_id, true)
            })
            .transpose()?
            .flatten();
        package_permission_raw_snapshot(&snapshot, target_user_id, target_package)
    }

    /// Reads the winning Settings LegacyPermissionSettings registry before the scan starts.
    #[cfg(target_os = "android")]
    pub fn legacy_permission_records(&self, trees: bool) -> Result<Vec<PackageLegacyPermissionRecord>, String> {
        Ok(self.snapshot.read().map_err(|_| "Package snapshot read lock poisoned".to_owned())?
            .settings.legacy_permission_records(trees))
    }

    /// Original Settings.readPermissionsState modern-document handoff. The raw legacy parser
    /// writes the same transient states synchronously at its original item boundaries instead.
    #[cfg(target_os = "android")]
    pub(crate) fn record_boot_legacy_permission_document(&self, user_id: u32,
        document: &native_permission_persistence::RuntimePermissionsDocument) -> Result<(), String> {
        self.mutation_lock.with_lock(|| {
            let mut state = self.snapshot.write().map_err(|_| "Package snapshot write lock poisoned".to_owned())?;
            let upgrade_from_pre_r = state.permission_upgrade_from_pre_r.unwrap_or(false);
            let packages: Vec<_> = state.settings.packages_in_array_map_order()
                .map(|(name, setting)| (name.to_owned(), setting.has_shared_user())).collect();
            let convert = |records: &[RuntimePermissionRecord]| records.iter().map(|record|
                crate::native_package_state::settings::PackageLegacyPermissionGrant {
                    name: record.name().map(str::to_owned), granted: record.is_granted(), flags: record.flags(),
                }).collect();
            for (name, shared) in packages {
                let records = document.package_permissions().get(&name);
                if records.is_some() { state.settings.mark_legacy_install_permissions_fixed(&name); }
                let missing = records.is_none() && !shared && !upgrade_from_pre_r;
                if missing {
                    native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "PackageManager",
                        &format!("Missing permission state for package {name} on user {user_id}"));
                }
                // PackageSetting's nonshared legacy state is irrelevant once it uses a SharedUser.
                if !shared {
                    state.settings.record_legacy_permission_state(
                        crate::native_package_state::settings::PackageLegacyPermissionOwner::Package(name), user_id,
                        records.map(|records| convert(records)), missing);
                }
            }
            let shared_users: Vec<_> = state.settings.shared_users()
                .map(|(_, name)| name.to_owned()).collect();
            for name in shared_users {
                let records = document.shared_user_permissions().get(&name);
                let missing = records.is_none() && !upgrade_from_pre_r;
                if missing {
                    native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "PackageManager",
                        &format!("Missing permission state for shared user: {name}"));
                }
                state.settings.record_legacy_permission_state(
                    crate::native_package_state::settings::PackageLegacyPermissionOwner::SharedUser(name), user_id,
                    records.map(|records| convert(records)), missing);
            }
            // These are original transient read fields, not a new published Package generation.
            Ok(())
        })
    }

    /// Original readLegacyPermissionStateTEMP iteration: Settings ArrayMap outer, real Users
    /// inner. Permission receives no parsed placeholder and applies into its one current store.
    #[cfg(target_os = "android")]
    pub fn legacy_uid_permission_states(&self) -> Result<Vec<PackageLegacyUidPermissionState>, String> {
        let state = self.snapshot.read().map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let mut result = Vec::new();
        for (name, setting) in state.settings.packages_in_array_map_order() {
            if setting.has_shared_user() && state.settings.shared_user_name(setting.app_id()).is_none() {
                native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "PackageManager",
                    &format!("Missing shared user for package: {name}"));
                continue;
            }
            for user_id in state.user_states.user_ids() {
                let (install_permissions_fixed, legacy) = state.settings.legacy_uid_permission_state(name, user_id)?;
                result.push(PackageLegacyUidPermissionState { package_name: name.to_owned(),
                    app_id: setting.app_id(), user_id, install_permissions_fixed, missing: legacy.missing,
                    permissions: legacy.permissions.into_iter().map(|permission|
                        RuntimePermissionRecord::from_nullable_name(permission.name, permission.granted, permission.flags)).collect() });
            }
        }
        Ok(result)
    }

    /// Projects the first active Package returned by API-34 `Computer.getPackage(uid)`.
    ///
    /// This is deliberately the narrow legacy single-package view: it uses the same persisted
    /// `SharedUserSetting.mPackages` membership order as `getPackagesForUid`, then selects the
    /// first active package just as `Computer.getPackage(int)` does.  Policy consumers which
    /// must reason about all members must use [`Self::permission_packages_for_uid`] instead of
    /// treating this selection as a UID-to-package identity rule.
    pub fn permission_package_snapshot_for_uid(
        &self,
        uid: u32,
    ) -> Result<Option<PackagePermissionSnapshot>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        Ok(permission_packages_for_uid(&snapshot, uid)?
            .into_iter()
            .next())
    }

    /// Returns every installed Package in an appId/shared-UID in API-34
    /// `SharedUserSetting.mPackages` membership order.
    ///
    /// Settings restores that membership from persisted `<package>` traversal order, which is
    /// distinct from `Computer.getPackageStates()`'s `ArrayMap` order.  The returned values are
    /// freshly projected from the one live Package snapshot and never become a Permission-side
    /// copy of the union.
    pub fn permission_packages_for_app_id(
        &self,
        app_id: u32,
        user_id: u32,
    ) -> Result<Vec<PackagePermissionSnapshot>, String> {
        if app_id >= PER_USER_RANGE {
            return Err(format!(
                "Package appId {app_id} is outside Android's appId range"
            ));
        }
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        permission_packages_for_app_id(&snapshot, app_id, user_id)
    }

    /// Returns all installed Package members of one complete Android UID without selecting one
    /// representative package.
    ///
    /// This mechanically follows `Computer.getPackagesForUid`: retain the caller's user,
    /// normalize only an SDK-sandbox appId through Package's real SDK-sandbox owner mapping, and
    /// then enumerate the complete settings-owned membership in persisted order.  It is the
    /// required source for shared-UID policy decisions; callers must not infer a package name
    /// from the UID.
    pub fn permission_packages_for_uid(
        &self,
        uid: u32,
    ) -> Result<Vec<PackagePermissionSnapshot>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        permission_packages_for_uid(&snapshot, uid)
    }

    /// Returns API-34 `Computer.getSharedUserPackagesForPackage` from one Package setting and
    /// user. The queried package may itself be absent for that user; source still returns any
    /// installed shared-UID siblings.
    ///
    /// Both the membership test and every returned package are read under one Package snapshot,
    /// so a caller cannot combine a pre-mutation package identity with post-mutation shared-UID
    /// members. A non-shared or absent package returns the original empty result.
    pub fn permission_shared_uid_packages_for_package(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Vec<PackagePermissionSnapshot>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        permission_shared_uid_packages_for_package(&snapshot, package_name, user_id)
    }

    /// Returns all installed Package records for one real Android user in Package map order.
    pub fn permission_installed_packages(
        &self,
        user_id: u32,
    ) -> Result<Vec<PackagePermissionSnapshot>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if !snapshot.user_states.contains_user(user_id) {
            return Ok(Vec::new());
        }
        let mut packages = Vec::new();
        for (package_name, _) in snapshot.settings.packages_in_array_map_order() {
            if let Some(package) =
                package_permission_snapshot(&snapshot, package_name, user_id, true)?
            {
                packages.push(package);
            }
        }
        Ok(packages)
    }

    /// Returns `PackageManagerInternal.filterAppAccess` for the original calling UID and target
    /// user.  No Permission-side visibility approximation is allowed.
    pub fn permission_filter_app_access(
        &self,
        package_name: &str,
        calling_uid: u32,
        user_id: u32,
    ) -> Result<bool, String> {
        let calling_uid = i32::try_from(calling_uid)
            .map_err(|_| format!("Binder calling UID {calling_uid} exceeds Android range"))?;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for Permission visibility".to_owned()
        })?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
            "Package AppsFilter authority is not complete for Permission visibility".to_owned()
        })?;
        PackageVisibility::new(
            &snapshot.packages,
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            &snapshot.uid_owners,
            apps_filter,
            &snapshot.visibility_state,
        )
        .filter_app_access(package_name, calling_uid, user_id, true)
        .map_err(|error| error.to_string())
    }

    /// Returns the fresh, system-server-visible replacement package set for
    /// `PackageManagerService.notifyPackagesReplacedReceived`.
    ///
    /// API 34 evaluates `Computer.shouldFilterApplication` for the real system-server Binder
    /// identity before it consumes pending no-kill install observers.  The caller passes only the
    /// original package names; this method takes one current Package snapshot and retains neither
    /// that snapshot nor the result after the call.
    #[cfg(target_os = "android")]
    pub fn packages_visible_for_replaced_received(
        &self,
        package_names: &[String],
    ) -> Result<Vec<String>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let caller = snapshot
            .core_query_caller(1000)
            .map_err(|error| format!("derive system Package visibility caller: {error}"))?;
        let mut selected = Vec::new();
        let mut seen = BTreeSet::new();
        for package_name in package_names {
            if package_name.is_empty() {
                return Err("Package replacement notification has an empty package name".to_owned());
            }
            if seen.insert(package_name.clone())
                && snapshot
                    .including_uninstalled_visible(package_name, &caller)
                    .map_err(|error| {
                        format!("filter replacement package {package_name:?}: {error}")
                    })?
            {
                selected.push(package_name.clone());
            }
        }
        Ok(selected)
    }

    /// Resolves the Package-owned name for a PermissionChecker attribution UID.
    pub fn permission_checker_package_name_for_uid(
        &self,
        uid: u32,
    ) -> Result<Option<String>, String> {
        let user_id = uid / PER_USER_RANGE;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if !snapshot.user_states.contains_user(user_id) {
            return Ok(None);
        }
        match snapshot.packages.name_for_uid(uid) {
            AppIdName::Package(package_name) => {
                Ok(
                    package_uid_from_snapshot(&snapshot, package_name, user_id, true)?
                        .map(|_| package_name.to_owned()),
                )
            }
            // A shared UID is an Android UID identity, not a package name. Attribution callers
            // must provide their real package name, which is then checked by package_uid().
            AppIdName::Shared(_) | AppIdName::AmbiguousSharedUid | AppIdName::Unknown => Ok(None),
        }
    }

    /// Looks up an installed package's full UID using the same Package snapshot as Permission's
    /// package/visibility query.
    pub fn permission_package_uid(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<u32>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        package_uid_from_snapshot(&snapshot, package_name, user_id, true)
    }

    /// Returns whether any installed member of this UID's Package appId is an instant app.
    pub fn permission_checker_instant_app_for_uid(&self, uid: u32) -> Result<bool, String> {
        let user_id = uid / PER_USER_RANGE;
        let app_id = uid % PER_USER_RANGE;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if !snapshot.user_states.contains_user(user_id) {
            return Ok(false);
        }
        Ok(snapshot
            .packages
            .packages_for_app_id(app_id)
            .iter()
            .any(|package_name| {
                snapshot.packages.package(package_name).is_some()
                    && snapshot.settings.package(package_name).is_some()
                    && snapshot
                        .user_states
                        .state(user_id, package_name)
                        .map(|state| state.installed && state.instant_app)
                        .unwrap_or(false)
            }))
    }

    /// Returns the manifest target SDK for one installed package/user pair.
    pub fn permission_package_target_sdk(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<i32>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if package_uid_from_snapshot(&snapshot, package_name, user_id, true)?.is_none() {
            return Ok(None);
        }
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for LegacyPermission target SDK".to_owned()
        })?;
        manifests
            .package(package_name)
            .map(|manifest| manifest.target_sdk_version)
            .ok_or_else(|| {
                format!(
                    "active package {package_name:?} has no reconciled LegacyPermission manifest"
                )
            })
            .map(Some)
    }

    /// Returns the complete final active Package scan order for the one Permission boot pass.
    /// The result cannot fall back to a name-indexed snapshot enumeration.
    pub fn permission_boot_packages_in_scan_order(
        &self,
    ) -> Result<Vec<PackagePermissionSnapshot>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        permission_boot_packages_in_scan_order(&snapshot)
    }

    /// Resolves the installed privileged PermissionController exactly through Package component
    /// resolution; it never names a product-specific controller package.
    pub fn permission_controller_app_id(&self) -> Result<u32, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        permission_controller_app_id(&snapshot)
    }

    /// Returns the exact Package-owned AOSP `KnownPackages` names used by Permission's raw
    /// protection-flag inputs. The query always uses the system-user semantics used by
    /// `PermissionManagerServiceImpl`; Package does not convert membership into a grant.
    pub fn permission_known_package_names(
        &self,
        known_package: PackageKnownPackage,
    ) -> Result<Vec<String>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        permission_known_package_names(&snapshot, known_package)
    }

    /// Returns the platform package's signing lineage for the AOSP signature/capability check.
    /// The platform identity remains Package-owned and is read under the same live snapshot as
    /// the requesting package's signing facts.
    pub fn permission_platform_signing_facts(&self) -> Result<PackageSigningFacts, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        permission_platform_signing_facts(&snapshot)
    }

    /// Returns active apexd provenance for one current package. `None` is the authoritative
    /// non-APEX result; a partial Package snapshot is rejected rather than guessed from paths.
    pub fn permission_package_active_apex(
        &self,
        package_name: &str,
    ) -> Result<Option<PackageApexFacts>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if snapshot.settings.package(package_name).is_none()
            || snapshot.packages.package(package_name).is_none()
        {
            return Ok(None);
        }
        snapshot
            .package_apex_facts
            .as_ref()
            .ok_or_else(|| {
                "Package active-APEX scan authority is not complete for Permission query".to_owned()
            })
            .map(|facts| facts.get(package_name).cloned())
    }

    /// Runs `PackageManagerInternal.writeSettings(async)` through `PackageHandler` on Package's
    /// API-34 `PackageManager` ServiceThread.
    pub fn write_permission_settings(&self, async_write: bool) -> Result<(), CallbackFailure> {
        let persistence = (|| -> Result<_, String> { self
            .settings_persistence
            .lock()
            .map_err(|_| "Package settings persistence lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "Package settings persistence is not attached; Permission settings write is blocked"
                    .to_owned()
            }) })().map_err(|error| crate::native_package_state::package_list::JournalFailure::from(error).into_callback_failure())?;
        persistence.write(async_write)
            .map_err(crate::native_package_state::package_list::JournalFailure::into_callback_failure)
    }

    fn runtime_permission_writer(
        &self,
    ) -> Result<Arc<dyn settings_persistence::RuntimePermissionsWriter>, String> {
        // PMI retains the Package authority, not a constructor-time Settings projection.
        // Release the attachment locks before calling the writer back into Permission.
        let settings = self
            .settings_persistence
            .lock()
            .map_err(|_| "Package settings persistence lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "Package settings persistence is not attached".to_owned())?;
        settings.runtime_permissions_writer()
    }

    /// Delegates a per-user asynchronous write to the existing Settings runtime writer.
    pub fn schedule_runtime_permissions_write(&self, user_id: u32) -> Result<(), String> {
        self.runtime_permission_writer()?.schedule(user_id)
    }

    /// Delegates a synchronous user write without retaining a Settings construction snapshot.
    pub fn write_runtime_permissions_sync(&self, user_id: u32) -> Result<(), CallbackFailure> {
        self.runtime_permission_writer().map_err(|error| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, error)))?.write_sync(user_id)
    }

    /// Uses Settings' existing recovery transaction and acknowledgment.
    pub fn ensure_runtime_permissions_recovered(&self, user_id: u32) -> Result<(), CallbackFailure> {
        self.runtime_permission_writer().map_err(|error| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, error)))?.ensure_recovered(user_id)
    }

    /// Uses Settings' existing cancellation, metadata removal and file cleanup.
    pub fn cancel_runtime_permissions_user(&self, user_id: u32) -> Result<(), String> {
        self.runtime_permission_writer()?.cancel_user(user_id)
    }

    /// Binds the original Permission registry before its boot reconciliation can write Settings.
    pub fn attach_legacy_permissions_source(
        &self,
        source: Arc<dyn PackageLegacyPermissionsSource>,
    ) -> Result<(), String> {
        let persistence = self
            .settings_persistence
            .lock()
            .map_err(|_| "Package settings persistence lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "Package settings persistence is not attached".to_owned())?;
        persistence.attach_legacy_permissions_source(source)
    }

    /// Connects Settings to the original User and Permission authorities before reconciliation.
    pub fn attach_settings_derived_sources(
        &self,
        users: crate::native_user_client::UserSnapshotAuthority,
        permission_gids: &Arc<dyn activity_manager_consumer::ActivityManagerPermissionGidSource>,
    ) -> Result<(), String> {
        let package_list = self
            .package_list_persistence
            .lock()
            .map_err(|_| "Package list persistence lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "Package list persistence is not attached".to_owned())?;
        let restrictions = self
            .restrictions_persistence
            .lock()
            .map_err(|_| "Package restrictions persistence lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "Package restrictions persistence is not attached".to_owned())?;
        let settings = self
            .settings_persistence
            .lock()
            .map_err(|_| "Package settings persistence lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "Package settings persistence is not attached".to_owned())?;
        package_list.attach_live_sources(users.clone(), permission_gids)?;
        settings.attach_derived_writers(users, package_list, restrictions)
    }

    /// Runs DomainVerification's `scheduleWriteSettings()` edge through Package's existing
    /// coalesced global-settings writer. Domain state remains in the attached participant.
    pub fn write_domain_verification_settings(&self) -> Result<(), String> {
        let persistence = self
            .settings_persistence
            .lock()
            .map_err(|_| "Package settings persistence lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "Package settings persistence is not attached; DomainVerification settings write is blocked"
                    .to_owned()
            })?;
        // The sole DomainVerification edge is scheduleWriteSettings: it only
        // queues the existing PackageHandler, which owns the unchecked exit.
        persistence.schedule_write()
    }

    /// Adds one reference-counted PackageFreezer entry after confirming the active Package
    /// setting. The caller performs AMS process killing after this method returns, preserving the
    /// API-34 order of publishing frozen state before force-stop.
    pub fn freeze_package(&self, package_name: &str) -> Result<PackageFreezeGuard, String> {
        if package_name.is_empty() {
            return Err("cannot freeze an empty package name".to_owned());
        }
        self.with_install_lock(|| {
            self.mutation_lock.with_lock(|| {
                let snapshot = self
                    .snapshot
                    .read()
                    .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
                if snapshot.settings.package(package_name).is_none() {
                    return Err(format!("cannot freeze unknown package {package_name:?}"));
                }
                drop(snapshot);

                let mut frozen = self
                    .frozen_packages
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let count = frozen.get(package_name).copied().unwrap_or_default();
                let next = count
                    .checked_add(1)
                    .ok_or_else(|| format!("PackageFreezer count overflow for {package_name:?}"))?;
                frozen.insert(package_name.to_owned(), next);
                Ok(PackageFreezeGuard {
                    package_name: package_name.to_owned(),
                    mutation_lock: self.mutation_lock.clone(),
                    frozen_packages: Arc::clone(&self.frozen_packages),
                    closed: false,
                })
            })
        })
    }

    /// Lock-free PackageManager snapshot query used by AMS while holding its process lock.
    pub fn is_package_frozen(&self, package_name: &str) -> bool {
        self.frozen_packages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(package_name)
            .copied()
            .unwrap_or_default()
            > 0
    }

    /// Returns the persisted PackagePartitions fingerprint of the fully validated snapshot.
    ///
    /// The production restore path has already compared this value with the mounted image before
    /// publishing the authority, so consumers do not independently recompute OTA state.
    pub fn package_partitions_fingerprint(&self) -> Result<String, String> {
        self.snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?
            .settings
            .internal_version()
            .and_then(|version| version.partition_fingerprint)
            .filter(|fingerprint| !fingerprint.is_empty())
            .ok_or_else(|| {
                "validated Package snapshot has no PackagePartitions fingerprint".to_owned()
            })
    }
}

/// Pending Package install observer that requests the no-kill replacement acknowledgement.
///
/// PackageInstaller supplies the real install-result callback when it creates the request; this
/// Package registry only implements PMS's one-shot `mNoKillInstallObservers.remove(package)`
/// ownership and never interprets Installer session state.
#[cfg(target_os = "android")]
pub trait PackageSystemDataLoaderNoKillInstallObserver: Send + Sync + 'static {
    /// Delivers the already-owned install result after replacement processing reaches the app.
    fn on_package_replaced_received(&self, package_name: &str) -> Result<(), String>;
}

/// One PackageInstaller-issued, single-use observer capability for a completed install leaf.
///
/// Integration mechanically projects
/// `PackageInstallerNoKillInstallObserverRegistration` into this Package-owned input. Package
/// retains only the session, user, generation, package name, and callback needed by PMS's
/// `mNoKillInstallObservers`; installer and original-installer identities remain with
/// PackageInstaller. Consuming this value without registering it drops the callback, which is
/// required for failed, non-replacement, kill, and abandoned leaves.
#[cfg(target_os = "android")]
pub struct PackageInstallNoKillObserverCapability {
    session_id: i32,
    user_id: i32,
    generation: u64,
    package_name: String,
    observer: Arc<dyn PackageSystemDataLoaderNoKillInstallObserver>,
}

#[cfg(target_os = "android")]
impl PackageInstallNoKillObserverCapability {
    /// Creates the Package projection of one frozen PackageInstaller leaf capability.
    pub fn new(
        session_id: i32,
        user_id: i32,
        generation: u64,
        package_name: String,
        observer: Arc<dyn PackageSystemDataLoaderNoKillInstallObserver>,
    ) -> Result<Self, String> {
        if user_id < 0 {
            return Err("Package no-kill observer capability has a negative user id".to_owned());
        }
        if package_name.is_empty() {
            return Err("Package no-kill observer capability has an empty package name".to_owned());
        }
        Ok(Self {
            session_id,
            user_id,
            generation,
            package_name,
            observer,
        })
    }
}

/// Package-owned outcome of one leaf at the API-34 post-install boundary.
///
/// The real Package install or staged-restore effect constructs this only after its mutation and
/// durable settings work have succeeded or failed, and before it hands a successful replacement
/// to the D03 replacement broadcast path. `effective_kill_app` is the Package effect's final
/// decision; it must not be inferred from PackageInstaller's requested flags.
#[cfg(target_os = "android")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallPostInstallLeaf {
    session_id: i32,
    user_id: i32,
    package_name: Option<String>,
    succeeded: bool,
    replacing: bool,
    effective_kill_app: bool,
}

#[cfg(target_os = "android")]
impl PackageInstallPostInstallLeaf {
    /// Creates one actual Package post-install or post-restore leaf outcome.
    pub fn new(
        session_id: i32,
        user_id: i32,
        package_name: Option<String>,
        succeeded: bool,
        replacing: bool,
        effective_kill_app: bool,
    ) -> Result<Self, String> {
        if user_id < 0 {
            return Err("Package post-install leaf has a negative user id".to_owned());
        }
        if package_name.as_deref() == Some("") {
            return Err("Package post-install leaf has an empty package name".to_owned());
        }
        Ok(Self {
            session_id,
            user_id,
            package_name,
            succeeded,
            replacing,
            effective_kill_app,
        })
    }

    fn requires_no_kill_observer(&self) -> Result<bool, String> {
        if !(self.succeeded && self.replacing && !self.effective_kill_app) {
            return Ok(false);
        }
        if self.package_name.is_none() {
            return Err(format!(
                "successful replacement leaf {} has no package name",
                self.session_id
            ));
        }
        Ok(true)
    }

    fn pending_kill_package_name(&self) -> Result<Option<&str>, String> {
        if !(self.succeeded && self.replacing && self.effective_kill_app) {
            return Ok(None);
        }
        self.package_name.as_deref().map(Some).ok_or_else(|| {
            format!(
                "successful kill replacement leaf {} has no package name",
                self.session_id
            )
        })
    }
}

/// Exact pending-leaf IDs Package must copy into PackageInstaller's `InstallCompletion`.
///
/// The returned IDs are only those for which Package inserted an observer and accepted the
/// PackageHandler fallback. Integration must copy this slice verbatim to
/// `InstallCompletion::pending_no_kill_observer_session_ids`; it must not add requested,
/// failed, replacement-with-kill, or abandoned leaf IDs.
#[cfg(target_os = "android")]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PackageInstallNoKillObserverRegistrationResult {
    registered_leaf_session_ids: Vec<i32>,
}

#[cfg(target_os = "android")]
impl PackageInstallNoKillObserverRegistrationResult {
    /// Returns the exact observer-backed leaf session IDs in Package post-install order.
    pub fn registered_leaf_session_ids(&self) -> &[i32] {
        &self.registered_leaf_session_ids
    }
}

/// Package's sole post-install registrar for PackageInstaller no-kill observer capabilities.
///
/// A PackageInstaller effects adapter calls this after the Package install/restore mutation has
/// produced every leaf outcome and before it invokes D03's replacement broadcast effect. The
/// registrar is intentionally not a PackageInstaller session authority and retains no session
/// graph; it owns only PMS's one-shot observer map and its PackageHandler fallback.
#[cfg(target_os = "android")]
pub trait PackageInstallNoKillObserverRegistrar: Send + Sync + 'static {
    /// Consumes candidate capabilities and registers only successful replacements whose effective
    /// Package kill decision is false, returning exactly the registered leaf IDs.
    fn register_no_kill_install_observer(
        &self,
        post_install_leaves: &[PackageInstallPostInstallLeaf],
        capabilities: Vec<PackageInstallNoKillObserverCapability>,
    ) -> Result<PackageInstallNoKillObserverRegistrationResult, String>;
}

/// A prepared API-34 `mPendingKillInstallObservers` group.
///
/// Preparation reserves every successful kill-replacement package and schedules its exact
/// PackageHandler fallback before D03 can accept replacement broadcasts. The install adapter
/// arms the one aggregate completion only after D03 accepts the complete broadcast batch.
#[cfg(target_os = "android")]
pub struct PackageInstallPendingKillRegistration {
    inner: Arc<PackageSystemDataLoaderRemovalPackageCallbacksInner>,
    generation: u64,
    package_names: Vec<String>,
    group: Arc<PendingKillInstallObserverGroup>,
    armed: bool,
}

#[cfg(target_os = "android")]
impl PackageInstallPendingKillRegistration {
    /// Retains the successful install completion until every package is acknowledged or times out.
    pub fn arm(mut self, completion: Box<dyn FnOnce() + Send>) {
        self.armed = true;
        self.group.arm(completion);
    }
}

#[cfg(target_os = "android")]
impl Drop for PackageInstallPendingKillRegistration {
    fn drop(&mut self) {
        if self.armed {
            return;
        }
        if let Err(error) = self
            .inner
            .cancel_pending_kill_generation(self.generation, &self.package_names)
        {
            log::error!(
                "Package: failed to cancel unarmed pending-kill observer generation {}: {}",
                self.generation,
                error
            );
        }
    }
}

/// Package's sole API-34 `mPendingKillInstallObservers` registrar.
///
/// This authority is deliberately separate from [`PackageInstallNoKillObserverRegistrar`]. It
/// retains only successful replacement leaves whose final Package decision kills the app, and
/// completes them from AMS's uninstall callback or the fixed one-second PackageHandler fallback.
#[cfg(target_os = "android")]
pub trait PackageInstallPendingKillObserverRegistrar: Send + Sync + 'static {
    /// Reserves one atomic install's eligible packages before replacement broadcast dispatch.
    fn prepare_pending_kill_install_observers(
        &self,
        post_install_leaves: &[PackageInstallPostInstallLeaf],
    ) -> Result<Option<PackageInstallPendingKillRegistration>, String>;
}

/// Narrow invalidation endpoint for framework `UserPackage`'s client cache.
///
/// The cache's storage stays with its framework-client owner. Package invokes this exact endpoint
/// after its PackageList observers, mirroring `PackageManagerService.notifyPackageRemoved`.
#[cfg(target_os = "android")]
pub trait PackageSystemDataLoaderUserPackageCacheInvalidator: Send + Sync + 'static {
    /// Removes one `(user, package)` cache entry.
    fn remove_from_cache(&self, user_id: u32, package_name: &str) -> Result<(), String>;
}

#[cfg(target_os = "android")]
struct PackageSystemDataLoaderRemovalPackageCallbacksInner {
    snapshot_authority: PackageSnapshotAuthority,
    package_observers: package_observer::PackageObserverHelper,
    no_kill_install_observers: Mutex<BTreeMap<String, PendingNoKillInstallObserver>>,
    deferred_no_kill_install_observer_handler: TypedHandler<DeferredNoKillInstallObserverEvent>,
    pending_kill_install_observers: Mutex<BTreeMap<String, PendingKillInstallObserver>>,
    next_pending_kill_generation: Mutex<u64>,
    pending_kill_install_observer_handler: TypedHandler<PendingKillInstallObserverEvent>,
    user_package_cache_invalidator:
        Mutex<Option<Arc<dyn PackageSystemDataLoaderUserPackageCacheInvalidator>>>,
}

/// API-34's `DEFERRED_NO_KILL_INSTALL_OBSERVER_DELAY_MS`.
///
/// This is the fixed `PackageHandler` fallback for a no-kill replacement acknowledgement, not a
/// Package readiness, retry, or policy timeout.
#[cfg(target_os = "android")]
const DEFERRED_NO_KILL_INSTALL_OBSERVER_DELAY_MILLIS: u64 = 500;

/// API-34's `DEFERRED_PENDING_KILL_INSTALL_OBSERVER_DELAY_MS`.
#[cfg(target_os = "android")]
const DEFERRED_PENDING_KILL_INSTALL_OBSERVER_DELAY_MILLIS: u64 = 1_000;

/// One entry retained in PMS's `mNoKillInstallObservers` equivalent.
#[cfg(target_os = "android")]
struct PendingNoKillInstallObserver {
    session_id: i32,
    generation: u64,
    observer: Arc<dyn PackageSystemDataLoaderNoKillInstallObserver>,
}

/// PackageHandler payload for API-34's deferred no-kill acknowledgement fallback.
#[cfg(target_os = "android")]
struct DeferredNoKillInstallObserverEvent {
    package_name: String,
    session_id: i32,
    generation: u64,
}

/// One independent entry in PMS's `mPendingKillInstallObservers` equivalent.
#[cfg(target_os = "android")]
struct PendingKillInstallObserver {
    generation: u64,
    group: Arc<PendingKillInstallObserverGroup>,
}

/// One native atomic-install completion shared by its pending kill-replacement leaves.
#[cfg(target_os = "android")]
struct PendingKillInstallObserverGroup {
    state: Mutex<PendingKillInstallObserverGroupState>,
}

#[cfg(target_os = "android")]
struct PendingKillInstallObserverGroupState {
    remaining_packages: BTreeSet<String>,
    completion: Option<Box<dyn FnOnce() + Send>>,
}

#[cfg(target_os = "android")]
impl PendingKillInstallObserverGroup {
    fn new(package_names: &[String]) -> Self {
        Self {
            state: Mutex::new(PendingKillInstallObserverGroupState {
                remaining_packages: package_names.iter().cloned().collect(),
                completion: None,
            }),
        }
    }

    fn acknowledge(&self, package_name: &str) {
        let completion = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.remaining_packages.remove(package_name);
            state
                .remaining_packages
                .is_empty()
                .then(|| state.completion.take())
                .flatten()
        };
        if let Some(completion) = completion {
            completion();
        }
    }

    fn arm(&self, completion: Box<dyn FnOnce() + Send>) {
        let completion = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.remaining_packages.is_empty() {
                Some(completion)
            } else {
                state.completion = Some(completion);
                None
            }
        };
        if let Some(completion) = completion {
            completion();
        }
    }
}

/// PackageHandler payload for an AMS acknowledgement or the one-second fallback.
#[cfg(target_os = "android")]
struct PendingKillInstallObserverEvent {
    package_name: String,
    expected_generation: Option<u64>,
}

/// The sole Package-owned PackageSender observer endpoint.
///
/// It has no AMS state and takes a fresh `PackageSnapshotAuthority` read for each found-process
/// replacement acknowledgement. It owns API-34's separate no-kill and pending-kill registries
/// and their PackageHandler fallbacks. Observer callbacks are always invoked outside Package
/// registry locks.
#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct PackageSystemDataLoaderRemovalPackageCallbacksEndpoint {
    inner: Arc<PackageSystemDataLoaderRemovalPackageCallbacksInner>,
}

#[cfg(target_os = "android")]
impl PackageSystemDataLoaderRemovalPackageCallbacksEndpoint {
    fn new(snapshot_authority: PackageSnapshotAuthority, package_handler: &Handler) -> Self {
        Self {
            inner: Arc::new_cyclic(
                |weak: &Weak<PackageSystemDataLoaderRemovalPackageCallbacksInner>| {
                    let no_kill_weak = weak.clone();
                    let dispatcher: Arc<
                        dyn TypedEventDispatcher<DeferredNoKillInstallObserverEvent>,
                    > = Arc::new(move |event: DeferredNoKillInstallObserverEvent| {
                        let Some(inner) = no_kill_weak.upgrade() else {
                            return;
                        };
                        if let Err(error) = inner.notify_deferred_no_kill_install_observer(event) {
                            log::error!(
                                "Package: deferred no-kill install observer acknowledgement failed: {error}"
                            );
                        }
                    });
                    let pending_kill_weak = weak.clone();
                    let pending_kill_dispatcher: Arc<
                        dyn TypedEventDispatcher<PendingKillInstallObserverEvent>,
                    > = Arc::new(move |event: PendingKillInstallObserverEvent| {
                        let Some(inner) = pending_kill_weak.upgrade() else {
                            return;
                        };
                        inner.notify_pending_kill_install_observer(event);
                    });
                    PackageSystemDataLoaderRemovalPackageCallbacksInner {
                        snapshot_authority,
                        package_observers: package_observer::PackageObserverHelper::default(),
                        no_kill_install_observers: Mutex::new(BTreeMap::new()),
                        deferred_no_kill_install_observer_handler: package_handler
                            .typed(dispatcher),
                        pending_kill_install_observers: Mutex::new(BTreeMap::new()),
                        next_pending_kill_generation: Mutex::new(0),
                        pending_kill_install_observer_handler: package_handler
                            .typed(pending_kill_dispatcher),
                        user_package_cache_invalidator: Mutex::new(None),
                    }
                },
            ),
        }
    }

    /// Original getPackageList: snapshot names first, create a distinct wrapper, then register.
    pub fn get_package_list(
        &self,
        observer: Option<Arc<dyn PackageListObserver>>,
    ) -> Result<Arc<PackageList>, String> {
        let names = self.inner.snapshot_authority.package_list_names()?;
        let register = observer.is_some();
        let list = Arc::new(PackageList::new(names, observer));
        if register {
            self.inner.package_observers.add(list.clone());
        }
        Ok(list)
    }

    /// Original removePackageListObserver removes this wrapper identity, not the consumer.
    pub fn remove_package_list_observer(&self, list: &Arc<PackageList>) {
        self.inner.package_observers.remove(list);
    }

    /// Registers only the eligible PackageInstaller leaf capabilities at the Package post-install
    /// boundary and returns the exact IDs which must remain pending in `InstallCompletion`.
    ///
    /// Callers must invoke this after the real Package install/restore result is known and before
    /// replacement broadcast dispatch. The method consumes every capability even when its leaf is
    /// ineligible, so failed, new-install, kill, and abandoned paths cannot leave an observer.
    pub fn register_no_kill_install_observer(
        &self,
        post_install_leaves: &[PackageInstallPostInstallLeaf],
        capabilities: Vec<PackageInstallNoKillObserverCapability>,
    ) -> Result<PackageInstallNoKillObserverRegistrationResult, String> {
        let registrations =
            prepare_no_kill_install_observer_registrations(post_install_leaves, capabilities)?;
        if registrations.is_empty() {
            return Ok(PackageInstallNoKillObserverRegistrationResult::default());
        }

        let mut pending =
            self.inner.no_kill_install_observers.lock().map_err(|_| {
                "Package no-kill install-observer registry lock poisoned".to_owned()
            })?;
        for (package_name, registration) in &registrations {
            if let Some(existing) = pending.get(package_name) {
                return Err(format!(
                    "Package no-kill observer for {package_name:?} is still pending for session {} generation {}; refusing session {} generation {}",
                    existing.session_id,
                    existing.generation,
                    registration.session_id,
                    registration.generation
                ));
            }
        }

        // Schedule before exposing the map entries while holding the same map lock. A handler
        // that is already due cannot consume a partially registered entry; if it rejects a post,
        // none of this call's capabilities enter the map.
        for (package_name, registration) in &registrations {
            self.inner
                .deferred_no_kill_install_observer_handler
                .send_delayed(
                    DeferredNoKillInstallObserverEvent {
                        package_name: package_name.clone(),
                        session_id: registration.session_id,
                        generation: registration.generation,
                    },
                    DEFERRED_NO_KILL_INSTALL_OBSERVER_DELAY_MILLIS,
                    MessageOptions::default(),
                )
                .map_err(|error| {
                    format!(
                        "PackageHandler rejected deferred no-kill observer for {package_name:?}: {error}"
                    )
                })?;
        }

        let registered_leaf_session_ids = registrations
            .iter()
            .map(|(_, registration)| registration.session_id)
            .collect();
        for (package_name, registration) in registrations {
            pending.insert(package_name, registration);
        }
        Ok(PackageInstallNoKillObserverRegistrationResult {
            registered_leaf_session_ids,
        })
    }

    /// Reserves the independent pending-kill map entries and their one-second fallbacks.
    pub fn prepare_pending_kill_install_observers(
        &self,
        post_install_leaves: &[PackageInstallPostInstallLeaf],
    ) -> Result<Option<PackageInstallPendingKillRegistration>, String> {
        let mut package_names = Vec::new();
        let mut seen_packages = BTreeSet::new();
        for leaf in post_install_leaves {
            let Some(package_name) = leaf.pending_kill_package_name()? else {
                continue;
            };
            if !seen_packages.insert(package_name.to_owned()) {
                return Err(format!(
                    "Package post-install result repeated pending-kill package {package_name:?}"
                ));
            }
            package_names.push(package_name.to_owned());
        }
        if package_names.is_empty() {
            return Ok(None);
        }

        let generation = {
            let mut next = self
                .inner
                .next_pending_kill_generation
                .lock()
                .map_err(|_| "Package pending-kill generation lock poisoned".to_owned())?;
            *next = next
                .checked_add(1)
                .filter(|generation| *generation != 0)
                .ok_or_else(|| "Package pending-kill generation space exhausted".to_owned())?;
            *next
        };
        let group = Arc::new(PendingKillInstallObserverGroup::new(&package_names));
        let mut pending = self
            .inner
            .pending_kill_install_observers
            .lock()
            .map_err(|_| {
                "Package pending-kill install-observer registry lock poisoned".to_owned()
            })?;
        for package_name in &package_names {
            if let Some(existing) = pending.get(package_name) {
                return Err(format!(
                    "Package pending-kill observer for {package_name:?} is still pending in generation {}; refusing generation {generation}",
                    existing.generation
                ));
            }
        }
        for package_name in &package_names {
            self.inner
                .pending_kill_install_observer_handler
                .send_delayed(
                    PendingKillInstallObserverEvent {
                        package_name: package_name.clone(),
                        expected_generation: Some(generation),
                    },
                    DEFERRED_PENDING_KILL_INSTALL_OBSERVER_DELAY_MILLIS,
                    MessageOptions::default(),
                )
                .map_err(|error| {
                    format!(
                        "PackageHandler rejected deferred pending-kill observer for {package_name:?}: {error}"
                    )
                })?;
        }
        for package_name in &package_names {
            pending.insert(
                package_name.clone(),
                PendingKillInstallObserver {
                    generation,
                    group: Arc::clone(&group),
                },
            );
        }
        drop(pending);
        Ok(Some(PackageInstallPendingKillRegistration {
            inner: Arc::clone(&self.inner),
            generation,
            package_names,
            group,
            armed: false,
        }))
    }

    /// Attaches the one real framework `UserPackage` cache invalidator.
    pub fn attach_user_package_cache_invalidator(
        &self,
        invalidator: Arc<dyn PackageSystemDataLoaderUserPackageCacheInvalidator>,
    ) -> Result<(), String> {
        let mut slot = self
            .inner
            .user_package_cache_invalidator
            .lock()
            .map_err(|_| "Package UserPackage cache invalidator lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err(
                "Package UserPackage cache invalidator was attached more than once".to_owned(),
            );
        }
        *slot = Some(invalidator);
        Ok(())
    }

    fn cache_invalidator(
        &self,
    ) -> Result<Arc<dyn PackageSystemDataLoaderUserPackageCacheInvalidator>, String> {
        self.inner
            .user_package_cache_invalidator
            .lock()
            .map_err(|_| "Package UserPackage cache invalidator lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "Package removed-observer endpoint is blocked until the real UserPackage cache invalidator attaches"
                    .to_owned()
            })
    }

    fn ensure_ready(&self) -> Result<(), String> {
        self.cache_invalidator().map(|_| ())
    }
}

#[cfg(target_os = "android")]
impl PackageSystemDataLoaderRemovalPackageCallbacksInner {
    fn notify_deferred_no_kill_install_observer(
        &self,
        event: DeferredNoKillInstallObserverEvent,
    ) -> Result<(), String> {
        let observer = {
            let mut pending = self.no_kill_install_observers.lock().map_err(|_| {
                "Package no-kill install-observer registry lock poisoned".to_owned()
            })?;
            let matching = pending.get(&event.package_name).map_or(false, |entry| {
                entry.session_id == event.session_id && entry.generation == event.generation
            });
            matching
                .then(|| pending.remove(&event.package_name))
                .flatten()
                .map(|entry| entry.observer)
        };
        let Some(observer) = observer else {
            return Ok(());
        };
        observer.on_package_replaced_received(&event.package_name)
    }

    fn notify_pending_kill_install_observer(&self, event: PendingKillInstallObserverEvent) {
        let observer = {
            let mut pending = self
                .pending_kill_install_observers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let matching = pending.get(&event.package_name).map_or(false, |entry| {
                event
                    .expected_generation
                    .map_or(true, |generation| entry.generation == generation)
            });
            matching
                .then(|| pending.remove(&event.package_name))
                .flatten()
        };
        if let Some(observer) = observer {
            observer.group.acknowledge(&event.package_name);
        }
    }

    fn cancel_pending_kill_generation(
        &self,
        generation: u64,
        package_names: &[String],
    ) -> Result<(), String> {
        let mut pending = self.pending_kill_install_observers.lock().map_err(|_| {
            "Package pending-kill install-observer registry lock poisoned".to_owned()
        })?;
        for package_name in package_names {
            if pending
                .get(package_name)
                .map_or(false, |entry| entry.generation == generation)
            {
                pending.remove(package_name);
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "android")]
fn prepare_no_kill_install_observer_registrations(
    post_install_leaves: &[PackageInstallPostInstallLeaf],
    capabilities: Vec<PackageInstallNoKillObserverCapability>,
) -> Result<Vec<(String, PendingNoKillInstallObserver)>, String> {
    let mut seen_leaf_sessions = BTreeSet::new();
    for leaf in post_install_leaves {
        if !seen_leaf_sessions.insert(leaf.session_id) {
            return Err(format!(
                "Package post-install result repeated leaf session {}",
                leaf.session_id
            ));
        }
    }

    let mut capabilities_by_session = BTreeMap::new();
    for capability in capabilities {
        let session_id = capability.session_id;
        if capabilities_by_session
            .insert(session_id, capability)
            .is_some()
        {
            return Err(format!(
                "PackageInstaller repeated no-kill observer capability for session {session_id}"
            ));
        }
    }

    let mut registrations = Vec::new();
    let mut seen_packages = BTreeSet::new();
    for leaf in post_install_leaves {
        let Some(capability) = capabilities_by_session.remove(&leaf.session_id) else {
            continue;
        };
        if !leaf.requires_no_kill_observer()? {
            // This consumes the capability without retaining an observer for every ineligible
            // leaf: failure, non-replacement, effective-kill, and abandon are all absent from
            // the API-34 `mNoKillInstallObservers` map.
            continue;
        }
        if capability.user_id != leaf.user_id {
            return Err(format!(
                "Package no-kill observer session {} changed user from {} to {}",
                leaf.session_id, capability.user_id, leaf.user_id
            ));
        }
        let package_name = leaf
            .package_name
            .as_deref()
            .expect("eligible Package post-install leaf has a package name");
        if capability.package_name != package_name {
            return Err(format!(
                "Package no-kill observer session {} changed package from {:?} to {:?}",
                leaf.session_id, capability.package_name, package_name
            ));
        }
        if !seen_packages.insert(package_name.to_owned()) {
            return Err(format!(
                "Package post-install result repeated no-kill package {package_name:?}"
            ));
        }
        registrations.push((
            package_name.to_owned(),
            PendingNoKillInstallObserver {
                session_id: capability.session_id,
                generation: capability.generation,
                observer: capability.observer,
            },
        ));
    }

    if let Some(session_id) = capabilities_by_session.keys().next() {
        return Err(format!(
            "PackageInstaller supplied no-kill observer capability for absent Package leaf {session_id}"
        ));
    }
    Ok(registrations)
}

#[cfg(target_os = "android")]
impl PackageInstallNoKillObserverRegistrar
    for PackageSystemDataLoaderRemovalPackageCallbacksEndpoint
{
    fn register_no_kill_install_observer(
        &self,
        post_install_leaves: &[PackageInstallPostInstallLeaf],
        capabilities: Vec<PackageInstallNoKillObserverCapability>,
    ) -> Result<PackageInstallNoKillObserverRegistrationResult, String> {
        PackageSystemDataLoaderRemovalPackageCallbacksEndpoint::register_no_kill_install_observer(
            self,
            post_install_leaves,
            capabilities,
        )
    }
}

#[cfg(target_os = "android")]
impl PackageInstallPendingKillObserverRegistrar
    for PackageSystemDataLoaderRemovalPackageCallbacksEndpoint
{
    fn prepare_pending_kill_install_observers(
        &self,
        post_install_leaves: &[PackageInstallPostInstallLeaf],
    ) -> Result<Option<PackageInstallPendingKillRegistration>, String> {
        PackageSystemDataLoaderRemovalPackageCallbacksEndpoint::prepare_pending_kill_install_observers(
            self,
            post_install_leaves,
        )
    }
}

#[cfg(target_os = "android")]
impl PackageSystemDataLoaderRemovalPackageCallbacks
    for PackageSystemDataLoaderRemovalPackageCallbacksEndpoint
{
    fn notify_package_removed(&self, package_name: &str, uid: i32) -> Result<(), String> {
        let observers = self.inner.package_observers.snapshot();
        // Original helper stops at the first thrown callback. Keep every selected reference
        // until the dispatch returns, even when a callback unregisters an earlier observer.
        for observer in observers.iter() {
            observer.on_package_removed(package_name, uid)?;
        }
        drop(observers);
        let user_id = u32::try_from(i64::from(uid) / 100_000)
            .map_err(|_| "Package removed observer UID has a negative user".to_owned())?;
        // API-34 invokes `PackageObserverHelper.notifyRemoved()` before it invalidates
        // `UserPackage`'s cache.  In particular, PermissionPolicy must see the removed appId
        // even if the external User cache attachment has not yet become available; do not make
        // that external edge a pre-observer readiness gate.
        self.cache_invalidator()?
            .remove_from_cache(user_id, package_name)
    }

    fn notify_packages_replaced_received(&self, packages: &[String]) -> Result<(), String> {
        let visible = self
            .inner
            .snapshot_authority
            .packages_visible_for_replaced_received(packages)?;
        let observers = {
            let mut pending = self.inner.no_kill_install_observers.lock().map_err(|_| {
                "Package no-kill install-observer registry lock poisoned".to_owned()
            })?;
            visible
                .iter()
                .filter_map(|package_name| {
                    pending
                        .remove(package_name)
                        .map(|entry| (package_name.clone(), entry.observer))
                })
                .collect::<Vec<_>>()
        };
        let mut failure = None;
        for (package_name, observer) in observers {
            if let Err(error) = observer.on_package_replaced_received(&package_name) {
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }
}

#[cfg(target_os = "android")]
impl PackageInstallPackageCallbacks for PackageSystemDataLoaderRemovalPackageCallbacksEndpoint {
    fn notify_package_added(&self, package_name: &str, app_id: i32) -> Result<(), String> {
        let observers = self.inner.package_observers.snapshot();
        for observer in observers.iter() {
            observer.on_package_added(package_name, app_id)?;
        }
        Ok(())
    }

    fn notify_package_changed(&self, package_name: &str, app_id: i32) -> Result<(), String> {
        let observers = self.inner.package_observers.snapshot();
        for observer in observers.iter() {
            observer.on_package_changed(package_name, app_id)?;
        }
        Ok(())
    }
}

#[cfg(target_os = "android")]
impl PackageUninstallPackageCallbacks for PackageSystemDataLoaderRemovalPackageCallbacksEndpoint {
    fn ensure_ready(&self) -> Result<(), String> {
        PackageSystemDataLoaderRemovalPackageCallbacksEndpoint::ensure_ready(self)
    }

    fn notify_package_removed(&self, package_name: &str, uid: i32) -> Result<(), String> {
        PackageSystemDataLoaderRemovalPackageCallbacks::notify_package_removed(
            self,
            package_name,
            uid,
        )
    }

    fn on_package_process_killed_for_uninstall(&self, package_name: &str) -> Result<(), String> {
        if package_name.is_empty() {
            return Err(
                "Package uninstall process-killed callback has an empty package name".to_owned(),
            );
        }
        self.inner
            .pending_kill_install_observer_handler
            .send(
                PendingKillInstallObserverEvent {
                    package_name: package_name.to_owned(),
                    expected_generation: None,
                },
                MessageOptions::default(),
            )
            .map_err(|error| {
                format!(
                    "PackageHandler rejected uninstall process-killed callback for {package_name:?}: {error}"
                )
            })
    }
}

impl UserPackageEffects for PackageSnapshotAuthority {
    fn system_packages(&self) -> Result<Vec<UserSystemPackage>, String> {
        self.user_system_packages()
    }

    fn validate_package_name(&self, package_name: &str) -> Result<(), String> {
        self.user_validate_package_name(package_name)
    }

    fn package_uid(&self, package_name: &str, user_id: i32) -> Result<Option<u32>, String> {
        self.user_package_uid(package_name, user_id)
    }

    fn package_partitions_fingerprint(&self) -> Result<String, String> {
        PackageSnapshotAuthority::package_partitions_fingerprint(self)
    }

    fn create_new_user(
        &self,
        user_id: i32,
        user_type_installable_packages: Option<&BTreeSet<String>>,
        disallowed_packages: &[String],
    ) -> Result<(), String> {
        self.user_create_new_user(user_id, user_type_installable_packages, disallowed_packages)
    }

    fn on_new_user_created(
        &self,
        user_id: i32,
        converted_from_pre_created: bool,
    ) -> Result<(), String> {
        self.user_on_new_user_created(user_id, converted_from_pre_created)
    }

    fn add_default_cross_profile_intent_filter(
        &self,
        source_user_id: i32,
        target_user_id: i32,
        filter: &UserIntentFilter,
        flags: u32,
    ) -> Result<(), String> {
        self.user_add_default_cross_profile_intent_filter(
            source_user_id,
            target_user_id,
            filter,
            flags,
        )
    }

    fn reconcile_apps_data(
        &self,
        user_id: i32,
        storage_flags: i32,
        migrate_apps_data: bool,
    ) -> Result<(), crate::native_user_client::UserPackageAppDataFailure> {
        self.user_reconcile_apps_data(user_id, storage_flags, migrate_apps_data)
    }

    fn cleanup_user(&self, user_id: i32) -> Result<(), String> {
        self.user_cleanup_user(user_id)
    }
}

fn package_permission_raw_snapshot(
    snapshot: &PackageSnapshot,
    target_user_id: u32,
    target_package: Option<PackagePermissionSnapshot>,
) -> Result<PackagePermissionRawSnapshot, String> {
    package_permission_raw_snapshot_inner(snapshot, target_user_id, target_package, false)
}

/// Builds the one Permission raw projection needed between Package metadata reconciliation and
/// Permission's GID calculation.  This path never exposes the candidate to ordinary Package
/// queries: it merely avoids manufacturing a temporary `packages.list` row with guessed GIDs.
fn package_permission_raw_snapshot_for_install(
    snapshot: &PackageSnapshot,
    target_user_id: u32,
    target_package: Option<PackagePermissionSnapshot>,
) -> Result<PackagePermissionRawSnapshot, String> {
    package_permission_raw_snapshot_inner(snapshot, target_user_id, target_package, true)
}

fn package_permission_raw_snapshot_inner(
    snapshot: &PackageSnapshot,
    target_user_id: u32,
    target_package: Option<PackagePermissionSnapshot>,
    metadata_only_candidate: bool,
) -> Result<PackagePermissionRawSnapshot, String> {
    let boot_packages_in_scan_order =
        permission_boot_packages_in_scan_order_inner(snapshot, metadata_only_candidate)?;
    let package_state_order = {
        let indices: BTreeMap<&str, usize> = boot_packages_in_scan_order
            .iter()
            .enumerate()
            .map(|(index, package)| (package.package_name(), index))
            .collect();
        snapshot
            .settings
            .packages_in_array_map_order()
            .filter_map(|(name, _)| indices.get(name).copied())
            .collect()
    };
    let known_packages = permission_known_packages_raw(snapshot)?;
    let platform_signing_facts = permission_platform_signing_facts(snapshot)?;
    let active_apex_provenance = snapshot
        .package_apex_facts
        .as_ref()
        .ok_or_else(|| {
            "Package active-APEX scan authority is not complete for Permission raw projection"
                .to_owned()
        })?
        .clone();
    Ok(PackagePermissionRawSnapshot {
        target_user_id,
        target_package,
        boot_packages_in_scan_order,
        package_state_order,
        known_packages,
        platform_signing_facts,
        active_apex_provenance,
    })
}

fn permission_boot_packages_in_scan_order(
    snapshot: &PackageSnapshot,
) -> Result<Vec<PackagePermissionSnapshot>, String> {
    permission_boot_packages_in_scan_order_inner(snapshot, false)
}

fn permission_boot_packages_in_scan_order_inner(
    snapshot: &PackageSnapshot,
    metadata_only_candidate: bool,
) -> Result<Vec<PackagePermissionSnapshot>, String> {
    let order = snapshot.permission_boot_scan_order.as_ref().ok_or_else(|| {
        "Package final boot scan order is unavailable; Permission reconciliation must not enumerate a partial/sorted snapshot"
            .to_owned()
    })?;
    let mut packages = Vec::with_capacity(order.len());
    for package_name in order {
        let package = if metadata_only_candidate {
            package_permission_snapshot_for_install(snapshot, package_name, 0, false)?
        } else {
            package_permission_snapshot(snapshot, package_name, 0, false)?
        }
        .ok_or_else(|| {
            format!(
                "Package final boot scan entry {package_name:?} is absent from the live Package snapshot"
            )
        })?;
        packages.push(package);
    }
    Ok(packages)
}

fn permission_known_packages_raw(
    snapshot: &PackageSnapshot,
) -> Result<PackageKnownPackagesRaw, String> {
    use PackageKnownPackage::{
        AppPredictor, Companion, Configurator, IncidentReportApprover, Installer,
        PermissionController, Recents, RetailDemo, SetupWizard, System, SystemTextClassifier,
        Verifier,
    };

    // Keep this literal in `KnownPackages` identifier order. A map would obscure that ordering
    // and tempt a consumer to substitute package-name ordering for the platform identifiers.
    let mut entries = Vec::with_capacity(12);
    for known_package in [
        System,
        Installer,
        PermissionController,
        Verifier,
        SetupWizard,
        SystemTextClassifier,
        Configurator,
        IncidentReportApprover,
        AppPredictor,
        Companion,
        RetailDemo,
        Recents,
    ] {
        entries.push((
            known_package,
            permission_known_package_names(snapshot, known_package)?,
        ));
    }
    Ok(PackageKnownPackagesRaw { entries })
}

fn permission_platform_signing_facts(
    snapshot: &PackageSnapshot,
) -> Result<PackageSigningFacts, String> {
    let setting = snapshot.settings.package("android").ok_or_else(|| {
        "Package settings omit mandatory platform package android for Permission signing".to_owned()
    })?;
    if snapshot.packages.package("android").is_none() {
        return Err(
            "Package registry omits mandatory platform package android for Permission signing"
                .to_owned(),
        );
    }
    package_signing_facts(&snapshot.settings, setting)
}

fn package_process_storage_projection(
    snapshot: &PackageSnapshot,
) -> Result<PackageProcessStorageProjection, String> {
    if snapshot.generation == 0 {
        return Err("Package process-storage projection has a zero generation".to_owned());
    }
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
        "Package manifest authority is incomplete for process-storage projection".to_owned()
    })?;
    let platform_setting = snapshot.settings.package("android").ok_or_else(|| {
        "Package settings omit mandatory platform package android for process-storage signing"
            .to_owned()
    })?;
    if snapshot.packages.package("android").is_none() || manifests.package("android").is_none() {
        return Err(
            "Package process-storage projection has incomplete platform package facts".to_owned(),
        );
    }
    let user_ids = snapshot.user_states.user_ids().collect::<Vec<_>>();
    if user_ids.is_empty() {
        return Err("Package process-storage projection has no Android users".to_owned());
    }
    let mut uids: BTreeMap<u32, PackageUidProcessStorageFacts> = BTreeMap::new();
    for (package_name, setting) in snapshot.settings.packages() {
        let package = snapshot.packages.package(package_name).ok_or_else(|| {
            format!(
                "Package process-storage setting {package_name:?} has no packages.list identity"
            )
        })?;
        if package.app_id() != setting.app_id() {
            return Err(format!(
                "Package process-storage package {package_name:?} appId {} disagrees with Settings appId {}",
                package.app_id(),
                setting.app_id()
            ));
        }
        if setting.app_id() >= PER_USER_RANGE {
            return Err(format!(
                "Package process-storage package {package_name:?} has invalid appId {}",
                setting.app_id()
            ));
        }
        let manifest = manifests.package(package_name).ok_or_else(|| {
            format!("Package process-storage setting {package_name:?} has no reconciled manifest")
        })?;
        let signed_with_platform_key =
            package_name == "android" || platform_setting.signatures_match_exactly(setting);

        for user_id in &user_ids {
            let uid = user_id
                .checked_mul(PER_USER_RANGE)
                .and_then(|base| base.checked_add(setting.app_id()))
                .ok_or_else(|| {
                    format!(
                        "Android UID overflow for process-storage package {package_name:?} user {user_id}"
                    )
                })?;
            let user_state = snapshot
                .user_states
                .state(*user_id, package_name)
                .ok_or_else(|| {
                    format!("Package process-storage projection lost known user {user_id} state")
                })?;
            let ce_data_inode = u64::try_from(user_state.ce_data_inode).map_err(|_| {
                format!(
                    "Package process-storage package {package_name:?} user {user_id} has negative CE data inode {}",
                    user_state.ce_data_inode
                )
            })?;
            let row = PackageProcessStorageFacts {
                package_name: package_name.to_owned(),
                uid,
                installed: user_state.installed,
                instant_app: user_state.instant_app,
                signed_with_platform_key,
                no_app_data_storage: manifest.no_app_data_storage,
                volume_uuid: setting.volume_uuid().map(str::to_owned),
                ce_data_inode,
            };
            let uid_facts = uids
                .entry(uid)
                .or_insert_with(|| PackageUidProcessStorageFacts {
                    uid,
                    packages: BTreeMap::new(),
                });
            if uid_facts
                .packages
                .insert(package_name.to_owned(), row)
                .is_some()
            {
                return Err(format!(
                    "Package process-storage projection duplicated package {package_name:?} for UID {uid}"
                ));
            }
        }
    }
    if uids.is_empty() {
        return Err("Package process-storage projection has no package rows".to_owned());
    }
    Ok(PackageProcessStorageProjection {
        generation: snapshot.generation,
        uids,
    })
}

/// Builds the current PackageSetting/shared-user identity set for Settings'
/// `RuntimePermissionPersistence` bridge.
///
/// This is intentionally evaluated while the caller holds Package's snapshot lock.  It is the
/// only Package-to-Permission identity projection used for runtime-permission recovery and
/// writing, so neither operation can guess a package from a UID or rebuild a second registry.
#[cfg(target_os = "android")]
fn permission_policy_runtime_permission_identities(
    snapshot: &PackageSnapshot,
) -> Result<Vec<permission_policy_projection::PackageRuntimePermissionIdentity>, String> {
    snapshot
        .settings
        .packages()
        .map(|(package_name, setting)| {
            if setting.has_shared_user() {
                let shared_user_name = snapshot
                    .settings
                    .shared_user_name(setting.app_id())
                    .ok_or_else(|| {
                        format!(
                            "Package runtime-permission identity {package_name:?} references missing shared appId {}",
                            setting.app_id()
                        )
                    })?;
                permission_policy_projection::PackageRuntimePermissionIdentity::shared(
                    package_name,
                    setting.app_id(),
                    shared_user_name,
                )
            } else {
                permission_policy_projection::PackageRuntimePermissionIdentity::package(
                    package_name,
                    setting.app_id(),
                )
            }
        })
        .collect()
}

/// Builds the intentionally small PackageInfo/ApplicationInfo view used by PermissionPolicy.
///
/// This is not a second Package registry. All facts come from one held `PackageSnapshot`, and
/// it deliberately omits the broad Permission migration's signing/APEX/definition data. A live
/// Package record without its reconciled manifest remains an owner failure rather than becoming
/// a fabricated package with empty requested permissions.
#[cfg(target_os = "android")]
fn permission_policy_package_for_user(
    snapshot: &PackageSnapshot,
    package_name: &str,
    user_id: u32,
) -> Result<Option<PackagePermissionPolicyPackageSnapshot>, String> {
    let Some((manifest, uid, app_id)) =
        permission_policy_package_state(snapshot, package_name, user_id)?
    else {
        return Ok(None);
    };
    Ok(Some(
        PackagePermissionPolicyPackageSnapshot::from_live_package(
            package_name.to_owned(),
            user_id,
            uid,
            app_id,
            manifest.target_sdk_version,
            manifest.requested_permissions.clone(),
            (
                manifest.request_legacy_external_storage,
                manifest.preserve_legacy_external_storage,
            ),
        ),
    ))
}

#[cfg(target_os = "android")]
fn permission_policy_package_state<'a>(
    snapshot: &'a PackageSnapshot,
    package_name: &str,
    user_id: u32,
) -> Result<Option<(&'a PackageManifest, u32, u32)>, String> {
    if package_name.is_empty() {
        return Err("PermissionPolicy Package query has an empty package name".to_owned());
    }
    if !snapshot.user_states.contains_user(user_id) {
        return Ok(None);
    }
    let Some(setting) = snapshot.settings.package(package_name) else {
        return Ok(None);
    };
    if setting.app_id() >= PER_USER_RANGE {
        return Err(format!(
            "PermissionPolicy Package setting {package_name:?} has invalid appId {}",
            setting.app_id()
        ));
    }
    let Some(record) = snapshot.packages.package(package_name) else {
        // `Computer.getPackage()` and PackageInfo construction both treat a PackageState whose
        // active AndroidPackage is absent as no active package. Do not recover an identity from
        // Settings alone.
        return Ok(None);
    };
    if record.app_id() != setting.app_id() {
        return Err(format!(
            "PermissionPolicy Package record {package_name:?} appId {} disagrees with Package Settings appId {}",
            record.app_id(),
            setting.app_id()
        ));
    }
    let user_state = snapshot
        .user_states
        .state(user_id, package_name)
        .ok_or_else(|| {
            format!(
                "PermissionPolicy Package user state disappeared for user {user_id} package {package_name:?}"
            )
        })?;
    if !user_state.installed {
        return Ok(None);
    }
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
        "Package manifest authority is not complete for PermissionPolicy Package projection"
            .to_owned()
    })?;
    let manifest = manifests.package(package_name).ok_or_else(|| {
        format!(
            "active PermissionPolicy package {package_name:?} has no reconciled Package manifest"
        )
    })?;
    let uid = user_id
        .checked_mul(PER_USER_RANGE)
        .and_then(|base| base.checked_add(setting.app_id()))
        .ok_or_else(|| {
            format!(
                "PermissionPolicy Package UID overflow for user {user_id} package {package_name:?}"
            )
        })?;
    Ok(Some((manifest, uid, setting.app_id())))
}

/// Validates the one Settings owner for an appId and returns its installed package names in the
/// source `SharedUserSetting.mPackages` persisted-member order.
#[cfg(target_os = "android")]
fn permission_policy_package_names_for_app_id(
    snapshot: &PackageSnapshot,
    app_id: u32,
    user_id: u32,
) -> Result<Vec<String>, String> {
    if app_id >= PER_USER_RANGE {
        return Err(format!(
            "PermissionPolicy Package appId {app_id} is outside Android's appId range"
        ));
    }
    if !snapshot.user_states.contains_user(user_id) {
        return Ok(Vec::new());
    }

    let shared_user_name = snapshot
        .settings
        .shared_user_name(app_id)
        .map(str::to_owned);
    if let Some(shared_user_name) = shared_user_name.as_deref() {
        let shared_user = snapshot
            .settings
            .shared_user(shared_user_name)
            .ok_or_else(|| {
                format!(
                    "PermissionPolicy Package shared-user mapping for appId {app_id} refers to missing record {shared_user_name:?}"
                )
            })?;
        if shared_user.app_id() != app_id {
            return Err(format!(
                "PermissionPolicy Package shared-user record {shared_user_name:?} owns appId {}, not {app_id}",
                shared_user.app_id()
            ));
        }
    }

    let package_names = snapshot.settings.package_names_in_persisted_order()?;
    let mut installed_names = Vec::new();
    let mut non_shared_owner = None;
    for package_name in package_names {
        let setting = snapshot.settings.package(&package_name).ok_or_else(|| {
            format!(
                "PermissionPolicy Package persisted membership order refers to missing setting {package_name:?}"
            )
        })?;
        if setting.app_id() != app_id {
            continue;
        }
        match (&shared_user_name, setting.has_shared_user()) {
            (Some(_), true) => {}
            (Some(name), false) => {
                return Err(format!(
                    "PermissionPolicy Package setting {package_name:?} uses shared appId {app_id} for {name:?} without a shared-user binding"
                ));
            }
            (None, true) => {
                return Err(format!(
                    "PermissionPolicy Package setting {package_name:?} has a shared-user binding for appId {app_id}, but Package Settings has no shared-user record"
                ));
            }
            (None, false) => {
                if let Some(previous) = non_shared_owner.replace(package_name.clone()) {
                    return Err(format!(
                        "Package Settings has multiple non-shared records for appId {app_id}: {previous:?} and {package_name:?}"
                    ));
                }
            }
        }
        let user_state = snapshot
            .user_states
            .state(user_id, &package_name)
            .ok_or_else(|| {
                format!(
                    "PermissionPolicy Package user state disappeared for user {user_id} package {package_name:?}"
                )
            })?;
        if user_state.installed {
            installed_names.push(package_name);
        }
    }
    Ok(installed_names)
}

#[cfg(target_os = "android")]
fn permission_policy_package_names_for_uid(
    snapshot: &PackageSnapshot,
    uid: u32,
) -> Result<Vec<String>, String> {
    let raw_uid = i32::try_from(uid).map_err(|_| {
        format!("PermissionPolicy Package UID {uid} exceeds Android's signed UID range")
    })?;
    let user_id = uid / PER_USER_RANGE;
    if !snapshot.user_states.contains_user(user_id) {
        return Ok(Vec::new());
    }
    let app_id = if is_sdk_sandbox_uid(raw_uid) {
        u32::try_from(
            snapshot
                .uid_owners
                .base_sdk_sandbox_uid()
                .map_err(|error| error.to_string())?,
        )
        .map_err(|_| "PermissionPolicy Package SDK-sandbox owner UID is negative".to_owned())?
            % PER_USER_RANGE
    } else {
        uid % PER_USER_RANGE
    };
    permission_policy_package_names_for_app_id(snapshot, app_id, user_id)
}

#[cfg(target_os = "android")]
fn permission_policy_shared_uid_package_names_for_package(
    snapshot: &PackageSnapshot,
    package_name: &str,
    user_id: u32,
) -> Result<Vec<String>, String> {
    if package_name.is_empty() {
        return Err("PermissionPolicy shared-UID query has an empty package name".to_owned());
    }
    if !snapshot.user_states.contains_user(user_id) {
        return Ok(Vec::new());
    }
    let Some(setting) = snapshot.settings.package(package_name) else {
        return Ok(Vec::new());
    };
    if !setting.has_shared_user() {
        return Ok(Vec::new());
    }
    // The complete helper checks the appId-to-SharedUserSetting link and each member binding;
    // it intentionally does not require the queried package to be installed for this user.
    permission_policy_package_names_for_app_id(snapshot, setting.app_id(), user_id)
}

#[cfg(target_os = "android")]
fn permission_policy_has_package_for_uid(
    snapshot: &PackageSnapshot,
    uid: u32,
) -> Result<bool, String> {
    let user_id = uid / PER_USER_RANGE;
    for package_name in permission_policy_package_names_for_uid(snapshot, uid)? {
        if permission_policy_package_state(snapshot, &package_name, user_id)?.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(target_os = "android")]
fn permission_policy_package_names_in_scan_order(
    snapshot: &PackageSnapshot,
) -> Result<Vec<String>, String> {
    let order = snapshot.permission_boot_scan_order.as_ref().ok_or_else(|| {
        "Package final boot scan order is unavailable; PermissionPolicy must not enumerate a partial/sorted snapshot"
            .to_owned()
    })?;
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
        "Package manifest authority is not complete for PermissionPolicy boot scan projection"
            .to_owned()
    })?;
    let mut names = Vec::with_capacity(order.len());
    let mut seen = std::collections::HashSet::with_capacity(order.len());
    for package_name in order {
        if !seen.insert(package_name.as_str()) {
            return Err(format!(
                "Package final boot scan order repeats PermissionPolicy package {package_name:?}"
            ));
        }
        let setting = snapshot.settings.package(package_name).ok_or_else(|| {
            format!(
                "Package final boot scan entry {package_name:?} is absent from Package Settings"
            )
        })?;
        if setting.app_id() >= PER_USER_RANGE {
            return Err(format!(
                "Package final boot scan entry {package_name:?} has invalid appId {}",
                setting.app_id()
            ));
        }
        let record = snapshot.packages.package(package_name).ok_or_else(|| {
            format!(
                "Package final boot scan entry {package_name:?} is absent from the active Package registry"
            )
        })?;
        if record.app_id() != setting.app_id() {
            return Err(format!(
                "Package final boot scan entry {package_name:?} has registry appId {} but Settings appId {}",
                record.app_id(),
                setting.app_id()
            ));
        }
        if manifests.package(package_name).is_none() {
            return Err(format!(
                "Package final boot scan entry {package_name:?} has no reconciled manifest"
            ));
        }
        names.push(package_name.clone());
    }
    Ok(names)
}

fn package_permission_snapshot(
    snapshot: &PackageSnapshot,
    package_name: &str,
    user_id: u32,
    require_installed: bool,
) -> Result<Option<PackagePermissionSnapshot>, String> {
    package_permission_snapshot_inner(snapshot, package_name, user_id, require_installed, false)
}

/// Reads Package facts after metadata reconciliation but before a new `packages.list` row has
/// received its Permission-owned GID projection.  The value is deliberately private to the
/// install raw-request construction path; ordinary Permission/Package projections always use
/// [`package_permission_snapshot`] and therefore require a complete runtime row.
fn package_permission_snapshot_for_install(
    snapshot: &PackageSnapshot,
    package_name: &str,
    user_id: u32,
    require_installed: bool,
) -> Result<Option<PackagePermissionSnapshot>, String> {
    package_permission_snapshot_inner(snapshot, package_name, user_id, require_installed, true)
}

fn package_permission_snapshot_inner(
    snapshot: &PackageSnapshot,
    package_name: &str,
    user_id: u32,
    require_installed: bool,
    metadata_only_candidate: bool,
) -> Result<Option<PackagePermissionSnapshot>, String> {
    if !snapshot.user_states.contains_user(user_id) {
        return Ok(None);
    }
    let Some(setting) = snapshot.settings.package(package_name) else {
        return Ok(None);
    };
    if setting.app_id() >= PER_USER_RANGE {
        return Err(format!(
            "Package setting {package_name:?} has invalid appId {}",
            setting.app_id()
        ));
    }
    if metadata_only_candidate {
        // The candidate setting/manifests/user restrictions above are already one cloned
        // Package generation.  A new runtime row is intentionally absent until Permission
        // returns its GID projection, so do not replace it with an empty placeholder.
    } else {
        let Some(record) = snapshot.packages.package(package_name) else {
            return Ok(None);
        };
        if record.app_id() != setting.app_id() {
            return Err(format!(
                "Package record {package_name:?} appId {} disagrees with Package settings appId {}",
                record.app_id(),
                setting.app_id()
            ));
        }
    }
    let user_state = snapshot
        .user_states
        .state(user_id, package_name)
        .ok_or_else(|| format!("Package user state disappeared for user {user_id}"))?;
    if require_installed && !user_state.installed {
        return Ok(None);
    }
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
        "Package manifest authority is not complete for Permission package projection".to_owned()
    })?;
    let manifest = manifests.package(package_name).ok_or_else(|| {
        format!("active package {package_name:?} has no reconciled Permission manifest")
    })?;
    let uid = if metadata_only_candidate {
        package_uid_from_install_candidate(snapshot, package_name, user_id, require_installed)?
    } else {
        package_uid_from_snapshot(snapshot, package_name, user_id, require_installed)?
    }
    .ok_or_else(|| {
        format!("active package {package_name:?} lost its UID while building a Permission snapshot")
    })?;
    let shared_user_name = if setting.has_shared_user() {
        Some(
            snapshot
                .settings
                .shared_user_name(setting.app_id())
                .ok_or_else(|| {
                    format!(
                        "Package setting {package_name:?} references appId {} without a shared-user name",
                        setting.app_id()
                    )
                })?
                .to_owned(),
        )
    } else {
        None
    };
    let installer_package = setting.installer_package().map(str::to_owned);
    let installer_uid = installer_package
        .as_deref()
        .map(|installer| {
            if metadata_only_candidate {
                package_uid_from_install_candidate(snapshot, installer, user_id, true)
            } else {
                package_uid_from_snapshot(snapshot, installer, user_id, true)
            }
        })
        .transpose()?
        .flatten();
    let signing_facts = package_signing_facts(&snapshot.settings, setting)?;
    let active_apex = snapshot
        .package_apex_facts
        .as_ref()
        .ok_or_else(|| {
            "Package active-APEX scan authority is not complete for Permission projection"
                .to_owned()
        })?
        .get(package_name)
        .cloned();
    let disabled_system_package = if setting.is_updated_system_app() {
        let disabled_setting = snapshot
            .settings
            .disabled_system_package(package_name)
            .ok_or_else(|| {
                format!(
                    "updated system package {package_name:?} has no disabled-system Package setting"
                )
            })?;
        let disabled_manifest = snapshot
            .disabled_system_manifests
            .as_ref()
            .ok_or_else(|| {
                format!(
                    "updated system package {package_name:?} has no disabled-system manifest authority"
                )
            })?
            .package(package_name)
            .ok_or_else(|| {
                format!(
                    "updated system package {package_name:?} has no disabled-system manifest"
                )
            })?;
        let signing_facts = package_signing_facts(&snapshot.settings, disabled_setting)?;
        Some(PackageDisabledSystemPermissionFacts {
            system_package: disabled_setting.is_system(),
            vendor_package: disabled_setting.is_vendor(),
            product_package: disabled_setting.is_product(),
            system_ext_package: disabled_setting.is_system_ext(),
            oem_package: disabled_setting.is_oem(),
            odm_package: disabled_setting.is_odm(),
            privileged: disabled_setting.is_privileged(),
            requested_permissions: disabled_manifest.requested_permissions.names().to_vec(),
            permission_definitions: ordered_permission_declarations(
                disabled_manifest,
                crate::native_package_state::manifest::ManifestPermissionDeclarationKind::Permission,
            ),
            signing_scheme_version: signing_facts.signing_scheme_version,
            current_signing_certificates: signing_facts.current_signing_certificates,
            past_signing_certificates: signing_facts.past_signing_certificates,
            past_signing_certificate_flags: signing_facts.past_signing_certificate_flags,
        })
    } else {
        None
    };
    let permission_definitions = ordered_permission_declarations(
        manifest,
        crate::native_package_state::manifest::ManifestPermissionDeclarationKind::Permission,
    );
    let permission_trees = ordered_permission_declarations(
        manifest,
        crate::native_package_state::manifest::ManifestPermissionDeclarationKind::PermissionTree,
    );
    let permission_groups = ordered_permission_groups(manifest)?;
    Ok(Some(PackagePermissionSnapshot {
        package_name: package_name.to_owned(),
        user_id,
        uid,
        app_id: setting.app_id(),
        target_sdk_version: manifest.target_sdk_version,
        instant_app: user_state.instant_app,
        system_package: setting.is_system(),
        vendor_package: setting.is_vendor(),
        product_package: setting.is_product(),
        system_ext_package: setting.is_system_ext(),
        oem_package: setting.is_oem(),
        odm_package: setting.is_odm(),
        updated_system_app: setting.is_updated_system_app(),
        privileged: setting.is_privileged(),
        shared_user_name,
        installer_package,
        installer_uid,
        permission_controller: permission_controller_app_id(snapshot)? == setting.app_id(),
        auto_revoke_policy: manifest.auto_revoke_permissions,
        request_legacy_external_storage: manifest.request_legacy_external_storage,
        preserve_legacy_external_storage: manifest.preserve_legacy_external_storage,
        signing_scheme_version: signing_facts.signing_scheme_version,
        current_signing_certificates: signing_facts.current_signing_certificates,
        past_signing_certificates: signing_facts.past_signing_certificates,
        past_signing_certificate_flags: signing_facts.past_signing_certificate_flags,
        disabled_system_package,
        active_apex,
        requested_permissions: manifest.requested_permissions.names().to_vec(),
        implicit_permissions: manifest.implicit_permissions.clone(),
        permission_definitions,
        permission_trees,
        permission_groups,
    }))
}

fn permission_packages_for_user(
    snapshot: &PackageSnapshot,
    user_id: u32,
) -> Result<Vec<PackagePermissionSnapshot>, String> {
    if !snapshot.user_states.contains_user(user_id) {
        return Err(format!(
            "Permission install references unknown user {user_id}"
        ));
    }
    let mut packages = Vec::new();
    for (package_name, _) in snapshot.settings.packages_in_array_map_order() {
        if let Some(package) = package_permission_snapshot(snapshot, package_name, user_id, true)? {
            packages.push(package);
        }
    }
    Ok(packages)
}

fn permission_packages_for_user_for_install(
    snapshot: &PackageSnapshot,
    user_id: u32,
) -> Result<Vec<PackagePermissionSnapshot>, String> {
    if !snapshot.user_states.contains_user(user_id) {
        return Err(format!(
            "Permission install references unknown user {user_id}"
        ));
    }
    let mut packages = Vec::new();
    for (package_name, _) in snapshot.settings.packages_in_array_map_order() {
        if let Some(package) =
            package_permission_snapshot_for_install(snapshot, package_name, user_id, true)?
        {
            packages.push(package);
        }
    }
    Ok(packages)
}

/// API-34 `Computer.getPackagesForUidInternalBody`'s Settings-owned member traversal.
///
/// A `SharedUserSetting` receives members while `Settings.readLPw` walks persisted package
/// records.  That `WatchedArraySet` order is not `Computer.getPackageStates()`'s `ArrayMap`
/// order, so every shared-UID consumer must start from the saved Package traversal rather than
/// from a name index or a locally sorted collection.
fn permission_packages_for_app_id(
    snapshot: &PackageSnapshot,
    app_id: u32,
    user_id: u32,
) -> Result<Vec<PackagePermissionSnapshot>, String> {
    if app_id >= PER_USER_RANGE {
        return Err(format!(
            "Package appId {app_id} is outside Android's appId range"
        ));
    }
    if !snapshot.user_states.contains_user(user_id) {
        return Ok(Vec::new());
    }

    let shared_user_name = snapshot
        .settings
        .shared_user_name(app_id)
        .map(str::to_owned);
    if let Some(shared_user_name) = shared_user_name.as_deref() {
        let shared_user = snapshot
            .settings
            .shared_user(shared_user_name)
            .ok_or_else(|| {
                format!(
                    "shared-user mapping for appId {app_id} refers to missing Package Settings record {shared_user_name:?}"
                )
            })?;
        if shared_user.app_id() != app_id {
            return Err(format!(
                "shared-user Package Settings record {shared_user_name:?} owns appId {}, not {app_id}",
                shared_user.app_id()
            ));
        }
    }
    let package_names = snapshot.settings.package_names_in_persisted_order()?;
    let mut packages = Vec::new();
    for package_name in package_names {
        let setting = snapshot.settings.package(&package_name).ok_or_else(|| {
            format!("persisted Package membership order refers to missing setting {package_name:?}")
        })?;
        if setting.app_id() != app_id {
            continue;
        }
        match (&shared_user_name, setting.has_shared_user()) {
            (Some(_), true) | (None, false) => {}
            (Some(name), false) => {
                return Err(format!(
                    "Package setting {package_name:?} uses shared appId {app_id} for {name:?} without a shared-user binding"
                ))
            }
            (None, true) => {
                return Err(format!(
                    "Package setting {package_name:?} has a shared-user binding for appId {app_id}, but Package Settings has no shared-user record"
                ))
            }
        }
        if let Some(package) = package_permission_snapshot(snapshot, &package_name, user_id, true)?
        {
            packages.push(package);
        }
    }
    if shared_user_name.is_none() && packages.len() > 1 {
        let names = packages
            .iter()
            .map(|package| package.package_name())
            .collect::<Vec<_>>();
        return Err(format!(
            "Package Settings has multiple non-shared installed members for appId {app_id} user {user_id}: {names:?}"
        ));
    }
    Ok(packages)
}

/// API-34 `Computer.getPackagesForUidInternal` with the system-server visibility identity.
///
/// The requested user's component remains from the original UID. `getBaseSdkSandboxUid()` only
/// replaces the appId portion for an SDK sandbox UID; it must not turn a per-user request into a
/// system-user query. Isolated UIDs intentionally retain their appId and therefore normally
/// produce no Package Settings member, matching `Computer`.
fn permission_packages_for_uid(
    snapshot: &PackageSnapshot,
    uid: u32,
) -> Result<Vec<PackagePermissionSnapshot>, String> {
    let raw_uid = i32::try_from(uid)
        .map_err(|_| format!("Package UID {uid} exceeds Android's signed UID range"))?;
    let user_id = uid / PER_USER_RANGE;
    if !snapshot.user_states.contains_user(user_id) {
        return Ok(Vec::new());
    }
    let app_id = if is_sdk_sandbox_uid(raw_uid) {
        u32::try_from(
            snapshot
                .uid_owners
                .base_sdk_sandbox_uid()
                .map_err(|error| error.to_string())?,
        )
        .map_err(|_| "Package SDK-sandbox owner UID is negative".to_owned())?
            % PER_USER_RANGE
    } else {
        uid % PER_USER_RANGE
    };
    permission_packages_for_app_id(snapshot, app_id, user_id)
}

/// API-34 `Computer.getSharedUserPackagesForPackage` from one live Package snapshot.
fn permission_shared_uid_packages_for_package(
    snapshot: &PackageSnapshot,
    package_name: &str,
    user_id: u32,
) -> Result<Vec<PackagePermissionSnapshot>, String> {
    if package_name.is_empty() {
        return Err("Package shared-UID query has an empty package name".to_owned());
    }
    if !snapshot.user_states.contains_user(user_id) {
        return Ok(Vec::new());
    }
    let Some(setting) = snapshot.settings.package(package_name) else {
        return Ok(Vec::new());
    };
    if !setting.has_shared_user() {
        return Ok(Vec::new());
    }
    let shared_user_name = snapshot
        .settings
        .shared_user_name(setting.app_id())
        .ok_or_else(|| {
            format!(
                "Package setting {package_name:?} has a shared-user binding for appId {}, but Package Settings has no shared-user record",
                setting.app_id()
            )
        })?;
    let packages = permission_packages_for_app_id(snapshot, setting.app_id(), user_id)?;
    for member in &packages {
        if member.shared_user_name() != Some(shared_user_name) {
            return Err(format!(
                "shared-UID package {:?} returned member {:?} with a different shared-user identity",
                package_name,
                member.package_name()
            ));
        }
    }
    Ok(packages)
}

/// Returns the exact signing lineage assigned to a Package state.  Shared-UID packages take
/// their signing details from the persisted shared-user setting, as `Settings` does, instead of
/// fabricating an empty per-package signer set.
fn package_signing_facts(
    settings: &PackageSettingsRegistry,
    setting: &crate::native_package_state::settings::PackageSettingRecord,
) -> Result<PackageSigningFacts, String> {
    if !setting.has_shared_user() {
        return Ok(PackageSigningFacts {
            signing_scheme_version: setting.signing_scheme_version(),
            current_signing_certificates: setting.current_signing_certificates().to_vec(),
            past_signing_certificates: setting.past_signing_certificates().to_vec(),
            past_signing_certificate_flags: setting.past_signing_certificate_flags().to_vec(),
        });
    }
    let shared_name = settings.shared_user_name(setting.app_id()).ok_or_else(|| {
        format!(
            "Package setting {:?} references shared appId {} without a shared-user name",
            setting.name(),
            setting.app_id()
        )
    })?;
    let shared = settings.shared_user(shared_name).ok_or_else(|| {
        format!(
            "Package setting {:?} references missing shared-user {:?}",
            setting.name(),
            shared_name
        )
    })?;
    if shared.app_id() != setting.app_id() {
        return Err(format!(
            "Package setting {:?} shared-user {:?} appId {} disagrees with {}",
            setting.name(),
            shared_name,
            shared.app_id(),
            setting.app_id()
        ));
    }
    Ok(PackageSigningFacts {
        signing_scheme_version: shared.signing_scheme_version(),
        current_signing_certificates: shared.current_signing_certificates().to_vec(),
        past_signing_certificates: shared.past_signing_certificates().to_vec(),
        past_signing_certificate_flags: shared.past_signing_certificate_flags().to_vec(),
    })
}

fn ordered_permission_declarations(
    manifest: &crate::native_package_state::manifest::PackageManifest,
    kind: crate::native_package_state::manifest::ManifestPermissionDeclarationKind,
) -> Vec<ManifestPermissionDefinition> {
    manifest
        .permission_definitions
        .iter()
        .filter(|definition| definition.declaration_kind == kind)
        .cloned()
        .collect()
}

fn ordered_permission_groups(
    manifest: &crate::native_package_state::manifest::PackageManifest,
) -> Result<Vec<String>, String> {
    if manifest.permission_group_order.len() != manifest.defined_permission_groups.len() {
        return Err(format!(
            "Package manifest {:?} has {} permission groups but {} ordered group entries",
            manifest.package_name,
            manifest.defined_permission_groups.len(),
            manifest.permission_group_order.len()
        ));
    }
    let mut seen = BTreeSet::new();
    let mut groups = Vec::with_capacity(manifest.permission_group_order.len());
    for group in &manifest.permission_group_order {
        if !manifest.defined_permission_groups.contains(group) || !seen.insert(group) {
            return Err(format!(
                "Package manifest {:?} has invalid ordered permission group {group:?}",
                manifest.package_name
            ));
        }
        groups.push(group.clone());
    }
    Ok(groups)
}

fn package_uid_from_snapshot(
    snapshot: &PackageSnapshot,
    package_name: &str,
    user_id: u32,
    require_installed: bool,
) -> Result<Option<u32>, String> {
    if !snapshot.user_states.contains_user(user_id) {
        return Ok(None);
    }
    let Some(setting) = snapshot.settings.package(package_name) else {
        return Ok(None);
    };
    let Some(record) = snapshot.packages.package(package_name) else {
        return Ok(None);
    };
    if setting.app_id() >= PER_USER_RANGE || record.app_id() != setting.app_id() {
        return Err(format!(
            "Package UID authority is inconsistent for {package_name:?}"
        ));
    }
    let state = snapshot
        .user_states
        .state(user_id, package_name)
        .ok_or_else(|| format!("Package user state disappeared for user {user_id}"))?;
    if require_installed && !state.installed {
        return Ok(None);
    }
    user_id
        .checked_mul(PER_USER_RANGE)
        .and_then(|base| base.checked_add(setting.app_id()))
        .map(Some)
        .ok_or_else(|| format!("UID overflow for user {user_id} package {package_name:?}"))
}

/// Computes a UID from the same metadata-only Package install candidate used to construct a
/// Permission raw batch.  Unlike the normal query helper it deliberately does not require a
/// `packages.list` record, because that record is precisely waiting on Permission's GID output.
/// It remains private to the unpublished install path and must never service a live UID query.
fn package_uid_from_install_candidate(
    snapshot: &PackageSnapshot,
    package_name: &str,
    user_id: u32,
    require_installed: bool,
) -> Result<Option<u32>, String> {
    if !snapshot.user_states.contains_user(user_id) {
        return Ok(None);
    }
    let Some(setting) = snapshot.settings.package(package_name) else {
        return Ok(None);
    };
    if setting.app_id() >= PER_USER_RANGE {
        return Err(format!(
            "Package install candidate has invalid appId {} for {package_name:?}",
            setting.app_id()
        ));
    }
    let state = snapshot
        .user_states
        .state(user_id, package_name)
        .ok_or_else(|| format!("Package install candidate lost user state for {package_name:?}"))?;
    if require_installed && !state.installed {
        return Ok(None);
    }
    user_id
        .checked_mul(PER_USER_RANGE)
        .and_then(|base| base.checked_add(setting.app_id()))
        .map(Some)
        .ok_or_else(|| {
            format!(
                "UID overflow for Package install candidate user {user_id} package {package_name:?}"
            )
        })
}

fn permission_controller_app_id(snapshot: &PackageSnapshot) -> Result<u32, String> {
    let package_name = snapshot
        .required_permission_controller_package
        .as_deref()
        .ok_or_else(|| "Package PermissionController authority is incomplete".to_owned())?;
    let setting = snapshot.settings.package(package_name).ok_or_else(|| {
        format!("resolved PermissionController {package_name:?} has no Package setting")
    })?;
    Ok(setting.app_id())
}

fn permission_known_package_names(
    snapshot: &PackageSnapshot,
    known_package: PackageKnownPackage,
) -> Result<Vec<String>, String> {
    let names: Vec<&str> = match known_package {
        PackageKnownPackage::System => return Ok(vec!["android".to_owned()]),
        PackageKnownPackage::Installer => vec![snapshot
            .required_installer_package
            .as_deref()
            .ok_or_else(|| "Package required-installer authority is incomplete".to_owned())?],
        PackageKnownPackage::PermissionController => vec![snapshot
            .required_permission_controller_package
            .as_deref()
            .ok_or_else(|| "Package PermissionController authority is incomplete".to_owned())?],
        PackageKnownPackage::Verifier => snapshot
            .required_verifier_packages
            .as_ref()
            .ok_or_else(|| "Package required-verifier authority is incomplete".to_owned())?
            .iter()
            .map(String::as_str)
            .collect(),
        PackageKnownPackage::SetupWizard => snapshot
            .setup_wizard_package
            .as_ref()
            .ok_or_else(|| "Package SetupWizard authority is incomplete".to_owned())?
            .as_deref()
            .into_iter()
            .collect(),
        PackageKnownPackage::RetailDemo => {
            return Ok(snapshot
                .configured_known_packages
                .as_ref()
                .ok_or_else(|| "Package configured identities are incomplete".to_owned())?
                .names(known_package)?
                .to_vec())
        }
        PackageKnownPackage::SystemTextClassifier
        | PackageKnownPackage::Configurator
        | PackageKnownPackage::IncidentReportApprover
        | PackageKnownPackage::AppPredictor
        | PackageKnownPackage::Recents => snapshot
            .configured_known_packages
            .as_ref()
            .ok_or_else(|| "Package configured identities are incomplete".to_owned())?
            .names(known_package)?
            .iter()
            .map(String::as_str)
            .collect(),
        _ => return resolve_known_package_names(snapshot, known_package),
    };
    filter_known_system_packages(snapshot, names)
}

// KnownPackages delegates to ComputerEngine, not the constructor's
// ensureSystemPackageName(MATCH_FACTORY_ONLY) query. Preserve duplicates and order.
fn filter_known_system_packages<'a>(
    snapshot: &PackageSnapshot,
    names: impl IntoIterator<Item = &'a str>,
) -> Result<Vec<String>, String> {
    // ComputerEngine.filterOnlySystemPackages: resolve the internal Settings name with
    // the live caller, but return the original configured name. No installed/hidden filter.
    let caller = binder::ThreadState::get_calling_uid() as i32;
    let mut result = Vec::new();
    for name in names {
        let internal_name = snapshot.resolve_internal_package_name(name, None, caller)?;
        match (
            snapshot.settings.package(&internal_name),
            snapshot.packages.package(&internal_name),
        ) {
            (Some(setting), Some(_)) if setting.is_system() => result.push(name.to_owned()),
            (Some(_), Some(_)) => log::warn!("{name} is not system"),
            _ => log::warn!("Could not find package {name}"),
        }
    }
    Ok(result)
}

fn resolve_known_package_names(
    snapshot: &PackageSnapshot,
    known_package: PackageKnownPackage,
) -> Result<Vec<String>, String> {
    use PackageKnownPackage::{
        AppPredictor, Companion, Configurator, IncidentReportApprover, Installer,
        PermissionController, Recents, RetailDemo, SetupWizard, System, SystemTextClassifier,
        Verifier,
    };

    match known_package {
        System => {
            if snapshot.settings.package("android").is_none()
                || snapshot.packages.package("android").is_none()
            {
                return Err(
                    "Package snapshot omits mandatory known system package android".to_owned(),
                );
            }
            Ok(vec!["android".to_owned()])
        }
        Installer => Ok(vec![resolve_single_privileged_system_activity(
            snapshot,
            "android.intent.action.INSTALL_PACKAGE",
            Some(native_framework::native_intent::IntentData {
                mime_type: Some("application/vnd.android.package-archive".to_owned()),
                scheme: Some("content".to_owned()),
                host: Some("com.example".to_owned()),
                path: Some("/foo.apk".to_owned()),
                has_uri: true,
                ..native_framework::native_intent::IntentData::default()
            }),
            true,
            "installer",
        )?]),
        PermissionController => Ok(vec![resolve_single_privileged_system_activity(
            snapshot,
            "android.intent.action.MANAGE_PERMISSIONS",
            None,
            true,
            "PermissionController",
        )?]),
        Verifier => {
            let components = resolve_system_components(
                snapshot,
                crate::native_package_state::component_resolver::ComponentQuery {
                    intent: crate::native_package_state::component_resolver::IntentQuery {
                        action: Some("android.intent.action.PACKAGE_NEEDS_VERIFICATION".to_owned()),
                        data: native_framework::native_intent::IntentData {
                            mime_type: Some("application/vnd.android.package-archive".to_owned()),
                            ..native_framework::native_intent::IntentData::default()
                        },
                        ..crate::native_package_state::component_resolver::IntentQuery::default()
                    },
                    kind: crate::native_package_state::manifest::ComponentKind::Receiver,
                    flags: crate::native_package_state::component_resolver::MATCH_SYSTEM_ONLY
                        | crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_AWARE
                        | crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_UNAWARE,
                    user_id: 0,
                    calling_uid: 1000,
                },
                "verifier",
            )?;
            if components.len() > 2 {
                return Err(format!(
                    "Package resolution found {} required verifiers; AOSP allows at most 2",
                    components.len()
                ));
            }
            if components.is_empty() {
                log::warn!("There should probably be a verifier, but, none were found");
            }
            if components
                .iter()
                .any(|component| component.package_name.is_empty())
            {
                return Err("Invalid empty verifier package name".to_owned());
            }
            Ok(components
                .into_iter()
                .map(|component| component.package_name)
                .collect())
        }
        SetupWizard => {
            let mut intent = crate::native_package_state::component_resolver::IntentQuery {
                action: Some("android.intent.action.MAIN".to_owned()),
                ..crate::native_package_state::component_resolver::IntentQuery::default()
            };
            intent
                .categories
                .insert("android.intent.category.SETUP_WIZARD".to_owned());
            let components = resolve_system_components(
                snapshot,
                crate::native_package_state::component_resolver::ComponentQuery {
                    intent,
                    kind: crate::native_package_state::manifest::ComponentKind::Activity,
                    flags: crate::native_package_state::component_resolver::MATCH_SYSTEM_ONLY
                        | crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_AWARE
                        | crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_UNAWARE
                        | crate::native_package_state::component_resolver::MATCH_DISABLED_COMPONENTS,
                    user_id: 0,
                    calling_uid: 1000,
                },
                "setup wizard",
            )?;
            // PMS logs an error but publishes no SetupWizard known package when resolution is
            // absent or ambiguous; preserve that result rather than selecting one by name/order.
            Ok(match components.as_slice() {
                [component] => vec![component.package_name.clone()],
                _ => {
                    log::error!("There should probably be exactly one setup wizard; found {}: matches={components:?}", components.len());
                    Vec::new()
                }
            })
        }
        Companion => filter_known_system_packages(snapshot, ["com.android.companiondevicemanager"]),
        SystemTextClassifier
        | Configurator
        | IncidentReportApprover
        | AppPredictor
        | RetailDemo
        | Recents => Err("resource-selected identities must use PMS constructor fields".to_owned()),
    }
}

fn framework_known_package_config(
    snapshot: &PackageSnapshot,
) -> Result<&FrameworkPackageConfig, String> {
    snapshot.framework_package_config.as_ref().ok_or_else(|| {
        "Package immutable framework-resource configuration is unavailable for KnownPackages"
            .to_owned()
    })
}

fn flattened_component_package(component: &str) -> Option<&str> {
    if component.is_empty() {
        return None;
    }
    let (package_name, class_name) = component.split_once('/')?;
    // ComponentName.unflattenFromString permits an empty package before the first slash.
    (!class_name.is_empty()).then_some(package_name)
}

fn retail_demo_known_package(snapshot: &PackageSnapshot) -> Result<Vec<String>, String> {
    let config = framework_known_package_config(snapshot)?;
    let package_name = config.retail_demo_package();
    let expected_digest = config.retail_demo_package_signature();
    if package_name.is_empty() || expected_digest.is_empty() {
        return Ok(Vec::new());
    }
    let Some(setting) = snapshot.settings.package(package_name) else {
        return Ok(Vec::new());
    };
    if snapshot.packages.package(package_name).is_none() {
        return Ok(Vec::new());
    }
    let signing = package_signing_facts(&snapshot.settings, setting)?;
    let signed = signing
        .current_signing_certificates()
        .iter()
        .any(|certificate| {
            let digest = openssl::sha::sha256(certificate);
            let mut encoded = String::with_capacity(digest.len() * 2);
            for byte in digest {
                use std::fmt::Write as _;
                let _ = write!(encoded, "{byte:02x}");
            }
            encoded == expected_digest
        });
    Ok(signed
        .then(|| vec![package_name.to_owned()])
        .unwrap_or_default())
}

fn resolve_single_privileged_system_activity(
    snapshot: &PackageSnapshot,
    action: &str,
    data: Option<native_framework::native_intent::IntentData>,
    default_category: bool,
    label: &str,
) -> Result<String, String> {
    let mut intent = crate::native_package_state::component_resolver::IntentQuery {
        action: Some(action.to_owned()),
        ..crate::native_package_state::component_resolver::IntentQuery::default()
    };
    if let Some(data) = data {
        intent.data = data;
    }
    if default_category {
        intent
            .categories
            .insert("android.intent.category.DEFAULT".to_owned());
    }
    let components = resolve_system_components(
        snapshot,
        crate::native_package_state::component_resolver::ComponentQuery {
            intent,
            kind: crate::native_package_state::manifest::ComponentKind::Activity,
            flags: crate::native_package_state::component_resolver::MATCH_SYSTEM_ONLY
                | crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_AWARE
                | crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_UNAWARE,
            user_id: 0,
            calling_uid: 1000,
        },
        label,
    )?;
    let [component] = components.as_slice() else {
        return Err(format!(
            "Package resolution requires exactly one {label} activity; found {}",
            components.len()
        ));
    };
    let setting = snapshot
        .settings
        .package(&component.package_name)
        .ok_or_else(|| {
            format!(
                "resolved {label} {:?} has no Package setting",
                component.package_name
            )
        })?;
    if !setting.is_privileged() {
        return Err(format!(
            "resolved {label} {:?} is not a privileged package",
            component.package_name
        ));
    }
    if component.uid % PER_USER_RANGE != setting.app_id() {
        return Err(format!(
            "resolved {label} {:?} UID disagrees with its Package appId",
            component.package_name
        ));
    }
    Ok(component.package_name.clone())
}

fn resolve_system_components(
    snapshot: &PackageSnapshot,
    query: crate::native_package_state::component_resolver::ComponentQuery,
    label: &str,
) -> Result<Vec<crate::native_package_state::component_resolver::ResolvedComponent>, String> {
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
        format!("Package manifest authority is not complete for {label} resolution")
    })?;
    let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
        format!("Package AppsFilter authority is not complete for {label} resolution")
    })?;
    Ok(
        crate::native_package_state::component_resolver::ComponentResolver::new(
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            apps_filter,
        )
        .query(&query),
    )
}

/// Package owner's implementation of the mature Native package-manager AIDL.
pub struct PackageManagerNativeService {
    module_info: Arc<module_info::ModuleInfoProvider>,
    external_sources_policy:
        Arc<RwLock<Option<native_package_manager_internal_client::ExternalSourcesPolicyRef>>>,
    snapshot: Arc<RwLock<PackageSnapshot>>,
    computer_snapshots: Arc<computer::ComputerSnapshots>,
    #[cfg(target_os = "android")]
    explicit_intent_filter_compat: Arc<dataloader_consumer::ExplicitIntentFilterCompatSlot>,
    #[cfg(target_os = "android")]
    package_property: Arc<package_property::PackageProperty>,
    mutation_lock: PackageMutationLock,
    changed_packages: Arc<changed_packages_tracker::ChangedPackagesTracker>,
    install_lock: PackageInstallLock,
    package_usage: Arc<Mutex<shutdown::PackageUsageHistory>>,
    package_list_persistence: Arc<Mutex<Option<shutdown::PackageListPersistence>>>,
    shutdown_persistence: Arc<Mutex<Option<Arc<shutdown::NativePackageShutdownPersistence>>>>,
    #[cfg(target_os = "android")]
    safe_mode: Arc<AtomicBool>,
    #[cfg(target_os = "android")]
    system_ready: Arc<AtomicBool>,
    frozen_packages: Arc<Mutex<BTreeMap<String, u32>>>,
    settings_persistence: Arc<Mutex<Option<settings_persistence::PackageSettingsPersistence>>>,
    restrictions_persistence:
        Arc<Mutex<Option<restrictions_persistence::PackageRestrictionsPersistence>>>,
    #[cfg(target_os = "android")]
    user_app_data_context: Option<Arc<user_app_data::AppDataContext>>,
    staging: Option<StagingAuthority>,
}

impl PackageManagerNativeService {
    /// Creates the service without publishing it to servicemanager.
    pub fn new(snapshot: PackageSnapshot) -> Self {
        Self::new_with_mutation_lock(snapshot, PackageMutationLock::default())
    }

    /// Creates the service around the Package monitor allocated before User boot-state loading.
    pub fn new_with_mutation_lock(
        snapshot: PackageSnapshot,
        mutation_lock: PackageMutationLock,
    ) -> Self {
        Self {
            external_sources_policy: Arc::new(RwLock::new(None)),
            computer_snapshots: Arc::new(computer::ComputerSnapshots::new(
                snapshot.computer_pending_version.clone(),
            )),
            #[cfg(target_os = "android")]
            explicit_intent_filter_compat: Arc::new(dataloader_consumer::ExplicitIntentFilterCompatSlot::new()),
            #[cfg(target_os = "android")]
            package_property: Arc::new(package_property::PackageProperty::default()),
            snapshot: Arc::new(RwLock::new(snapshot)),
            module_info: Arc::new(module_info::ModuleInfoProvider::default()),
            mutation_lock,
            changed_packages: Arc::new(changed_packages_tracker::ChangedPackagesTracker::default()),
            install_lock: PackageInstallLock::default(),
            package_usage: Arc::new(Mutex::new(shutdown::PackageUsageHistory::default())),
            package_list_persistence: Arc::new(Mutex::new(None)),
            shutdown_persistence: Arc::new(Mutex::new(None)),
            #[cfg(target_os = "android")]
            safe_mode: Arc::new(AtomicBool::new(false)),
            #[cfg(target_os = "android")]
            system_ready: Arc::new(AtomicBool::new(false)),
            frozen_packages: Arc::new(Mutex::new(BTreeMap::new())),
            settings_persistence: Arc::new(Mutex::new(None)),
            restrictions_persistence: Arc::new(Mutex::new(None)),
            #[cfg(target_os = "android")]
            user_app_data_context: None,
            staging: None,
        }
    }

    /// Creates the service with complete staged-install and apexd authority.
    pub fn with_staging(snapshot: PackageSnapshot, staging: StagingAuthority) -> Self {
        Self::with_staging_and_mutation_lock(snapshot, staging, PackageMutationLock::default())
    }

    /// Creates the complete staged service using the Package monitor which guarded User loading.
    pub fn with_staging_and_mutation_lock(
        snapshot: PackageSnapshot,
        staging: StagingAuthority,
        mutation_lock: PackageMutationLock,
    ) -> Self {
        Self::with_staging_and_locks(
            snapshot,
            staging,
            mutation_lock,
            PackageInstallLock::default(),
        )
    }

    fn with_staging_and_locks(
        snapshot: PackageSnapshot,
        staging: StagingAuthority,
        mutation_lock: PackageMutationLock,
        install_lock: PackageInstallLock,
    ) -> Self {
        Self {
            external_sources_policy: Arc::new(RwLock::new(None)),
            computer_snapshots: Arc::new(computer::ComputerSnapshots::new(
                snapshot.computer_pending_version.clone(),
            )),
            #[cfg(target_os = "android")]
            explicit_intent_filter_compat: Arc::new(dataloader_consumer::ExplicitIntentFilterCompatSlot::new()),
            #[cfg(target_os = "android")]
            package_property: Arc::new(package_property::PackageProperty::default()),
            snapshot: Arc::new(RwLock::new(snapshot)),
            module_info: Arc::new(module_info::ModuleInfoProvider::default()),
            mutation_lock,
            changed_packages: Arc::new(changed_packages_tracker::ChangedPackagesTracker::default()),
            install_lock,
            package_usage: Arc::new(Mutex::new(shutdown::PackageUsageHistory::default())),
            package_list_persistence: Arc::new(Mutex::new(None)),
            shutdown_persistence: Arc::new(Mutex::new(None)),
            #[cfg(target_os = "android")]
            safe_mode: Arc::new(AtomicBool::new(false)),
            #[cfg(target_os = "android")]
            system_ready: Arc::new(AtomicBool::new(false)),
            frozen_packages: Arc::new(Mutex::new(BTreeMap::new())),
            settings_persistence: Arc::new(Mutex::new(None)),
            restrictions_persistence: Arc::new(Mutex::new(None)),
            #[cfg(target_os = "android")]
            user_app_data_context: None,
            staging: Some(staging),
        }
    }

    /// Returns the Package-owned snapshot boundary consumed by PackageManagerBg.
    pub fn snapshot_authority(&self) -> PackageSnapshotAuthority {
        PackageSnapshotAuthority {
            external_sources_policy: self.external_sources_policy.clone(),
            snapshot: Arc::clone(&self.snapshot),
            computer_snapshots: self.computer_snapshots.clone(),
            #[cfg(target_os = "android")]
            explicit_intent_filter_compat: self.explicit_intent_filter_compat.clone(),
            #[cfg(target_os = "android")]
            package_property: self.package_property.clone(),
            mutation_lock: self.mutation_lock.clone(),
            changed_packages: Arc::clone(&self.changed_packages),
            install_lock: self.install_lock.clone(),
            package_usage: Arc::clone(&self.package_usage),
            package_list_persistence: Arc::clone(&self.package_list_persistence),
            #[cfg(target_os = "android")]
            safe_mode: Arc::clone(&self.safe_mode),
            #[cfg(target_os = "android")]
            system_ready: Arc::clone(&self.system_ready),
            frozen_packages: Arc::clone(&self.frozen_packages),
            settings_persistence: Arc::clone(&self.settings_persistence),
            restrictions_persistence: Arc::clone(&self.restrictions_persistence),
            #[cfg(target_os = "android")]
            user_app_data_context: self.user_app_data_context.clone(),
        }
    }

    /// Attaches Package's delayed settings writer before any Permission definition can request
    /// `PackageManagerInternal.writeSettings`. The writer has its own typed token on the existing
    /// API-34 `PackageHandler`; Package does not create a replacement thread.
    pub fn attach_package_settings_persistence(
        &self,
        background_handler: &Handler,
        system_dir: impl AsRef<std::path::Path>,
        domain_verification: Arc<dyn PackageDomainVerificationSettingsParticipant>,
    ) -> Result<(), String> {
        let persistence = settings_persistence::PackageSettingsPersistence::new(
            &self.snapshot,
            self.mutation_lock.clone(),
            background_handler,
            system_dir,
            domain_verification,
        )?;
        let mut slot = self
            .settings_persistence
            .lock()
            .map_err(|_| "Package settings persistence lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err("Package settings persistence is already attached".to_owned());
        }
        *slot = Some(persistence);
        Ok(())
    }

    /// Attaches PackageManager's delayed restrictions writer to the process-shared
    /// `BackgroundThread` Handler. The shared host must call this exactly once before component
    /// launch can clear a package's stopped state.
    pub fn attach_package_restrictions_persistence(
        &self,
        background_handler: &Handler,
        system_dir: impl AsRef<std::path::Path>,
    ) -> Result<(), String> {
        let persistence = restrictions_persistence::PackageRestrictionsPersistence::new(
            &self.snapshot,
            self.mutation_lock.clone(),
            background_handler,
            system_dir,
        )?;
        let mut slot = self
            .restrictions_persistence
            .lock()
            .map_err(|_| "Package restrictions persistence lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err("Package restrictions persistence is already attached".to_owned());
        }
        *slot = Some(persistence);
        Ok(())
    }

    /// Completes the one shutdown capability after scanning. Its Settings, restrictions and
    /// package-list writers were allocated during prepare and retain their original Handlers
    /// and attached live sources. Only PackageUsage is read here, in the original post-scan slot.
    #[cfg(target_os = "android")]
    fn complete_package_shutdown_persistence(
        &self,
        system_dir: impl AsRef<std::path::Path>,
    ) -> Result<(), String> {
        let system_dir = system_dir.as_ref();
        if self
            .shutdown_persistence
            .lock()
            .map_err(|_| "Package shutdown persistence lock poisoned".to_owned())?
            .is_some()
        {
            return Err("Package shutdown persistence is already attached".to_owned());
        }
        let settings = self
            .settings_persistence
            .lock()
            .map_err(|_| "Package settings persistence lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "Package settings persistence must be attached before shutdown".to_owned()
            })?;
        let restrictions = self
            .restrictions_persistence
            .lock()
            .map_err(|_| "Package restrictions persistence lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "Package restrictions persistence must be attached before shutdown".to_owned()
            })?;
        let package_list = self
            .package_list_persistence
            .lock()
            .map_err(|_| "Package list persistence lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "Package list persistence must be allocated during prepare before shutdown".to_owned()
            })?;
        let usage = {
            let snapshot = self
                .snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
            shutdown::PackageUsageHistory::load(system_dir, &snapshot.settings)
                .map_err(|error| format!("Package usage read failed before publication: {error}"))?
        };
        *self
            .package_usage
            .lock()
            .map_err(|_| "Package usage lock poisoned".to_owned())? = usage;

        let persistence = shutdown::NativePackageShutdownPersistence::new(
            &self.snapshot,
            self.mutation_lock.clone(),
            Arc::clone(&self.package_usage),
            settings,
            restrictions,
            package_list,
            system_dir,
        );
        let mut slot = self
            .shutdown_persistence
            .lock()
            .map_err(|_| "Package shutdown persistence lock poisoned".to_owned())?;
        *slot = Some(persistence);
        Ok(())
    }

    fn shutdown_persistence(
        &self,
    ) -> Result<Arc<shutdown::NativePackageShutdownPersistence>, String> {
        self.shutdown_persistence
            .lock()
            .map_err(|_| "Package shutdown persistence lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "Package shutdown persistence is not attached".to_owned())
    }

    /// Returns the exact Package-owned outer monitor passed to in-process User construction.
    pub fn mutation_lock(&self) -> PackageMutationLock {
        self.mutation_lock.clone()
    }

    /// Returns UserDataPreparer's narrow whole-batch capability over this Package owner's exact
    /// `mInstallLock`. Integration must pair it with this same authority's UserPackageEffects.
    pub fn user_data_install_lock(&self) -> PackageUserDataInstallLock {
        PackageUserDataInstallLock {
            snapshot: Arc::downgrade(&self.snapshot),
            install_lock: self.install_lock.clone(),
        }
    }

    /// Atomically publishes a newly validated owner snapshot.
    pub fn replace_snapshot(&self, snapshot: PackageSnapshot) -> binder::Result<()> {
        self.install_lock.with_lock(|| {
            self.mutation_lock.with_lock(|| {
                self.snapshot
                    .write()
                    .map_err(|_| remote_error("package snapshot write lock poisoned"))?
                    .replace_live_state(snapshot);
                Ok(())
            })
        })
    }

    /// Wraps the owner in the Rust AIDL binder generated from AOSP's existing interface.
    pub fn into_binder(self) -> Strong<dyn IPackageManagerNative> {
        BnPackageManagerNative::new_binder(self, BinderFeatures::default())
    }

    fn snapshot(&self) -> binder::Result<std::sync::RwLockReadGuard<'_, PackageSnapshot>> {
        self.snapshot
            .read()
            .map_err(|_| remote_error("package snapshot read lock poisoned"))
    }

    fn unsupported(method: &str) -> Status {
        remote_error(&format!(
            "{method} has no authoritative Native package state yet"
        ))
    }

    fn staging(&self, method: &str) -> binder::Result<&StagingAuthority> {
        self.staging
            .as_ref()
            .ok_or_else(|| Self::unsupported(method))
    }

    fn calling_uid() -> binder::Result<i32> {
        i32::try_from(ThreadState::get_calling_uid())
            .map_err(|_| remote_error("Binder caller UID exceeds signed Android UID range"))
    }
}

/// Inputs known before User and Permission are composed during the API-34 Package boot phase.
///
/// The `PackageMutationLock` is the one opaque PMS monitor passed to User construction. The
/// Package main and PackageManagerBg Handlers are already backed by their API-34 owner
/// ServiceThreads. The process-shared `android.bg` Handler is supplied separately for the two
/// Settings.RuntimePermissionPersistence callbacks at the later Settings construction point;
/// Package only attaches typed state and never creates a replacement thread.
#[cfg(target_os = "android")]
pub struct PackageSystemServerScanPreparation {
    inputs: PackageSystemServerCoreInputs,
    service: PackageManagerNativeService,
    package_callbacks: Arc<PackageSystemDataLoaderRemovalPackageCallbacksEndpoint>,
    enabled_settings: Arc<enabled_settings::EnabledSettings>,
}

#[cfg(target_os = "android")]
impl PackageSystemServerScanPreparation {
    /// Borrows the already allocated PMS authority; its Settings have not yet been read.
    pub fn snapshot_authority(&self) -> PackageSnapshotAuthority {
        self.service.snapshot_authority()
    }

    /// The same PMS authority retained by the early User constructor, without a scan gate.
    pub fn user_package_authority(&self) -> PackageSnapshotAuthority {
        self.snapshot_authority()
    }

    /// The same Package source retained by Permission before its post-scan boot reconciliation.
    pub fn permission_package_authority(&self) -> PackageSnapshotAuthority {
        self.snapshot_authority()
    }

    /// Original Settings writer already backed by the PackageManager Handler.
    pub fn permission_settings_authority(&self) -> PackageSnapshotAuthority {
        self.snapshot_authority()
    }

    /// Same writer for Domain's connection, installed after winning Settings/legacy replay.
    pub fn domain_verification_settings_authority(&self) -> PackageSnapshotAuthority {
        self.snapshot_authority()
    }

    /// The original mInstallLock allocation, not a second UserDataPreparer lock.
    pub fn user_data_install_lock(&self) -> PackageUserDataInstallLock {
        self.service.user_data_install_lock()
    }
}

/// Real boot inputs retained by the one PMS field-construction continuation.
#[cfg(target_os = "android")]
pub struct PackageSystemServerCoreInputs {
    /// Original PMS Injector's system Context; Storage is fetched when AppDataHelper runs.
    pub context: native_framework::native_context_impl::NativeApplicationContext,
    /// ActivityThread's existing mH, used by the cached StorageManager constructor.
    pub main_executor: HandlerExecutor,
    /// Settings.Global.DEVICE_PROVISIONED, read only after original PMS mSystemReady.
    pub device_provisioned: Arc<dyn Fn() -> Result<bool, CallbackFailure> + Send + Sync>,
    /// D01's one immutable boot ABI snapshot. Package wraps this exact allocation once with its
    /// filesystem/selection policy and reuses that wrapper for boot, install, and AMS facts.
    pub runtime_abi_facts: Arc<BootRuntimeAbiFacts>,
    /// The one Package preflight whose idmaps were already borrowed by Integration/User resource
    /// loading. Package consumes its active-APEX facts and never executes idmap2 again.
    pub boot_preflight: PackageBootPreflight,
    /// The single RRO-resolved framework configuration snapshot constructed by Integration from
    /// `boot_preflight`'s ordered idmaps. Package consumes this exact generation after AMS has
    /// projected its AppExitInfo capacity for this boot transaction. Original live Context
    /// queries (including PackageManagerInternal) use context_resources instead of this snapshot.
    pub framework_config: FrameworkPackageConfig,
    /// The same original PMI object already published before User construction. Scanning must
    /// install its Computer on this object, not publish a second local service.
    pub package_internal: PackageConstruction,
    /// Original Context Resources array consumed by getInstantAppResolver during construction.
    pub instant_app_resolver_packages:
        Arc<dyn Fn() -> Result<Vec<Option<String>>, String> + Send + Sync>,
    /// Complete, validated UserManager user IDs, including user zero.
    pub user_ids: Vec<u32>,
    /// The single PMS mutation monitor shared with UserManager.
    pub mutation_lock: PackageMutationLock,
    /// `PackageHandler` on the `PackageManager` ServiceThread (default priority, allow I/O).
    pub package_handler: Handler,
    /// Background Handler on the `PackageManagerBg` ServiceThread (background priority, allow
    /// I/O), including the AOSP background callback routing.
    pub package_manager_bg_handler: Handler,
    /// The process-shared `android.bg` BackgroundThread Handler. Package uses this exact Looper
    /// for Settings.RuntimePermissionPersistence's two distinct Handler identities: the
    /// per-user debounce and the final persistence callback. It must not be replaced by
    /// PackageManagerBg or a Package-local thread.
    pub runtime_permissions_background_handler: Handler,
    /// The original Services FileIntegrity function; Permission's default Injector retains
    /// its SDK gate. No persistence factory is run while assembling these host inputs.
    pub runtime_permissions_file_integrity: fn(&native_file_path_client::FilePath)
        -> Result<(), CallbackFailure>,
    /// DomainVerification's already-composed participant. Package invokes it during its one
    /// resilient Settings restore and every outer settings write; no Domain server dependency is
    /// linked into this crate.
    pub domain_verification_settings: Arc<dyn PackageDomainVerificationSettingsParticipant>,
    /// The one live DomainVerification ID allocator used by Package boot when it must persist a
    /// missing `domainSetId`. Package's install and updated-system rollback reconciliation APIs
    /// require the same source. Its bridge delegates directly to
    /// `NativeDomainVerificationPackageAdapter::generate_new_id`; Package cannot use a
    /// Binder/host UUID or a fallback generator.
    pub domain_verification_domain_set_id_source: Arc<dyn PackageDomainSetIdSource>,
    /// The one parser-time DomainVerification legacy-status callback. Package invokes it only
    /// after a winning outer `packages.xml` candidate parses, under the PMS monitor and before
    /// its settings-write attachment; it receives no Package snapshot or XML ownership.
    pub domain_verification_legacy_status_adapter:
        Arc<dyn PackageDomainVerificationLegacyStatusAdapter>,
    /// The one real local DomainVerification lifecycle adapter, retained by Package for the
    /// recovered scan, install/update, and verifier-proxy edges. Its implementation owns queueing
    /// into DomainVerification; Package only supplies ordered lifecycle events. Complete removal
    /// instead uses the synchronous settings-participant transaction above.
    pub domain_verification_lifecycle: Arc<dyn PackageDomainVerificationLifecycleAdapter>,
}

/// Package-owned deferred half of API-34 `AppDataHelper.fixAppsDataOnBoot()`.
///
/// The SystemServer host submits this value unchanged to the process-shared
/// `SystemServerInitThreadPool` and returns its future to Package's original PMS field through
/// `attach_app_data_prepare_future`. Package owns the subsequent goingCallback wait; it never
/// creates, owns, or shuts down an executor thread.
#[cfg(target_os = "android")]
pub struct PackageAppDataPrepareTask {
    snapshot_authority: PackageSnapshotAuthority,
    abi_environment: Arc<PackageAbiEnvironment>,
    storage_flags: i32,
    file_encrypted: bool,
    deferred_packages: Vec<String>,
}

#[cfg(target_os = "android")]
impl PackageAppDataPrepareTask {
    /// Performs installd GID fixup followed by non-core user-zero AppData preparation.
    ///
    /// `fixupAppData` is best effort in AOSP. Invalid Package owner facts fail the task so the
    /// host's mandatory future wait cannot report false readiness.
    pub fn run(self) -> Result<(), String> {
        let data = PackageDataOwner::native();
        if let Err(error) = data.fixup_app_data(STORAGE_DE | STORAGE_CE) {
            log::warn!("deferred boot AppData GID fixup failed: {error}");
        }
        if self.deferred_packages.is_empty() {
            return Ok(());
        }

        // AOSP re-snapshots each deferred package, not the whole deferred list at once. Release
        // the Package read lock between names so an install/removal completed by another thread
        // remains visible at that name's original check point. No installd call holds this lock.
        let mut pending: Vec<(BootAppDataCreateRequest, bool, bool)> = Vec::new();
        let mut prepared_count = 0;
        let user = AppDataPrepareUser {
            user_id: 0,
            storage_flags: self.storage_flags,
            instant_app: false,
        };
        for name in &self.deferred_packages {
            let selected = {
                let snapshot = self
                    .snapshot_authority
                    .snapshot
                    .read()
                    .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
                let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
                    "Package deferred AppData task has no scanned manifest authority".to_owned()
                })?;
                if let Some(record) = snapshot.packages.package(name) {
                    let setting = snapshot.settings.package(name).ok_or_else(|| {
                        format!("Package deferred AppData package {name:?} has no settings record")
                    })?;
                    let state = snapshot.user_states.state(0, name).ok_or_else(|| {
                        format!(
                            "Package deferred AppData task has no system-user state for {name:?}"
                        )
                    })?;
                    if !state.installed {
                        None
                    } else {
                        let manifest = manifests.package(name).ok_or_else(|| {
                            format!("Package deferred AppData package {name:?} has no manifest")
                        })?;
                        let native_library_path_32 =
                            match (setting.native_library_path(), setting.primary_cpu_abi()) {
                                (Some(root), Some(primary_abi)) => {
                                    let selected = self
                                        .abi_environment
                                        .process_instruction_set(Some(primary_abi))
                                        .map_err(|error| {
                                            format!(
                                            "Package deferred AppData ABI for {name:?}: {error}"
                                        )
                                        })?;
                                    if selected.bitness()
                                        == crate::native_package_state::abi::AbiBitness::Bit32
                                    {
                                        let root = PathBuf::from(root);
                                        Some(
                                            if Path::new(setting.code_path())
                                                .extension()
                                                .and_then(|value| value.to_str())
                                                == Some("apk")
                                            {
                                                root
                                            } else {
                                                root.join(selected.instruction_set())
                                            },
                                        )
                                    } else {
                                        None
                                    }
                                }
                                _ => None,
                            };
                        Some((
                            AppDataPackage {
                                volume_uuid: setting.volume_uuid().map(str::to_owned),
                                package_name: name.clone(),
                                app_id: record.app_id(),
                                seinfo: record.seinfo.clone(),
                                target_sdk_version: manifest.target_sdk_version,
                                uses_sdk_libraries: !manifest.uses_sdk_libraries.is_empty(),
                                native_library_path_32,
                                no_app_data_storage: manifest.no_app_data_storage,
                            },
                            setting.is_system(),
                            manifest.default_to_device_protected_storage,
                        ))
                    }
                } else {
                    // Package may have been removed between selection and this snapshot.
                    None
                }
            };
            let Some((package, is_system, default_to_de)) = selected else { continue };
            prepared_count += 1;
            if let Some(request) = data
                .boot_app_data_request(package.clone(), user)
                .map_err(|error| format!("deferred boot AppData contract failed: {error}"))?
            {
                pending.push((request, is_system, default_to_de));
            } else if is_system && !self.file_encrypted {
                // AOSP's no-storage completedFuture invokes thenRun immediately at enqueue.
                self.migrate_boot_app_data(&data, &package, default_to_de);
            }
        }

        self.snapshot_authority.with_install_lock(|| {
            for chunk in pending.chunks(256) {
                let requests: Vec<_> = chunk
                    .iter()
                    .map(|(request, _, _)| request.clone())
                    .collect();
                let results = match data.execute_boot_app_data_chunk(&requests) {
                    Ok(results) => results,
                    Err(error) => {
                        // AppDataHelper.executeBatchLI catches InstallerException, leaving
                        // uncompleted entries untouched; it does not fail the worker future.
                        log::warn!("deferred boot AppData batch failed: {error}");
                        break;
                    }
                };
                for ((request, is_system, default_to_de), result) in chunk.iter().zip(&results) {
                    let callback_succeeded =
                        self.finish_boot_app_data_result(&data, request, result)?;
                    if callback_succeeded && *is_system && !self.file_encrypted {
                        self.migrate_boot_app_data(&data, &request.package, *default_to_de);
                        // thenRun creates a fresh one-entry Installer.Batch and executes it
                        // synchronously while the outer install lock is still held.
                        match data.execute_boot_app_data_chunk(std::slice::from_ref(request)) {
                            Ok(second) => {
                                if let Some(result) = second.first() {
                                    self.finish_boot_app_data_result(&data, request, result)?;
                                }
                            }
                            Err(error) => log::warn!(
                                "deferred boot AppData second batch for {:?} failed: {error}",
                                request.package.package_name
                            ),
                        }
                    }
                }
            }
            Ok::<(), String>(())
        })?;
        log::info!("Deferred reconcileAppsData finished {prepared_count} packages");
        Ok(())
    }

    fn migrate_boot_app_data(
        &self,
        data: &PackageDataOwner,
        package: &AppDataPackage,
        default_to_de: bool,
    ) {
        let target = if default_to_de {
            STORAGE_DE
        } else {
            STORAGE_CE
        };
        if let Err(error) = data.migrate_app_data(
            package.volume_uuid.as_deref(),
            &package.package_name,
            0,
            target,
        ) {
            log::warn!(
                "deferred boot AppData migrate {:?}: {error}",
                package.package_name
            );
        }
    }

    fn recovery_ce_data_inode(&self, package_name: &str) -> Result<i64, String> {
        let snapshot = self
            .snapshot_authority
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        Ok(snapshot
            .user_states
            .state(0, package_name)
            .map_or(0, |state| state.ce_data_inode))
    }

    fn finish_boot_app_data_result(
        &self,
        data: &PackageDataOwner,
        request: &BootAppDataCreateRequest,
        result: &app_data::BootAppDataCreateResult,
    ) -> Result<bool, String> {
        let old_inode = if result.exception_code != 0 {
            self.recovery_ce_data_inode(&request.package.package_name)?
        } else {
            0
        };
        let report = data.complete_boot_app_data_create(request, result, old_inode);
        let has_inode = report.ce_data_inodes.contains_key(&request.user.user_id);
        // Java unboxes a missing Long in the CE condition: that callback fails and skips
        // contents/thenRun, but Installer.Batch still advances to its next result.
        let callback_succeeded = request.user.storage_flags & STORAGE_CE == 0 || has_inode;
        self.record_boot_app_data_completion(request, &report)?;
        if callback_succeeded {
            if let Some(issue) = data.prepare_boot_app_data_contents(request) {
                log::warn!(
                    "deferred boot AppData {:?} for {:?} user {:?}: {}",
                    issue.operation,
                    request.package.package_name,
                    issue.user_id,
                    issue.message
                );
            }
        }
        Ok(result.exception_code == 0 && callback_succeeded)
    }

    fn record_boot_app_data_completion(
        &self,
        request: &BootAppDataCreateRequest,
        report: &PrepareAppDataReport,
    ) -> Result<(), String> {
        for issue in &report.issues {
            log::warn!(
                "deferred boot AppData {:?} for {:?} user {:?}: {}",
                issue.operation,
                request.package.package_name,
                issue.user_id,
                issue.message
            );
        }
        let Some(inode) = report.ce_data_inodes.get(&0).copied() else { return Ok(()) };
        if request.user.storage_flags & STORAGE_CE == 0 || inode == -1 {
            return Ok(());
        }
        self.snapshot_authority.mutation_lock.with_lock(|| {
            let mut snapshot = self
                .snapshot_authority
                .snapshot
                .write()
                .map_err(|_| "Package snapshot write lock poisoned".to_owned())?;
            // Do not assign a previous package's CE inode to a same-name replacement.
            if snapshot
                .packages
                .package(&request.package.package_name)
                .map(|record| record.app_id())
                != Some(request.package.app_id)
            {
                return Ok(());
            }
            let Some(state) = snapshot.user_states.state(0, &request.package.package_name) else {
                return Ok(());
            };
            if state.ce_data_inode == inode {
                return Ok(());
            }
            let registry = snapshot
                .user_states
                .registry_mut(0)
                .ok_or_else(|| "Package system-user restrictions disappeared".to_owned())?;
            let mut next = registry.state(&request.package.package_name);
            next.ce_data_inode = inode;
            registry
                .set_state(request.package.package_name.clone(), next)
                .map_err(|error| error.to_string())?;
            snapshot.on_computer_state_changed();
            Ok::<(), String>(())
        })
    }
}

/// API-34 result categories returned by Package's internal all-user `deletePackageX` path.
///
/// SharedLibraries and InstantAppRegistry only continue their pruning loop after `Succeeded`.
/// Expected policy/state refusals remain values, while an unavailable owner or broken runtime
/// contract is returned as `Err` and must not be mistaken for permission to delete.
#[cfg(target_os = "android")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageInternalRemovalResult {
    /// The Package transaction committed and all mandatory post-commit work was accepted.
    Succeeded,
    /// DevicePolicy reported an active admin/owner/management-role holder.
    DevicePolicyManager,
    /// Package identity, version, user state, or immutable-system policy rejected the request.
    InternalError,
}

/// Shared Package-owned synchronous entry used by API-34's internal pruning authorities.
///
/// This is the one `DeletePackageHelper.deletePackageX(..., DELETE_ALL_USERS,
/// removedBySystem=true)` implementation. It retains Package's real install lock, snapshot,
/// PackageFreezer edge and Permission participant; it owns no caller policy and bypasses the
/// external PackageInstaller `ProtectedPackages`/ATMS admission stages exactly as AOSP does.
#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct PackageInternalRemovedBySystemAuthority {
    runtime: Arc<PackageSystemDataLoaderRemovalRuntime>,
}

#[cfg(target_os = "android")]
impl PackageInternalRemovedBySystemAuthority {
    /// Confirms that DevicePolicy, AMS, Permission and DomainVerification are all live.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.runtime.ensure_internal_removal_ready()
    }

    /// Executes the internal all-user removal synchronously for the active or exact version.
    pub fn delete_package_x(
        &self,
        package_name: &str,
        required_version_code: Option<i64>,
    ) -> Result<PackageInternalRemovalResult, JournalFailure> {
        self.runtime
            .execute_internal_removed_by_system(package_name, required_version_code)
    }
}

/// Mature Installer endpoint used by PackageManager's API-34 free-storage policy.
///
/// Package owns invocation order and flags; the implementation only forwards to the one live
/// installd connection. Keeping this owner-specific seam here avoids a Package -> Storage crate
/// dependency while preserving PMS's original Installer ownership.
#[cfg(target_os = "android")]
pub trait PackageFreeStorageInstaller: Send + Sync {
    /// Runs the existing synchronous installd `freeCache` transaction with PMS-selected flags.
    fn free_cache(
        &self,
        volume_uuid: Option<&str>,
        target_free_bytes: i64,
        flags: i32,
    ) -> Result<(), String>;
}

/// StorageManager-owned inputs used by PackageManagerService.freeStorage.
#[cfg(target_os = "android")]
pub trait PackageFreeStorageStorageSource: Send + Sync {
    /// `StorageManager.findPathForUuid(...).getUsableSpace()` for the current mounted volume.
    fn usable_space_bytes(&self, volume_uuid: Option<&str>) -> Result<i64, String>;

    /// Original LocalService handles/logs ExternalStorageServiceException before returning.
    /// Its own unchecked or logging failure remains the same canonical producer error.
    fn free_cache(&self, volume_uuid: Option<&str>, bytes: i64) -> Result<(), JournalFailure>;
}

/// SettingsProvider's three live Global values consumed by the low-storage pruning sequence.
#[cfg(target_os = "android")]
pub trait PackageFreeStorageSettingsSource: Send + Sync {
    /// Global `UNUSED_STATIC_SHARED_LIB_MIN_CACHE_PERIOD` with SettingsProvider's API-34 default.
    fn unused_static_shared_lib_min_cache_period_millis(&self) -> Result<i64, String>;
    /// Global `INSTALLED_INSTANT_APP_MIN_CACHE_PERIOD` with its API-34 default.
    fn installed_instant_app_min_cache_period_millis(&self) -> Result<i64, String>;
    /// Global `UNINSTALLED_INSTANT_APP_MIN_CACHE_PERIOD` with its API-34 default.
    fn uninstalled_instant_app_min_cache_period_millis(&self) -> Result<i64, String>;
}

/// PackageInstaller's private low-storage entry. PI retains session age and parent/child state;
/// Package supplies only the volume whose temporary stages may be reclaimed.
#[cfg(target_os = "android")]
pub trait PackageFreeStoragePackageInstallerSource: Send + Sync {
    /// Runs PI's owner-local low-storage stage selection and Storage reclamation transaction.
    fn free_stage_dirs(&self, volume_uuid: Option<&str>) -> Result<(), String>;
}

const STORAGE_ALLOCATE_AGGRESSIVE: i32 = 1;
const INSTALLER_FREE_CACHE_V2: i32 = 0x100;
const INSTALLER_FREE_CACHE_V2_DEFY_QUOTA: i32 = 0x200;

#[cfg(target_os = "android")]
#[derive(Default)]
struct PackageFreeStorageAttachments {
    installer: Option<Arc<dyn PackageFreeStorageInstaller>>,
    storage: Option<Arc<dyn PackageFreeStorageStorageSource>>,
    settings: Option<Arc<dyn PackageFreeStorageSettingsSource>>,
    package_installer: Option<Arc<dyn PackageFreeStoragePackageInstallerSource>>,
}

/// PackageManagerInternal's sole synchronous API-34 `freeStorage` authority.
///
/// This value is cloneable only as another handle to the same Package allocation. Its exact-once
/// late attachments reflect AOSP construction order: Installer and PMS exist first,
/// StorageManager/SettingsProvider and PI recovery become available later. Calls fail before any
/// mutation unless the complete sequence can be executed; no partial local fallback is used.
#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct PackageFreeStorageAuthority {
    runtime: Arc<PackageFreeStorageRuntime>,
}

#[cfg(target_os = "android")]
struct PackageFreeStorageRuntime {
    snapshot_authority: PackageSnapshotAuthority,
    internal_removal: PackageInternalRemovedBySystemAuthority,
    enable_free_cache_v2: bool,
    attachments: Mutex<PackageFreeStorageAttachments>,
}

#[cfg(target_os = "android")]
impl PackageFreeStorageRuntime {
    fn attach_installer(
        &self,
        installer: Arc<dyn PackageFreeStorageInstaller>,
    ) -> Result<(), String> {
        let mut attachments = self
            .attachments
            .lock()
            .map_err(|_| "Package free-storage attachment lock poisoned".to_owned())?;
        if attachments.installer.is_some() {
            return Err("Package free-storage Installer was already attached".to_owned());
        }
        attachments.installer = Some(installer);
        Ok(())
    }

    fn attach_storage(
        &self,
        storage: Arc<dyn PackageFreeStorageStorageSource>,
    ) -> Result<(), String> {
        let mut attachments = self
            .attachments
            .lock()
            .map_err(|_| "Package free-storage attachment lock poisoned".to_owned())?;
        if attachments.storage.is_some() {
            return Err("Package free-storage Storage was already attached".to_owned());
        }
        attachments.storage = Some(storage);
        Ok(())
    }

    fn attach_settings(
        &self,
        settings: Arc<dyn PackageFreeStorageSettingsSource>,
    ) -> Result<(), String> {
        let mut attachments = self
            .attachments
            .lock()
            .map_err(|_| "Package free-storage attachment lock poisoned".to_owned())?;
        if attachments.settings.is_some() {
            return Err("Package free-storage Settings was already attached".to_owned());
        }
        attachments.settings = Some(settings);
        Ok(())
    }

    fn attach_package_installer(
        &self,
        package_installer: Arc<dyn PackageFreeStoragePackageInstallerSource>,
    ) -> Result<(), String> {
        let mut attachments = self
            .attachments
            .lock()
            .map_err(|_| "Package free-storage attachment lock poisoned".to_owned())?;
        if attachments.package_installer.is_some() {
            return Err("Package free-storage PackageInstaller was already attached".to_owned());
        }
        attachments.package_installer = Some(package_installer);
        Ok(())
    }

    fn sources(
        &self,
    ) -> Result<
        (
            Arc<dyn PackageFreeStorageInstaller>,
            Arc<dyn PackageFreeStorageStorageSource>,
            Arc<dyn PackageFreeStorageSettingsSource>,
            Arc<dyn PackageFreeStoragePackageInstallerSource>,
        ),
        String,
    > {
        let attachments = self
            .attachments
            .lock()
            .map_err(|_| "Package free-storage attachment lock poisoned".to_owned())?;
        Ok((
            attachments
                .installer
                .clone()
                .ok_or_else(|| "Package free-storage Installer is not attached".to_owned())?,
            attachments
                .storage
                .clone()
                .ok_or_else(|| "Package free-storage Storage is not attached".to_owned())?,
            attachments
                .settings
                .clone()
                .ok_or_else(|| "Package free-storage Settings is not attached".to_owned())?,
            attachments.package_installer.clone().ok_or_else(|| {
                "Package free-storage PackageInstaller is not attached".to_owned()
            })?,
        ))
    }

    fn enough_space(
        storage: &dyn PackageFreeStorageStorageSource,
        volume_uuid: Option<&str>,
        bytes: i64,
    ) -> Result<bool, String> {
        storage
            .usable_space_bytes(volume_uuid)
            .map(|usable| usable >= bytes)
    }

    fn free_storage(
        &self,
        volume_uuid: Option<&str>,
        bytes: i64,
        flags: i32,
    ) -> Result<(), JournalFailure> {
        validate_free_storage_request(volume_uuid, bytes, flags)?;
        let (installer, storage, settings, package_installer) = self.sources()?;
        if Self::enough_space(storage.as_ref(), volume_uuid, bytes)? {
            return Ok(());
        }

        if !self.enable_free_cache_v2 {
            self.snapshot_authority.with_install_lock(|| {
                if let Err(error) = installer.free_cache(volume_uuid, bytes, 0) {
                    log::warn!("Package legacy freeCache failed: {error}");
                }
            });
            return if Self::enough_space(storage.as_ref(), volume_uuid, bytes)? {
                Ok(())
            } else {
                Err(format!(
                    "Failed to free {bytes} bytes on Storage volume {volume_uuid:?}"
                ).into())
            };
        }

        let internal_volume = volume_uuid.is_none();
        let aggressive = flags & STORAGE_ALLOCATE_AGGRESSIVE != 0;

        // PMS steps 1-3. Native Package parsing has no persistent parsed-APK cache, so only the
        // product preloads file cache has a real directory to clear.
        if internal_volume && (aggressive || preloads_file_cache_expired()?) {
            delete_directory_contents(Path::new("/data/preloads/file_cache"));
            if Self::enough_space(storage.as_ref(), volume_uuid, bytes)? {
                return Ok(());
            }
        }

        // Cached app data above quotas. InstallerException is ignored by AOSP and the following
        // usable-space observation decides whether to continue.
        self.snapshot_authority.with_install_lock(|| {
            if let Err(error) = installer.free_cache(volume_uuid, bytes, INSTALLER_FREE_CACHE_V2) {
                log::warn!("Package freeCache above quota failed: {error}");
            }
        });
        if Self::enough_space(storage.as_ref(), volume_uuid, bytes)? {
            return Ok(());
        }

        if internal_volume {
            let period = settings.unused_static_shared_lib_min_cache_period_millis()?;
            if self.prune_unused_static_shared_libraries(storage.as_ref(), bytes, period)? {
                return Ok(());
            }

            let period = settings.installed_instant_app_min_cache_period_millis()?;
            if self.prune_installed_instant_apps(storage.as_ref(), bytes, period)? {
                return Ok(());
            }
        }

        // Cached app data below quotas.
        self.snapshot_authority.with_install_lock(|| {
            if let Err(error) = installer.free_cache(
                volume_uuid,
                bytes,
                INSTALLER_FREE_CACHE_V2 | INSTALLER_FREE_CACHE_V2_DEFY_QUOTA,
            ) {
                log::warn!("Package freeCache below quota failed: {error}");
            }
        });
        if Self::enough_space(storage.as_ref(), volume_uuid, bytes)? {
            return Ok(());
        }

        if internal_volume {
            let period = settings.uninstalled_instant_app_min_cache_period_millis()?;
            if self.prune_uninstalled_instant_app_metadata(storage.as_ref(), bytes, period)? {
                return Ok(());
            }
        }

        let usable = storage.usable_space_bytes(volume_uuid)?;
        let free_bytes_required = bytes.wrapping_sub(usable);
        if free_bytes_required > 0 {
            storage.free_cache(volume_uuid, free_bytes_required)?;
        }
        package_installer.free_stage_dirs(volume_uuid)?;

        if Self::enough_space(storage.as_ref(), volume_uuid, bytes)? {
            Ok(())
        } else {
            Err(format!(
                "Failed to free {bytes} bytes on Storage volume {volume_uuid:?}"
            ).into())
        }
    }

    fn prune_unused_static_shared_libraries(
        &self,
        storage: &dyn PackageFreeStorageStorageSource,
        needed_space: i64,
        max_cache_period: i64,
    ) -> Result<bool, JournalFailure> {
        let snapshot = self
            .snapshot_authority
            .snapshot
            .read()
            .map_err(|_| "Package snapshot lock poisoned".to_owned())?
            .clone();
        self.prune_shared_library_snapshot(&snapshot, needed_space, max_cache_period, || {
            Self::enough_space(storage, None, needed_space)
        })
    }

    // Same SharedLibrariesImpl algorithm for startup and freeStorage. The caller has already
    // obtained its Computer and resolved the volume in the original evaluation order.
    fn prune_shared_library_snapshot(
        &self,
        snapshot: &PackageSnapshot,
        _needed_space: i64,
        max_cache_period: i64,
        mut enough_space: impl FnMut() -> Result<bool, String>,
    ) -> Result<bool, JournalFailure> {
        let now = wall_clock_millis()?;
        let candidates = {
            let libraries = snapshot.shared_libraries.as_ref().ok_or_else(|| {
                "Package shared-library authority is incomplete for freeStorage".to_owned()
            })?;
            let mut candidates = Vec::new();
            for library in libraries.libraries() {
                let package_name = match library.kind() {
                    SharedLibraryKind::Static => snapshot.resolve_internal_package_name(
                        library.declaring_package_name(),
                        Some(library.declaring_package_version()),
                        BinderTransactionContext::capture().calling_uid() as i32,
                    )?,
                    SharedLibraryKind::Sdk => library.declaring_package_name().to_owned(),
                    _ => continue,
                };
                let Some(setting) = snapshot.settings.package(&package_name) else {
                    continue; // Original getLibraryPackage returned null.
                };
                if setting.is_system()
                    || now.wrapping_sub(setting.last_update_time_millis()) < max_cache_period
                {
                    continue;
                }
                let manifest = snapshot
                    .manifests
                    .as_ref()
                    .and_then(|m| m.package(&package_name))
                    .ok_or_else(|| {
                        "SharedLibraries prune PackageState.getPkg is null".to_owned()
                    })?;
                candidates.push((
                    manifest.package_name.clone(),
                    library.declaring_package_version(),
                ));
            }
            candidates
        };
        for (package_name, version_code) in candidates {
            if self
                .internal_removal
                .delete_package_x(&package_name, Some(version_code))?
                == PackageInternalRemovalResult::Succeeded
                && enough_space()?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn prune_installed_instant_apps(
        &self,
        storage: &dyn PackageFreeStorageStorageSource,
        needed_space: i64,
        max_cache_period: i64,
    ) -> Result<bool, JournalFailure> {
        validate_cache_period(max_cache_period, "installed instant app")?;
        let now = wall_clock_millis()?;
        let mut candidates = {
            let snapshot = self.snapshot_authority.snapshot.read().map_err(|_| {
                "Package snapshot read lock poisoned while pruning instant apps".to_owned()
            })?;
            let usage =
                self.snapshot_authority.package_usage.lock().map_err(|_| {
                    "Package usage lock poisoned while pruning instant apps".to_owned()
                })?;
            usage.ensure_ready()?;
            let mut candidates = Vec::new();
            for (package_name, _) in snapshot.packages.packages() {
                let latest_use = usage.latest_use_time_millis(package_name);
                if now.wrapping_sub(latest_use) < max_cache_period {
                    continue;
                }
                let mut installed = false;
                let mut only_instant = true;
                let mut earliest_first_install = i64::MAX;
                for user_id in snapshot.user_states.user_ids() {
                    let Some(state) = snapshot.user_states.state(user_id, package_name) else {
                        continue;
                    };
                    if !state.installed {
                        continue;
                    }
                    installed = true;
                    if !state.instant_app {
                        only_instant = false;
                        break;
                    }
                    earliest_first_install =
                        earliest_first_install.min(state.first_install_time_millis);
                }
                if installed && only_instant {
                    candidates.push((latest_use, earliest_first_install, package_name.to_owned()));
                }
            }
            candidates
        };
        candidates.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then_with(|| left.1.cmp(&right.1))
                .then_with(|| left.2.cmp(&right.2))
        });
        for (_, _, package_name) in candidates {
            if self
                .internal_removal
                .delete_package_x(&package_name, None)?
                == PackageInternalRemovalResult::Succeeded
                && Self::enough_space(storage, None, needed_space)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn prune_uninstalled_instant_app_metadata(
        &self,
        storage: &dyn PackageFreeStorageStorageSource,
        needed_space: i64,
        max_cache_period: i64,
    ) -> Result<bool, String> {
        validate_cache_period(max_cache_period, "uninstalled instant app")?;
        let now = wall_clock_millis()?;
        let user_ids = self
            .snapshot_authority
            .snapshot
            .read()
            .map_err(|_| {
                "Package snapshot read lock poisoned while pruning instant metadata".to_owned()
            })?
            .user_states
            .user_ids()
            .collect::<Vec<_>>();
        for user_id in user_ids {
            let root = PathBuf::from(format!("/data/system/users/{user_id}/instant"));
            let entries = match std::fs::read_dir(&root) {
                Ok(entries) => entries,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    log::warn!("reading instant-app metadata directory {:?}: {error}", root);
                    continue;
                }
            };
            for entry in entries {
                let Ok(entry) = entry else { continue };
                let path = entry.path();
                if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                    continue;
                }
                let metadata = path.join("metadata.xml");
                let Ok(modified) = metadata.metadata().and_then(|metadata| metadata.modified()) else {
                    continue;
                };
                let modified = modified
                    .duration_since(UNIX_EPOCH)
                    .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64)
                    .unwrap_or(0);
                if now.wrapping_sub(modified) <= max_cache_period {
                    continue;
                }
                if let Err(error) = std::fs::remove_dir_all(&path) {
                    log::warn!("deleting instant-app metadata {:?}: {error}", path);
                    continue;
                }
                if Self::enough_space(storage, None, needed_space)? {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

#[cfg(target_os = "android")]
impl PackageFreeStorageAuthority {
    /// Verifies all four original-owner endpoints are attached without mutating storage.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.runtime.sources().map(|_| ())
    }

    /// Executes API-34 PackageManagerService.freeStorage synchronously in its original order.
    pub fn free_storage(
        &self,
        volume_uuid: Option<&str>,
        bytes: i64,
        flags: i32,
    ) -> Result<(), JournalFailure> {
        self.runtime.free_storage(volume_uuid, bytes, flags)
    }
}

#[cfg(target_os = "android")]
fn validate_free_storage_request(
    volume_uuid: Option<&str>,
    bytes: i64,
    flags: i32,
) -> Result<(), String> {
    if bytes < 0 {
        return Err("Package freeStorage requested negative bytes".to_owned());
    }
    if flags & !STORAGE_ALLOCATE_AGGRESSIVE != 0 {
        return Err(format!(
            "Package freeStorage received unsupported Storage allocate flags {flags:#x}"
        ));
    }
    if volume_uuid.map_or(false, |uuid| {
        uuid.is_empty() || uuid.contains('/') || uuid.contains('\\') || uuid.contains('\0')
    }) {
        return Err("Package freeStorage received an invalid private-volume UUID".to_owned());
    }
    Ok(())
}

#[cfg(target_os = "android")]
fn validate_cache_period(period: i64, kind: &str) -> Result<(), String> {
    if period < 0 {
        Err(format!("Package {kind} cache period is negative"))
    } else {
        Ok(())
    }
}

#[cfg(target_os = "android")]
fn wall_clock_millis() -> Result<i64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("Package wall clock precedes Unix epoch: {error}"))?
        .as_millis()
        .try_into()
        .map_err(|_| "Package wall clock exceeds Java long milliseconds".to_owned())
}

#[cfg(target_os = "android")]
fn preloads_file_cache_expired() -> Result<bool, String> {
    rustutils::system_properties::read_bool("persist.sys.preloads.file_cache_expired", false)
        .map_err(|error| format!("reading preloads file-cache expiry failed: {error}"))
}

#[cfg(target_os = "android")]
fn delete_directory_contents(directory: &Path) {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            log::warn!("reading Package cache directory {:?}: {error}", directory);
            return;
        }
    };
    for entry in entries {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let result = match entry.file_type() {
            Ok(kind) if kind.is_dir() && !kind.is_symlink() => std::fs::remove_dir_all(&path),
            Ok(_) => std::fs::remove_file(&path),
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            log::warn!("deleting Package cache entry {:?}: {error}", path);
        }
    }
}

/// Package's retained asynchronous entry for the system-DataLoader unrecoverable transition.
///
/// PackageInstaller retains this narrow notifier after construction and invokes it only for the
/// API-34 `IMAGE_READY` terminal case.  The notifier retains the same PackageHandler, snapshot
/// authority, and Package-owned internal delete authority. DevicePolicy, D03 and Permission keep
/// their original API-34 late-construction attachments; the notifier never retains a
/// PackageInstaller session, registry, or copied Package snapshot.
#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct PackageSystemDataLoaderRemovalNotifier {
    runtime: Arc<PackageSystemDataLoaderRemovalRuntime>,
}

#[cfg(target_os = "android")]
impl PackageSystemDataLoaderRemovalNotifier {
    /// Confirms that Package can perform the asynchronous DeletePackageHelper-style transition.
    ///
    /// This has no mutation or queue side effect. It only verifies the same boot-inventory and
    /// write-once effects gates that [`Self::on_system_data_loader_unrecoverable`] checks before
    /// accepting PackageInstaller's callback.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.runtime.ensure_internal_removal_ready()
    }

    /// Posts API-34's all-user system-DataLoader deletion onto the existing PackageHandler.
    ///
    /// A missing effect attachment, an incomplete Domain boot inventory, or a rejected Handler
    /// post is returned to PackageInstaller.  Once the Handler accepts the work, its normal
    /// asynchronous callback semantics apply: transaction failures are logged on that owner
    /// queue and do not cause PackageInstaller to mutate Package state directly.
    pub fn on_system_data_loader_unrecoverable(&self, package_name: &str) -> Result<(), String> {
        if package_name.is_empty() {
            return Err("system DataLoader removal has an empty package name".to_owned());
        }
        // Check the write-once bridge before acknowledging a PackageHandler post which could
        // not perform a real RemovePackageHelper-style transaction.
        self.ensure_ready()?;
        let runtime = Arc::clone(&self.runtime);
        let package_name = package_name.to_owned();
        let rejected_package_name = package_name.clone();
        self.runtime
            .package_handler
            .execute_fallible(move || {
                match runtime.execute_internal_removed_by_system(&package_name, None) {
                    Ok(PackageInternalRemovalResult::Succeeded) => {}
                    Ok(result) => log::error!(
                        "Package: system DataLoader removal for {:?} returned {:?}",
                        package_name,
                        result
                    ),
                    Err(JournalFailure::Diagnostic(error)) => log::error!(
                        "Package: system DataLoader removal for {:?} failed: {}",
                        package_name,
                        error
                    ),
                    Err(JournalFailure::Original(error)) => return Err(error),
                }
                Ok(())
            })
            .map_err(|error| {
                format!(
                    "PackageHandler rejected system DataLoader removal for {rejected_package_name:?}: {error}"
                )
            })
    }
}

#[cfg(target_os = "android")]
struct PackageSystemDataLoaderRemovalRuntime {
    snapshot_authority: PackageSnapshotAuthority,
    package_handler: HandlerExecutor,
    internal_device_policy: PackageInternalRemovalDevicePolicyAttachment,
    uninstall_activity_manager: PackageUninstallActivityManagerAttachment,
    uninstall_permission: PackageUninstallPermissionAttachment,
    domain_verification_settings: Arc<dyn PackageDomainVerificationSettingsParticipant>,
    domain_verification_boot_inventory_complete: Arc<AtomicBool>,
}

#[cfg(target_os = "android")]
struct PackageInternalRemovalAttachments {
    device_policy: PackageInternalRemovalDevicePolicyAttachment,
    activity_manager: PackageUninstallActivityManagerAttachment,
    permission: PackageUninstallPermissionAttachment,
}

#[cfg(target_os = "android")]
struct SystemDataLoaderRemovalSnapshot {
    full: PackageSnapshot,
    packages: PackageRegistry,
    settings: PackageSettingsRegistry,
    manifests: PackageManifestRegistry,
    shared_libraries: SharedLibraryRegistry,
    user_states: PackageUserStates,
    apps_filter: Arc<AppsFilterState>,
    visibility_state: PackageVisibilityState,
}

#[cfg(target_os = "android")]
struct SystemDataLoaderRemovalPlan {
    removal: ReconciledRemoval,
    expected_version_code: i64,
    uninstall_broadcast_envelope: PackageUninstallBroadcastEnvelope,
    permission_pre_removal: PackageUninstallPermissionPreRemovalProjection,
    permission_post_removal: PackageUninstallPermissionPostRemovalProjection,
    app_data: AppDataPackage,
    cleanup_users: Vec<AppDataCleanupUser>,
    next_apps_filter: Arc<AppsFilterState>,
    next_visibility_state: PackageVisibilityState,
}

#[cfg(target_os = "android")]
struct SystemDataLoaderRemovalCompletion {
    plan: SystemDataLoaderRemovalPlan,
    post_commit_errors: Vec<String>,
}

#[cfg(target_os = "android")]
enum InternalRemovalFailure {
    Expected(PackageInternalRemovalResult, String),
    Owner(String),
    Original(CallbackFailure),
    /// Only the lower filesystem commit issues this after publishing its live
    /// prefix. The caller holding Permission's receipt must consume it first.
    CommittedJournal(CallbackFailure),
}

#[cfg(target_os = "android")]
impl From<String> for InternalRemovalFailure {
    fn from(error: String) -> Self { Self::Owner(error) }
}

#[cfg(target_os = "android")]
fn classify_internal_removal_failure(error: String) -> InternalRemovalFailure {
    InternalRemovalFailure::Expected(PackageInternalRemovalResult::InternalError, error)
}

#[cfg(target_os = "android")]
impl PackageSystemDataLoaderRemovalRuntime {
    fn new(
        snapshot_authority: PackageSnapshotAuthority,
        package_handler: &Handler,
        internal_removal: PackageInternalRemovalAttachments,
        domain_verification_settings: Arc<dyn PackageDomainVerificationSettingsParticipant>,
        domain_verification_boot_inventory_complete: Arc<AtomicBool>,
    ) -> Self {
        Self {
            snapshot_authority,
            package_handler: HandlerExecutor::new(package_handler),
            internal_device_policy: internal_removal.device_policy,
            uninstall_activity_manager: internal_removal.activity_manager,
            uninstall_permission: internal_removal.permission,
            domain_verification_settings,
            domain_verification_boot_inventory_complete,
        }
    }

    fn ensure_internal_removal_ready(&self) -> Result<(), String> {
        if !self
            .domain_verification_boot_inventory_complete
            .load(Ordering::Acquire)
        {
            return Err(
                "Package internal removal preceded accepted DomainVerification boot inventory"
                    .to_owned(),
            );
        }
        self.internal_device_policy.ensure_ready()?;
        self.uninstall_activity_manager.ensure_ready()?;
        self.uninstall_permission.ensure_ready()
    }

    fn execute_internal_removed_by_system(
        &self,
        package_name: &str,
        required_version_code: Option<i64>,
    ) -> Result<PackageInternalRemovalResult, JournalFailure> {
        if package_name.is_empty() {
            return Err("Package internal removal has an empty package name".to_owned().into());
        }
        self.ensure_internal_removal_ready()?;
        if self
            .internal_device_policy
            .is_package_device_admin(package_name, PACKAGE_UNINSTALL_USER_ALL)?
        {
            return Ok(PackageInternalRemovalResult::DevicePolicyManager);
        }

        let completion = self.snapshot_authority.with_install_lock(|| {
            self.execute_internal_removed_by_system_locked(package_name, required_version_code)
        });
        let completion = match completion {
            Ok(completion) => completion,
            Err(InternalRemovalFailure::Expected(result, diagnostic)) => {
                log::warn!(
                    "Package: internal removed-by-system deletion for {:?} refused: {}",
                    package_name,
                    diagnostic
                );
                return Ok(result);
            }
            Err(InternalRemovalFailure::Owner(error)) => return Err(error.into()),
            Err(InternalRemovalFailure::Original(error) | InternalRemovalFailure::CommittedJournal(error)) =>
                return Err(JournalFailure::Original(error)),
        };

        let mut errors = completion.post_commit_errors;
        if let Err(error) = self
            .uninstall_activity_manager
            .send_package_removed_broadcasts(completion.plan.uninstall_broadcast_envelope.clone())
        {
            errors.push(format!("send package removal effects: {error}"));
        }

        let code_cleanup = self.snapshot_authority.with_install_lock(|| {
            PackageDataOwner::native().retire_code_path_after_broadcast(
                completion.plan.removal.package_name(),
                completion.plan.removal.external_actions(),
            )
        });
        match code_cleanup {
            Ok(report) => {
                for issue in report.issues {
                    log::warn!(
                        "Package: internal removal code cleanup {:?} for {:?} u{:?}: {}",
                        issue.operation,
                        completion.plan.removal.package_name(),
                        issue.user_id,
                        issue.message
                    );
                }
            }
            Err(error) => errors.push(format!("retire removed package code path: {error}")),
        }

        if errors.is_empty() {
            Ok(PackageInternalRemovalResult::Succeeded)
        } else {
            Err(format!(
                "Package internal removal for {package_name:?} committed with downstream failures: {}",
                errors.join("; ")
            ).into())
        }
    }

    fn execute_internal_removed_by_system_locked(
        &self,
        package_name: &str,
        required_version_code: Option<i64>,
    ) -> Result<SystemDataLoaderRemovalCompletion, InternalRemovalFailure> {
        let plan = self
            .plan_system_data_loader_removal(package_name, required_version_code)
            .map_err(classify_internal_removal_failure)?;
        let freezer = self
            .snapshot_authority
            .freeze_package(package_name)
            .map_err(InternalRemovalFailure::Owner)?;

        self.uninstall_activity_manager
            .kill_package_for_uninstall(&PackageUninstallKillRequest {
                package_name: package_name.to_owned(),
                app_id: plan.removal.app_id(),
                user_id: PACKAGE_UNINSTALL_USER_ALL,
                reason: SYSTEM_DATA_LOADER_UNRECOVERABLE_REASON.to_owned(),
                application_exit_reason: SYSTEM_DATA_LOADER_UNRECOVERABLE_EXIT_REASON,
            })
            .map_err(InternalRemovalFailure::Owner)?;
        let permission = self
            .uninstall_permission
            .begin_package_uninstall(plan.permission_pre_removal.clone())
            .map_err(InternalRemovalFailure::Owner)?;

        let cleanup = PackageDataOwner::native()
            .execute_removal_cleanup(
                &plan.app_data,
                plan.removal.external_actions(),
                &plan.cleanup_users,
            )
            .map_err(|error| {
                InternalRemovalFailure::Owner(format!("Package AppData removal contract: {error}"))
            })?;
        for issue in cleanup.issues {
            log::warn!(
                "Package: internal removal cleanup {:?} for {:?} u{:?}: {}",
                issue.operation,
                plan.removal.package_name(),
                issue.user_id,
                issue.message
            );
        }

        let mut post_commit_errors = Vec::new();
        match self.commit_system_data_loader_removal(&plan) {
            Ok(Some(error)) => post_commit_errors.push(error),
            Ok(None) => {},
            Err(InternalRemovalFailure::CommittedJournal(original)) => {
                // Package and Domain already retained the durable generation.
                // Consume the exact Permission receipt as memory-only prior
                // state, preventing its precommit Drop rollback. Preserve the
                // journal primary and stop the ordinary uninstall suffix.
                if let Err(error) = permission.keep_committed_prefix(
                    plan.permission_post_removal.clone()) {
                    log::error!("Permission durable removal prefix failed: {error}");
                }
                return Err(InternalRemovalFailure::Original(original));
            },
            Err(error) => return Err(error),
        }
        match permission.on_package_uninstalled(plan.permission_post_removal.clone()) {
            Ok(()) => {},
            Err(JournalFailure::Diagnostic(error)) => post_commit_errors.push(
                format!("Permission onPackageUninstalled: {error}")),
            Err(JournalFailure::Original(original)) =>
                return Err(InternalRemovalFailure::Original(original)),
        }
        drop(freezer);

        Ok(SystemDataLoaderRemovalCompletion {
            plan,
            post_commit_errors,
        })
    }

    fn plan_system_data_loader_removal(
        &self,
        package_name: &str,
        required_version_code: Option<i64>,
    ) -> Result<SystemDataLoaderRemovalPlan, String> {
        let facts = self.snapshot_authority.mutation_lock.with_lock(|| {
            let snapshot = self
                .snapshot_authority
                .snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
            Ok::<_, String>(SystemDataLoaderRemovalSnapshot {
                full: snapshot.clone(),
                packages: snapshot.packages.clone(),
                settings: snapshot.settings.clone(),
                manifests: snapshot.manifests.clone().ok_or_else(|| {
                    "Package manifest authority is incomplete for system DataLoader removal"
                        .to_owned()
                })?,
                shared_libraries: snapshot.shared_libraries.clone().ok_or_else(|| {
                    "Package shared-library authority is incomplete for system DataLoader removal"
                        .to_owned()
                })?,
                user_states: snapshot.user_states.clone(),
                apps_filter: snapshot.apps_filter.clone().ok_or_else(|| {
                    "Package AppsFilter authority is incomplete for system DataLoader removal"
                        .to_owned()
                })?,
                visibility_state: snapshot.visibility_state.clone(),
            })
        })?;

        let setting = facts
            .settings
            .package(package_name)
            .cloned()
            .ok_or_else(|| {
                format!("system DataLoader removal requested unknown package {package_name:?}")
            })?;
        let record = facts
            .packages
            .package(package_name)
            .cloned()
            .ok_or_else(|| {
                format!(
                    "system DataLoader removal has no packages.list record for {package_name:?}"
                )
            })?;
        let manifest = facts
            .manifests
            .package(package_name)
            .cloned()
            .ok_or_else(|| {
                format!("system DataLoader removal has no manifest for {package_name:?}")
            })?;
        if setting.is_updated_system_app() {
            return Err(format!(
                "system DataLoader removal for updated system package {package_name:?} requires the live preloaded rollback runtime facts (volume UUID, SELinux/AppData and Permission GIDs)"
            ));
        }
        if setting.is_system() {
            return Err(format!(
                "system DataLoader removal cannot globally delete immutable system package {package_name:?}"
            ));
        }
        if setting.volume_uuid().is_some()
            || !is_internal_data_loader_removal_path(setting.code_path())
            || !is_internal_data_loader_removal_path(&record.data_dir)
        {
            return Err(format!(
                "system DataLoader removal for {package_name:?} requires an internal Package volume UUID and internal paths; adopted storage has no attached DataLoader removal authority"
            ));
        }

        let removal = reconcile_removal(
            RemovalRequest {
                package_name: package_name.to_owned(),
                user_id: 0,
                required_version_code,
                flags: RemovalFlags {
                    all_users: true,
                    keep_data: false,
                    delete_system_app: false,
                },
            },
            &facts.settings,
            &facts.manifests,
            &facts.user_states,
            &facts.shared_libraries,
            &facts.packages,
        )
        .map_err(|error| format!("reconcile system DataLoader removal: {error}"))?;
        if removal.kind() != RemovalKind::Full {
            return Err(format!(
                "system DataLoader removal for {package_name:?} did not select a complete all-user removal"
            ));
        }

        let known_users = facts.user_states.user_ids().collect::<Vec<_>>();
        let mut broadcast_users = Vec::new();
        let mut instant_users = Vec::new();
        for user_id in removal.affected_users().iter().rev() {
            if facts
                .user_states
                .state(*user_id, package_name)
                .map(|state| state.instant_app)
                .unwrap_or(false)
            {
                instant_users.push(*user_id);
            } else {
                broadcast_users.push(*user_id);
            }
        }
        let uninstall_broadcast_envelope =
            PackageUninstallBroadcastEnvelope::from_facts(PackageUninstallBroadcastFacts {
                package_name: package_name.to_owned(),
                app_id: removal.app_id(),
                removed_app_id: removal.app_id_released().then_some(removal.app_id()),
                installer_package: setting.installer_package().map(str::to_owned),
                affected_users: removal.affected_users().to_vec(),
                broadcast_users,
                instant_users,
                broadcast_allow_list: facts.apps_filter.visibility_allow_list(
                    &facts.settings,
                    package_name,
                    &known_users,
                ),
                static_shared_library: manifest.static_shared_library,
                data_removed: true,
                external: false,
                removed_for_all_users: true,
                removed_package_version_code: setting.version_code(),
                kind: PackageUninstallKind::Removed,
                removed_by_system: true,
                kill_app: true,
            })
            .map_err(|error| format!("encode internal PackageRemovedInfo projection: {error}"))?;
        let next_apps_filter = facts
            .apps_filter
            .rebuild_after_package_mutation(
                removal.package_list(),
                removal.settings(),
                removal.manifests(),
                removal.app_id_released().then_some(removal.app_id()),
            )
            .map_err(|error| {
                format!("rebuild Package AppsFilter after system DataLoader removal: {error}")
            })
            .map(Arc::new)?;
        let mut next_visibility_state = facts.visibility_state;
        next_visibility_state.remove_package(package_name);
        if removal.app_id_released() {
            for user_id in &known_users {
                next_visibility_state.remove_app(*user_id, removal.app_id());
            }
        }
        let cleanup_users = known_users
            .iter()
            .map(|user_id| AppDataCleanupUser {
                user_id: *user_id,
                ce_data_inode: facts
                    .user_states
                    .state(*user_id, package_name)
                    .map(|state| state.ce_data_inode)
                    .unwrap_or(0),
            })
            .collect();

        let removed_package = package_permission_snapshot(&facts.full, package_name, 0, false)?
            .ok_or_else(|| {
                format!("system DataLoader removal lost Permission facts for {package_name:?}")
            })?;
        let pre_shared_uid_survivors =
            package_uninstall_shared_uid_survivors(&facts.full, package_name, removal.app_id(), 0)?;
        let mut post_snapshot = facts.full;
        post_snapshot.settings = removal.settings().clone();
        post_snapshot.manifests = Some(removal.manifests().clone());
        Arc::make_mut(
            post_snapshot
                .provider_registry
                .as_mut()
                .ok_or_else(|| "Package removal provider registry is incomplete".to_owned())?,
        )
        .remove_package(package_name);
        post_snapshot.user_states = removal.user_states().clone();
        post_snapshot.shared_libraries = Some(removal.shared_libraries().clone());
        post_snapshot.packages = removal.package_list().clone();
        post_snapshot.apps_filter = Some(next_apps_filter.clone());
        post_snapshot.visibility_state = next_visibility_state.clone();
        let active_package_after_removal =
            package_permission_snapshot(&post_snapshot, package_name, 0, false)?;
        let post_shared_uid_survivors = package_uninstall_shared_uid_survivors(
            &post_snapshot,
            package_name,
            removal.app_id(),
            0,
        )?;
        let affected_user_ids = removal.affected_users().to_vec();
        let removes_active_android_package = removal.kind() == RemovalKind::Full;
        let removed_app_id = removal.app_id();

        Ok(SystemDataLoaderRemovalPlan {
            expected_version_code: setting.version_code(),
            removal,
            uninstall_broadcast_envelope,
            permission_pre_removal: PackageUninstallPermissionPreRemovalProjection {
                removed_package,
                shared_uid_survivors: pre_shared_uid_survivors,
                user_id: PACKAGE_UNINSTALL_USER_ALL,
                affected_user_ids: affected_user_ids.clone(),
                removes_active_android_package,
            },
            permission_post_removal: PackageUninstallPermissionPostRemovalProjection {
                package_name: package_name.to_owned(),
                app_id: removed_app_id,
                active_package_after_removal,
                shared_uid_survivors: post_shared_uid_survivors,
                user_id: PACKAGE_UNINSTALL_USER_ALL,
                affected_user_ids,
            },
            app_data: AppDataPackage {
                volume_uuid: setting.volume_uuid().map(str::to_owned),
                package_name: package_name.to_owned(),
                app_id: setting.app_id(),
                seinfo: record.seinfo,
                target_sdk_version: manifest.target_sdk_version,
                uses_sdk_libraries: !manifest.uses_sdk_libraries.is_empty(),
                native_library_path_32: None,
                no_app_data_storage: manifest.no_app_data_storage,
            },
            cleanup_users,
            next_apps_filter,
            next_visibility_state,
        })
    }

    fn commit_system_data_loader_removal(
        &self,
        plan: &SystemDataLoaderRemovalPlan,
    ) -> Result<Option<String>, InternalRemovalFailure> {
        self.snapshot_authority.mutation_lock.with_lock(|| {
            let mut snapshot = self
                .snapshot_authority
                .snapshot
                .write()
                .map_err(|_| "Package snapshot write lock poisoned".to_owned())?;
            let current_version_code = snapshot
                .settings
                .package(plan.removal.package_name())
                .map(|setting| setting.version_code())
                .ok_or_else(|| {
                    format!(
                        "system DataLoader removal target {:?} disappeared before commit",
                        plan.removal.package_name()
                    )
                })?;
            if current_version_code != plan.expected_version_code {
                return Err(format!(
                    "system DataLoader removal target {:?} changed version before commit",
                    plan.removal.package_name()
                ).into());
            }
            let next_generation = snapshot
                .generation
                .checked_add(1)
                .ok_or_else(|| "Package snapshot generation overflow".to_owned())?;
            let mut permission_boot_scan_order = snapshot
                .permission_boot_scan_order
                .clone()
                .ok_or_else(|| "Package boot scan order is incomplete during removal".to_owned())?;
            let scan_position = permission_boot_scan_order
                .iter()
                .position(|package_name| package_name == plan.removal.package_name())
                .ok_or_else(|| {
                    format!(
                        "Package boot scan order omits removal target {:?}",
                        plan.removal.package_name()
                    )
                })?;
            permission_boot_scan_order.remove(scan_position);
            let mut next_provider_registry = snapshot.provider_registry.clone().ok_or_else(||
                "Package removal provider registry is incomplete".to_owned())?;
            Arc::make_mut(&mut next_provider_registry).remove_package(plan.removal.package_name());
            // API-34 `RemovePackageHelper` calls `clearPackage()` while holding mLock before
            // `Settings.removePackageLPw()`. The opaque token carries only its post-delete
            // sibling fragments; Package remains the owner of the surrounding durable write.
            let domain_transaction = self
                .domain_verification_settings
                .prepare_package_removal_settings_transaction(plan.removal.package_name())
                .map_err(|error| {
                    format!(
                        "prepare DomainVerification settings removal for {:?}: {error}",
                        plan.removal.package_name()
                    )
                })?;
            if domain_transaction.package_name() != plan.removal.package_name() {
                return Err(format!(
                    "DomainVerification removal transaction targeted {:?}, expected {:?}",
                    domain_transaction.package_name(),
                    plan.removal.package_name()
                ).into());
            }

            // Keep every mutable Package document local until the outer durable commit succeeds.
            // A write failure drops the opaque token and leaves the live snapshot intact. Once
            // that write succeeds, however, packages.xml is authoritative: Package must publish
            // the matching live generation even if the subsequent Domain acknowledgement fails.
            let mut settings = snapshot.settings.clone();
            let mut manifests = snapshot.manifests.clone().ok_or_else(|| {
                "Package manifest authority is incomplete while committing system DataLoader removal"
                    .to_owned()
            })?;
            let mut user_states = snapshot.user_states.clone();
            let mut packages = snapshot.packages.clone();
            let mut shared_libraries = plan.removal.shared_libraries().clone();
            let mut journal_failure = None;
            let outcome = match {
                let commit = RemovalFilesystemCommit::new(
                    RemovalFilesystemState::new(
                        &mut settings,
                        &mut manifests,
                        &mut user_states,
                        &mut shared_libraries,
                        &mut packages,
                    ),
                    Path::new("/data/system"),
                )
                .with_domain_verification(domain_transaction.post_delete_settings_fragments());
                commit_removal_filesystem(&plan.removal, commit)
            }
            {
                Ok(outcome) => Some(outcome),
                Err(error) if error.is_durable_commit() => {
                    // Only the journal's post-commit constructor can issue this
                    // fact; lower commit already retained these same-owner tables.
                    journal_failure = Some(error.original_failure()
                        .expect("durable removal journal error retains its original").clone());
                    None
                }
                Err(error) => return Err(InternalRemovalFailure::Owner(format!(
                    "commit system DataLoader Package removal: {error}"))),
            };
            if let Some(outcome) = outcome {
                if let Some(error) = outcome.settings_reserve_copy_error {
                    log::warn!("Package: system DataLoader removal settings reserve copy: {error}");
                }
                if let Some(error) = outcome.settings_integrity_error {
                    log::warn!("Package: system DataLoader removal settings integrity: {error}");
                }
                for user in outcome.user_writes {
                    if let Some(error) = user.reserve_copy_error {
                        log::warn!(
                            "Package: system DataLoader removal restrictions reserve copy for u{}: {}",
                            user.user_id,
                            error
                        );
                    }
                    if let Some(error) = user.integrity_error {
                        log::warn!(
                            "Package: system DataLoader removal restrictions integrity for u{}: {}",
                            user.user_id,
                            error
                        );
                    }
                }
            }
            if plan.removal.kind() == RemovalKind::Full {
                if let Some(package) = snapshot.manifests.as_ref()
                    .and_then(|packages| packages.package(plan.removal.package_name())) {
                    let properties = package.application_properties.values()
                        .map(|property| property.0.clone()).collect::<Vec<_>>();
                    self.snapshot_authority.package_property.remove_application_properties(&properties);
                }
            }
            snapshot.settings = settings;
            snapshot.manifests = Some(manifests);
            snapshot.provider_registry = Some(next_provider_registry);
            snapshot.user_states = user_states;
            snapshot.packages = packages;
            snapshot.shared_libraries = Some(shared_libraries);
            snapshot.apps_filter = Some(plan.next_apps_filter.clone());
            snapshot.visibility_state = plan.next_visibility_state.clone();
            snapshot.permission_boot_scan_order = Some(permission_boot_scan_order);
            if let Some(artifacts) = snapshot.native_application_artifacts.as_mut() {
                artifacts.remove(plan.removal.package_name());
            }
            snapshot.generation = next_generation;
            snapshot.on_computer_state_changed();
            // Domain finalization can call back into Package. Preserve the
            // original mutation domain, but retire the short snapshot borrow.
            drop(snapshot);

            // Domain's prepared state corresponds to the packages.xml bytes which are now
            // authoritative and to the live Package generation just published above. A failed
            // acknowledgement is therefore a post-commit owner failure, not permission to keep
            // or restore the removed Package in memory. Return it as a diagnostic so the caller
            // still performs mandatory Permission cleanup and PackageRemoved lifecycle effects.
            let acknowledgement = domain_transaction.acknowledge();
            if let Some(original) = journal_failure {
                // clearPackage/migrateState belongs to the original pre-journal
                // authority prefix. Its native finalization does not replace the
                // journal primary or permit subsequent uninstall business.
                if let Err(error) = acknowledgement {
                    log::error!("DomainVerification durable removal prefix failed: {error}");
                }
                return Err(InternalRemovalFailure::CommittedJournal(original));
            }
            Ok(acknowledgement.err().map(|error| format!(
                "DomainVerification settings removal acknowledgement for {:?}: {error}",
                plan.removal.package_name())))
        })
    }
}

#[cfg(target_os = "android")]
fn is_internal_data_loader_removal_path(path: &str) -> bool {
    let mut components = Path::new(path).components();
    if !matches!(components.next(), Some(Component::RootDir))
        || !matches!(components.next(), Some(Component::Normal(component)) if component.to_str() == Some("data"))
    {
        return false;
    }
    let mut has_descendant = false;
    for component in components {
        if !matches!(component, Component::Normal(_)) {
            return false;
        }
        has_descendant = true;
    }
    has_descendant
}

#[cfg(target_os = "android")]
fn package_uninstall_shared_uid_survivors(
    snapshot: &PackageSnapshot,
    removed_package_name: &str,
    app_id: u32,
    projection_user_id: u32,
) -> Result<Vec<PackagePermissionSnapshot>, String> {
    let removed_uses_shared_uid = snapshot
        .settings
        .package(removed_package_name)
        .map(|setting| setting.has_shared_user())
        .unwrap_or_else(|| snapshot.settings.shared_user_name(app_id).is_some());
    if !removed_uses_shared_uid {
        return Ok(Vec::new());
    }
    let shared_user_name = snapshot.settings.shared_user_name(app_id).ok_or_else(|| {
        format!(
            "Package uninstall appId {app_id} lost its shared-user record while projecting Permission survivors"
        )
    })?;
    let mut survivors = Vec::new();
    for package_name in snapshot.settings.package_names_in_persisted_order()? {
        if package_name == removed_package_name {
            continue;
        }
        let setting = snapshot.settings.package(&package_name).ok_or_else(|| {
            format!(
                "Package uninstall shared-user order refers to missing setting {package_name:?}"
            )
        })?;
        if setting.app_id() != app_id {
            continue;
        }
        if !setting.has_shared_user() {
            return Err(format!(
                "Package uninstall survivor {package_name:?} uses shared appId {app_id} without shared-user binding"
            ));
        }
        let package =
            package_permission_snapshot(snapshot, &package_name, projection_user_id, false)?
                .ok_or_else(|| {
                    format!(
                        "Package uninstall survivor {package_name:?} has no Permission projection"
                    )
                })?;
        if package.shared_user_name() != Some(shared_user_name) {
            return Err(format!(
                "Package uninstall survivor {package_name:?} changed shared-user identity"
            ));
        }
        survivors.push(package);
    }
    Ok(survivors)
}

#[cfg(target_os = "android")]
struct PackageSystemServerComposition {
    service: Option<PackageManagerNativeService>,
    package_binder: Option<Strong<dyn INativePackageManager>>,
    package_metadata_sources: package_binder::MetadataSources,
    preferred_activities: preferred_activity_decision::PackagePreferredActivities,
    publication: PackagePublicationState,
    app_data_prepare_task: Option<PackageAppDataPrepareTask>,
    app_data_prepare_task_taken: bool,
    // PMS.mPrepareAppDataFuture: the exact shared-pool submission, retained until a successful
    // wait in SystemServer's goingCallback. A failed wait leaves the same future attached.
    app_data_prepare_future: Option<Arc<SystemServerInitFuture>>,
    app_data_prepare_future_attached: bool,
    runtime_permission_persistence_attached: bool,
    native_application_artifacts_attached: bool,
    activity_manager_consumer: Option<Arc<ActivityManagerPackageConsumer>>,
    data_loader_package_resolver: Option<Arc<PackageDataLoaderResolver>>,
    device_policy_profile_broadcast: Option<Arc<NativeDevicePolicyProfileBroadcastPackageAdapter>>,
    domain_verification_settings_connected: bool,
    domain_verification_lifecycle: Arc<dyn PackageDomainVerificationLifecycleAdapter>,
    domain_verification_boot_inventory_started: bool,
    domain_verification_boot_inventory_complete: bool,
    failure: Option<String>,
}

/// Package's one-way API-34 ServiceManager publication sequence.
///
/// The two Binder endpoints are deliberately separate, matching
/// `PackageManagerService.main`: `package` first, then `package_native`, then the host's
/// successful-registration acknowledgement.  This is Package construction state only; it does
/// not duplicate either Binder's live Package authority.
#[cfg(target_os = "android")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PackagePublicationState {
    Unpublished,
    PackageBinderReleased,
    PackageNativeBinderReleased,
    Published,
}

/// Package's only production system_server construction surface.
///
/// This owner deliberately remains unpublished while User and Permission are composed. The host
/// receives only Package's narrow snapshot/lock adapters, attaches the real cross-owner facts
/// exactly once, and can obtain the distinct `package` and `package_native` Binders only after all
/// required attach phases complete. The host registers `package`, then `package_native`, and
/// calls [`Self::publication_complete`] only after both registrations succeed.
/// `PackageSnapshot` itself never crosses this boundary.
#[cfg(target_os = "android")]
pub struct UnpublishedNativePackageOwner {
    // Allocated before PMS's first constructor operation and published as this under the
    // TestUtilityService key. The full owner retains it; the later holdLock token path must
    // attach this same allocation, not create another identity.
    #[allow(dead_code)]
    service_identity: Arc<test_utility_service::PackageManagerServiceIdentity>,
    module_info: Arc<module_info::ModuleInfoProvider>,
    snapshot_authority: PackageSnapshotAuthority,
    mutation_lock: PackageMutationLock,
    abi_environment: Arc<PackageAbiEnvironment>,
    seinfo: Arc<LiveSelinuxMmacPolicy>,
    shutdown_persistence: Arc<shutdown::NativePackageShutdownPersistence>,
    shutdown_endpoint_taken: AtomicBool,
    shutdown_endpoint_ready: AtomicBool,
    package_installer_snapshot_facts_source_taken: AtomicBool,
    package_install_session_authority_handoff_taken: AtomicBool,
    package_installer_direct_effects_handoff_taken: AtomicBool,
    legacy_obb_migration_source_taken: AtomicBool,
    process_storage_facts_source_taken: AtomicBool,
    system_data_loader_removal_notifier_taken: AtomicBool,
    permission_policy_broadcast_delivery_taken: AtomicBool,
    permission_controller_binder_taken: AtomicBool,
    package_install_handler: PackageInstallHandlerExecutor,
    enabled_settings: Arc<enabled_settings::EnabledSettings>,
    system_ready_settings: Mutex<Option<Arc<NativePackageSystemReadySettingsOwner>>>,
    // Constructor result, not a new query at BOOT_COMPLETED/systemReady.
    instant_app_resolver_component: Option<(String, String)>,
    legacy_obb_migration: Arc<PackageLegacyObbMigrationRuntime>,
    package_manager_bg_handler: Handler,
    package_installer_binder: PackageInstallerBinderHandoff,
    system_data_loader_removal: Arc<PackageSystemDataLoaderRemovalRuntime>,
    uninstall_protected_packages: PackageUninstallProtectedPackagesConsumer,
    device_policy_mirror: PackageDevicePolicyMirror,
    internal_removal_device_policy: PackageInternalRemovalDevicePolicyAttachment,
    package_uninstall_locked_task: PackageUninstallLockedTaskAttachment,
    package_uninstall_activity_manager: PackageUninstallActivityManagerAttachment,
    package_uninstall_permission: PackageUninstallPermissionAttachment,
    free_storage: Arc<PackageFreeStorageRuntime>,
    system_data_loader_removal_package_callbacks:
        Arc<PackageSystemDataLoaderRemovalPackageCallbacksEndpoint>,
    permission_policy_projection: Arc<PackagePermissionPolicyProjection>,
    // Serializes only acceptance onto the existing PackageManager/Domain owner queue. It is not
    // Package state and is never held with the PMS monitor or composition mutex.
    domain_verification_lifecycle_dispatch: Arc<Mutex<()>>,
    domain_verification_boot_inventory_complete: Arc<AtomicBool>,
    composition: Mutex<PackageSystemServerComposition>,
}

/// Failure of the staged original PMS constructor. Newly paired callbacks retain their owner.
#[cfg(target_os = "android")]
#[derive(Debug)]
pub enum PackageConstructionFailure {
    /// Pre-existing, still-unclassified scan or staging diagnostic.
    Legacy(String),
    /// Same owned callback failure, never reduced to its displayed text.
    Original(CallbackFailure),
}

#[cfg(target_os = "android")]
impl From<String> for PackageConstructionFailure {
    fn from(error: String) -> Self { Self::Legacy(error) }
}

#[cfg(target_os = "android")]
impl std::fmt::Display for PackageConstructionFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Legacy(error) => error.fmt(output), Self::Original(error) => error.fmt(output) }
    }
}

/// Original PackageHandler message-28 Runnable captures; no new queue or thread.
/// - runtime / member / same Package free-storage authority / selected Runnable drop.
/// - storage / member / same Context StorageManager endpoint / selected Runnable drop.
#[cfg(target_os = "android")]
struct SharedLibraryPruneTask {
    runtime: Arc<PackageFreeStorageRuntime>,
    storage: native_framework::native_context_impl::NativeContextStorageManager,
}
#[cfg(target_os = "android")]
impl TypedEventDispatcher<()> for SharedLibraryPruneTask {
    fn dispatch(&self, event: ()) {
        self.try_dispatch(event).expect("PackageHandler shared-library prune failed");
    }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        let run = || -> Result<(), JournalFailure> {
                let snapshot = self.runtime.snapshot_authority.snapshot.read()
                    .map_err(|_| "PMS snapshot lock poisoned".to_owned())?.clone();
                let settings = self.runtime.attachments.lock()
                    .map_err(|_| "PMS free-storage attachment lock poisoned".to_owned())?
                    .settings.clone().ok_or_else(|| "PMS Global settings source absent".to_owned())?;
                let period = settings.unused_static_shared_lib_min_cache_period_millis()?;
                let path = match self.storage.find_private_internal_path() {
                    Ok(path) => path,
                    Err(native_framework::native_storage_listener_client::StoragePathError::NotFound(message)) => {
                        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageManager",
                            &format!("Failed to prune unused static shared libraries :{message}"));
                        return Ok(());
                    }
                    Err(error) => return Err(format!("SharedLibraries Storage query: {error:?}").into()),
                };
                // File is constructed by VolumeInfo.getPath even when no deletion is needed.
                let file = path.as_deref().map(|path| {
                    native_file_path_client::FilePath::new(Some(&path.to_utf16_vec()))
                        .map_err(|error| format!("SharedLibraries volume File: {error:?}"))
                }).transpose()?;
                self.runtime.prune_shared_library_snapshot(&snapshot, i64::MAX, period, || {
                    let file = file.as_ref().ok_or_else(|| "SharedLibraries volume path is null".to_owned())?;
                    file.usable_space().map(|bytes| bytes == i64::MAX)
                        .map_err(|error| format!("SharedLibraries getUsableSpace: {error}"))
                })?;
                native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "PackageManager",
                    &format!("PackageHandler PRUNE_UNUSED_STATIC_SHARED_LIBRARIES returned; private_volume_path={path:?}"));
                Ok(())
        };
        run().map_err(JournalFailure::into_callback_failure)
    }
}

#[cfg(target_os = "android")]
impl UnpublishedNativePackageOwner {
    /// Injector's HandlerExecutor view of the existing Package background Handler.
    pub fn background_executor(&self) -> HandlerExecutor {
        HandlerExecutor::new(&self.package_manager_bg_handler)
    }
    /// PackageHandler's original message 28: snapshotComputer, Global period, then the
    /// SharedLibrariesImpl volume lookup. Only FileNotFound/IOException is caught here.
    pub fn schedule_system_ready_shared_library_prune(
        &self,
        storage: native_framework::native_context_impl::NativeContextStorageManager,
    ) -> Result<(), String> {
        let handler = self.package_install_handler.typed(Arc::new(SharedLibraryPruneTask {
            runtime: Arc::clone(&self.free_storage), storage,
        }));
        handler.handler().remove_messages(28);
        // sendEmptyMessageDelayed's false result is ignored by the original void scheduling API.
        let _ = handler.send_delayed(
            (),
            0,
            MessageOptions {
                what: 28,
                ..MessageOptions::default()
            },
        );
        Ok(())
    }
    /// Begins PMS construction through its early PackageManagerInternal publication. User and
    /// Permission constructors follow this entry; no scanned Computer or public Binder is made.
    pub fn begin_construction(
        context_resources: PackageContextResources,
    ) -> Result<PackageConstruction, String> {
        // Java has allocated `this` before any field initializer or constructor side effect.
        // Native PMS is composed in two stages, so preserve one stable identity across them.
        let service_identity = Arc::new(test_utility_service::PackageManagerServiceIdentity::new());
        // PMS.DefaultSystemWrapper.disablePackageCaches, before constructor bootstrap/scan.
        // These affect the shared Framework cache owner, not a service-local copy. Failure is
        // not a finally/RAII uncork: the original constructor also leaves its cork on failure.
        use native_framework::native_package_framework_cache as package_cache;
        package_cache::disable_application_info_cache();
        package_cache::disable_package_info_cache();
        // This pre-existing bootstrap String boundary still needs full Throwable transport;
        // the Framework client itself retains the original exception up to this boundary.
        package_cache::invalidate_packages_for_uid_cache()
            .map_err(|error| error.to_string())?;
        package_cache::disable_packages_for_uid_cache();
        package_cache::invalidate_system_feature_cache()
            .map_err(|error| error.to_string())?;
        package_cache::cork_package_info_cache()
            .map_err(|code| format!("PackageInfo cache cork failed: {code}"))?;
        // PMS constructor exposes PackageManagerInternal before subcomponents and scan.
        // The Context-only query is already usable here; no late metadata-attachment gate.
        let internal =
            local_service::publish(context_resources).map_err(|error| error.to_string())?;
        let local = manager_local::publish()?;
        // PackageManagerService.java publishes TestUtilityService as `this` immediately after
        // PackageManagerInternal and PackageManagerLocal, before User construction.
        test_utility_service::publish(&service_identity).map_err(|error| error.to_string())?;
        Ok(PackageConstruction {
            internal,
            local,
            service_identity,
        })
    }

    /// Prepares PMS's early fields before User/Permission construction. The continuation owns
    /// the service; its Settings runtime-permission factory/Handlers are constructed later at
    /// the original getSettings point, before Settings read/scan and public Binder publication.
    pub fn prepare_for_system_server(
        inputs: PackageSystemServerCoreInputs,
    ) -> Result<PackageSystemServerScanPreparation, PackageConstructionFailure> {
        let system_config = crate::native_system_config::android_system_config()
            .map_err(|error| format!("SystemConfig load failed: {error}"))?;
        let mut service = PackageManagerNativeService::with_staging_and_locks(
            PackageSnapshot::new(PackageRegistry::default(), system_config.features().clone()),
            StagingAuthority::native(),
            inputs.mutation_lock.clone(),
            PackageInstallLock::default(),
        );
        // Constructor state is present before the first PMI Computer is issued. There is no
        // late D05 attach, volume cache, readiness matrix or optional Storage projection.
        service.user_app_data_context = Some(Arc::new(user_app_data::AppDataContext {
            context: inputs.context.clone(), executor: inputs.main_executor.clone(),
            runtime_abis: inputs.runtime_abi_facts.clone(),
        }));
        inputs.package_internal.internal.install_computer(service.snapshot_authority());
        let package_install_handler = PackageInstallHandlerExecutor {
            handler: inputs.package_handler.clone(),
            executor: HandlerExecutor::new(&inputs.package_handler),
        };
        // Original BroadcastHelper/PackageHandler retain this PMS before read/scan; no
        // replacement LocalServices lookup is deferred to the first state mutation.
        let enabled_settings = enabled_settings::EnabledSettings::new(
            service.snapshot_authority(), &package_install_handler)
            .map_err(PackageConstructionFailure::Original)?;
        inputs.package_internal.local.install_computer(service.snapshot_authority());
        service.attach_package_settings_persistence(
            &inputs.package_handler, "/data/system", inputs.domain_verification_settings.clone(),
        )?;
        service.attach_package_restrictions_persistence(
            &inputs.package_manager_bg_handler, "/data/system",
        )?;
        let package_list = shutdown::PackageListPersistence::new(
            &service.snapshot, service.mutation_lock.clone(), &inputs.package_handler,
            "/data/system",
        )?;
        *service.package_list_persistence.lock()
            .map_err(|_| "Package list persistence lock poisoned".to_owned())? = Some(package_list);
        let package_callbacks = Arc::new(PackageSystemDataLoaderRemovalPackageCallbacksEndpoint::new(
            service.snapshot_authority(), &inputs.package_handler,
        ));
        inputs.package_internal.internal.install_callbacks(package_callbacks.clone());
        Ok(PackageSystemServerScanPreparation { inputs, service,
            package_callbacks, enabled_settings })
    }

    /// Continues the same PMS construction with core recovery and persistence. The early PMI
    /// object is retained unchanged; full User/Permission/Settings versus scan ordering still
    /// requires closure before this entry represents the complete original constructor.
    // Keep the original staged PMS constructor inputs distinct, not a new authority bundle.
    #[allow(clippy::too_many_arguments)]
    pub fn compose_for_system_server(
        preparation: PackageSystemServerScanPreparation,
        permission: Arc<dyn uninstall_activity_manager_consumer::PackageBootSystemPackagePermissionEffects>,
        live_user_ids: Arc<dyn Fn() -> Result<Vec<u32>, CallbackFailure> + Send + Sync>,
        live_permission_user_ids: Arc<dyn Fn() -> Result<Vec<u32>, String> + Send + Sync>,
        connect_domain_after_read: impl FnOnce(PackageSnapshotAuthority,
            Arc<PackagePermissionPolicyProjection>) -> Result<(), PackageConstructionFailure>,
        complete_permission_scan: impl FnOnce() -> Result<(), String>,
        installer_users: crate::native_user_client::UserSnapshotAuthority,
        installer_permissions: impl FnOnce()
            -> Result<Arc<dyn crate::native_permission_client::PackageInfoPermissionSource>, String>,
    ) -> Result<Self, PackageConstructionFailure> {
        let PackageSystemServerScanPreparation { inputs, service,
            package_callbacks: system_data_loader_removal_package_callbacks, enabled_settings } = preparation;
        // Original PMS injector.getSettings: after User/Permission construction, before
        // the constructor's install/global lock section. Create the Permission factory here,
        // then Settings' two Handler identities and same writer attachment on this thread.
        let persistence = native_permission_persistence::create_instance(
            PathBuf::from("/data/misc_de"), inputs.runtime_permissions_file_integrity);
        let permission_policy_projection = PackagePermissionPolicyProjection::new(
            service.snapshot_authority(), system_data_loader_removal_package_callbacks.clone(),
            service.mutation_lock(), inputs.runtime_permissions_background_handler.clone(),
            inputs.package_handler.clone(), PathBuf::from("/data"), persistence,
        )?;
        let runtime_writer: Arc<dyn settings_persistence::RuntimePermissionsWriter> = permission_policy_projection.clone();
        service.settings_persistence.lock()
            .map_err(|_| "Package settings persistence lock poisoned".to_owned())?.as_ref()
            .ok_or_else(|| "Package settings persistence is not attached".to_owned())?
            .attach_runtime_permissions(&runtime_writer)?;
        let package_internal = inputs.package_internal;
        let abi_environment = Arc::new(
            PackageAbiEnvironment::android(Arc::clone(&inputs.runtime_abi_facts))
                .map_err(|error| format!("Package ABI environment construction failed: {error}"))?,
        );
        let seinfo = Arc::new(LiveSelinuxMmacPolicy::android());
        let package_handler = inputs.package_handler.clone();
        let legacy_obb_migration = Arc::new(PackageLegacyObbMigrationRuntime::new());
        let domain_verification_settings = Arc::clone(&inputs.domain_verification_settings);
        let domain_verification_lifecycle_dispatch = Arc::new(Mutex::new(()));
        let domain_verification_boot_inventory_complete = Arc::new(AtomicBool::new(false));
        let device_provisioning_package = Arc::<str>::from(
            inputs
                .framework_config
                .live_resources()
                .device_provisioning_package()
                .to_owned(),
        );
        let framework_config = inputs.framework_config;
        // SharedLibrariesImpl exists before the locked read/scan section. Its provider tables
        // are initially empty, not a synthetic completed Package snapshot.
        let library_config = SharedLibraryConfigLoad::read_android_device()
            .map_err(|error| format!("read Package shared-library configuration: {error}"))?;
        let mut shared_libraries = SharedLibraryRegistry::new();
        // PMS construction, scan reconciliation, AppData core preparation, and Settings commit
        // run under mInstallLock and then the Package mutation monitor. The same install-lock
        // allocation is retained by the live service for all subsequent Package/User batches.
        let install_lock = service.install_lock.clone();
        let mutation_monitor = inputs.mutation_lock.clone();
        let preferred_activities = preferred_activity_decision::PackagePreferredActivities {
            authority: service.snapshot_authority(),
            package_handler: HandlerExecutor::new(&inputs.package_handler),
            context: inputs.context.clone(),
            main_executor: inputs.main_executor.clone(),
            users: installer_users.clone(),
            device_provisioned: inputs.device_provisioned.clone(),
        };
        let boot_cleanup = PackageBootSystemPackageCleanup {
            preferred_activities: preferred_activities.clone(),
            background_handler: HandlerExecutor::new(&inputs.package_manager_bg_handler),
            domain: inputs.domain_verification_settings.clone(),
            permission,
            live_user_ids,
        };
        let outcome: Result<Self, PackageConstructionFailure> = install_lock.with_lock(|| mutation_monitor.with_lock(|| {
        let (snapshot, instant_app_resolver_component) = install_lock.with_lock(|| -> Result<_, PackageConstructionFailure> {
            inputs.mutation_lock.with_lock(|| {
                // PMS adds SystemConfig's built-ins and their dependency edges before
                // SELinuxMMAC/Settings.readLPw. Retain this registry through scanning.
                shared_libraries.add_built_in_libraries(&library_config.config);
                // Original PMS constructor: SELinuxMMAC and Settings.readLPw execute under
                // mInstallLock -> mLock. Domain parsing takes its own lock inside this section;
                // a callback boundary does not move candidate selection outside the PMS lock.
                // SELinuxMMAC logs parse/I/O failure and returns false; PMS ignores that bool.
                // The same owner remains unread, and getSeInfo uses its original default label.
                if let Err(error) = seinfo.read_install_policy() {
                    native_framework::native_log_output::warning_record(
                        native_framework::native_log_output::SYSTEM,
                        "SELinuxMMAC",
                        &format!("Exception parsing mac_permissions.xml: {error}"),
                    );
                }
                let fallback_application_categories = application_category::load_fallbacks()
                    .map_err(PackageConstructionFailure::Original)?;
                let read = recover_android_package_settings(inputs.domain_verification_settings.as_ref())?;
                let read_succeeded = read.read_succeeded;
                let mut settings_read = ReadOutcome { value: Some(read.registry),
                    source: read.source, discarded: read.discarded };
                let permission_user_ids = (live_permission_user_ids)()?;
                let user_states = read_package_user_states(
                    Path::new("/data/system"), &permission_user_ids,
                    if read_succeeded { settings_read.value.as_ref() } else { None },
                ).map_err(|error| format!("Package user restrictions recovery failed: {error}"))?;
                {
                    // readLPw retains earlier Package/SharedUser mutations even when recursion
                    // finds no file. Its boolean, not absence of that object, defines first boot.
                    let mut state = service.snapshot.write()
                        .map_err(|_| "Package snapshot write lock poisoned during restore".to_owned())?;
                    state.first_boot = Some(!read_succeeded);
                    state.settings = settings_read.value.as_ref().expect("same Settings object").clone();
                    state.permission_upgrade_from_pre_r = Some(state.settings.permission_upgrade_from_pre_r()?);
                    state.user_states = PackageUserStates::default();
                    for (&user_id, restrictions) in &user_states {
                        state.user_states.insert(user_id, restrictions.clone());
                    }
                }
                // Only a thin real Connection/Permission handoff runs here, not construction
                // of foreign owners under Package's Rust locks. No snapshot lock crosses it.
                connect_domain_after_read(service.snapshot_authority(), permission_policy_projection.clone())?;
                if settings_read.value.is_some() {
                    // Permission now owns the imported grants. Live writes and per-user
                    // restore use that owner, so the boot import rows can leave Settings.
                    let mut state = service.snapshot.write()
                        .map_err(|_| "Package snapshot write lock poisoned after legacy recovery".to_owned())?;
                    state.settings.finish_boot_permission_import();
                    settings_read.value = Some(state.settings.clone());
                }
                // The existing boot writer consumes this same recovered Domain generation.
                let boot_domain_fragments = inputs
                    .domain_verification_settings
                    .package_settings_fragments()
                    .map_err(|error| format!("snapshot DomainVerification settings: {error}"))?;
                let mut snapshot = restore_existing_android_snapshot(
                    &inputs.user_ids,
                    &inputs.boot_preflight,
                    framework_config,
                    settings_read,
                    read_succeeded,
                    user_states,
                    shared_libraries,
                    &boot_domain_fragments,
                    inputs.domain_verification_domain_set_id_source.as_ref(),
                    seinfo.as_ref(),
                    &boot_cleanup,
                )?;
                snapshot.fallback_application_categories = Arc::new(fallback_application_categories);
                let component = system_ready::resolve_instant_app_resolver(
                    &snapshot,
                    &(inputs.instant_app_resolver_packages)()?,
                )?;
                if let Some(component) = &component {
                    return Err(format!(
                        "InstantAppResolverConnection constructor for {component:?} is unfinished"
                    ).into());
                }
                Ok((snapshot, component))
            })
        })?;
        let app_data_boot_plan = snapshot.app_data_boot_plan.clone().ok_or_else(|| {
            "Package production snapshot omitted its boot AppData preparation plan".to_owned()
        })?;
        service.package_property.register_boot_packages(&snapshot)?;
        service.snapshot.write()
            .map_err(|_| "Package snapshot write lock poisoned after scan".to_owned())?
            .replace_live_state(snapshot);
        service.complete_package_shutdown_persistence("/data/system")?;
        let shutdown_persistence = service.shutdown_persistence()?;
        let snapshot_authority = service.snapshot_authority();
        let module_info = Arc::clone(&service.module_info);
        let package_metadata_sources = Arc::new(Mutex::new(None));
        package_internal
            .internal
            .install_metadata(package_metadata_sources.clone());
        let protected_packages_state =
            Arc::new(Mutex::new(PackageProtectedPackagesState::default()));
        let uninstall_protected_packages = PackageUninstallProtectedPackagesConsumer {
            state: Arc::clone(&protected_packages_state),
            device_provisioning_package,
        };
        let device_policy_mirror = PackageDevicePolicyMirror {
            state: protected_packages_state,
        };
        let package_installer_binder = PackageInstallerBinderHandoff::new();
        let package_install_handler = PackageInstallHandlerExecutor {
            handler: package_handler.clone(),
            executor: HandlerExecutor::new(&package_handler),
        };
        let package_binder = package_binder::NativePackageManagerService::new(
            snapshot_authority.clone(),
            Arc::clone(&abi_environment),
            package_installer_binder.clone(),
            Arc::clone(&package_metadata_sources),
            uninstall_protected_packages.clone(),
            package_install_handler.clone(),
            enabled_settings.clone(),
        )
        .into_binder();
        let mutation_lock = service.mutation_lock();
        let internal_removal_device_policy =
            PackageInternalRemovalDevicePolicyAttachment::default();
        let package_uninstall_activity_manager =
            PackageUninstallActivityManagerAttachment::default();
        let package_uninstall_permission = PackageUninstallPermissionAttachment::default();
        let app_data_prepare_task = PackageAppDataPrepareTask {
            snapshot_authority: snapshot_authority.clone(),
            abi_environment: Arc::clone(&abi_environment),
            storage_flags: app_data_boot_plan.storage_flags,
            file_encrypted: app_data_boot_plan.file_encrypted,
            deferred_packages: app_data_boot_plan.deferred_packages,
        };
        let system_data_loader_removal = Arc::new(PackageSystemDataLoaderRemovalRuntime::new(
            snapshot_authority.clone(),
            &package_handler,
            PackageInternalRemovalAttachments {
                device_policy: internal_removal_device_policy.clone(),
                activity_manager: package_uninstall_activity_manager.clone(),
                permission: package_uninstall_permission.clone(),
            },
            domain_verification_settings,
            Arc::clone(&domain_verification_boot_inventory_complete),
        ));
        let enable_free_cache_v2 =
            rustutils::system_properties::read_bool("fw.free_cache_v2", true)
                .map_err(|error| format!("reading Package free-cache-v2 configuration: {error}"))?;
        let free_storage = Arc::new(PackageFreeStorageRuntime {
            snapshot_authority: snapshot_authority.clone(),
            internal_removal: PackageInternalRemovedBySystemAuthority {
                runtime: Arc::clone(&system_data_loader_removal),
            },
            enable_free_cache_v2,
            attachments: Mutex::new(PackageFreeStorageAttachments::default()),
        });
        // Original scan's Permission declarations are visible before any queued cleanup can
        // acquire the two construction monitors. No Rust snapshot lock crosses this callback.
        complete_permission_scan()?;
        // Inside the same constructor monitors, after the staged scan's real Permission
        // registration, and before publication. No Rust data guard crosses this query.
        // Acquire the original query source here, not during the host's argument evaluation:
        // PMS's restore and scan above must run before this source is used, while AMS's later
        // UID-source attachment is not a prerequisite for the original checkPermission call.
        let installer_permissions = installer_permissions()?;
        enabled_settings.initialize(&installer_users, installer_permissions.as_ref())
            .map_err(PackageConstructionFailure::Original)?;
        permission_policy_projection.complete_runtime_permissions_boot_restore()
            .map_err(PackageConstructionFailure::Original)?;
        Ok(Self {
            service_identity: package_internal.service_identity,
            snapshot_authority,
            mutation_lock,
            abi_environment,
            seinfo,
            shutdown_persistence,
            shutdown_endpoint_taken: AtomicBool::new(false),
            shutdown_endpoint_ready: AtomicBool::new(false),
            package_installer_snapshot_facts_source_taken: AtomicBool::new(false),
            package_install_session_authority_handoff_taken: AtomicBool::new(false),
            package_installer_direct_effects_handoff_taken: AtomicBool::new(false),
            legacy_obb_migration_source_taken: AtomicBool::new(false),
            process_storage_facts_source_taken: AtomicBool::new(false),
            system_data_loader_removal_notifier_taken: AtomicBool::new(false),
            permission_policy_broadcast_delivery_taken: AtomicBool::new(false),
            permission_controller_binder_taken: AtomicBool::new(false),
            package_install_handler,
            enabled_settings,
            system_ready_settings: Mutex::new(None),
            module_info,
            instant_app_resolver_component,
            legacy_obb_migration,
            package_manager_bg_handler: inputs.package_manager_bg_handler,
            package_installer_binder,
            system_data_loader_removal,
            uninstall_protected_packages,
            device_policy_mirror,
            internal_removal_device_policy,
            package_uninstall_locked_task: PackageUninstallLockedTaskAttachment::default(),
            package_uninstall_activity_manager,
            package_uninstall_permission,
            free_storage,
            system_data_loader_removal_package_callbacks,
            permission_policy_projection,
            domain_verification_lifecycle_dispatch,
            domain_verification_boot_inventory_complete,
            composition: Mutex::new(PackageSystemServerComposition {
                service: Some(service),
                package_binder: Some(package_binder),
                package_metadata_sources,
                preferred_activities,
                publication: PackagePublicationState::Unpublished,
                app_data_prepare_task: Some(app_data_prepare_task),
                app_data_prepare_task_taken: false,
                app_data_prepare_future: None,
                app_data_prepare_future_attached: false,
                runtime_permission_persistence_attached: true,
                native_application_artifacts_attached: false,
                activity_manager_consumer: None,
                data_loader_package_resolver: None,
                device_policy_profile_broadcast: None,
                domain_verification_settings_connected: true,
                domain_verification_lifecycle: inputs.domain_verification_lifecycle,
                domain_verification_boot_inventory_started: false,
                domain_verification_boot_inventory_complete: false,
                failure: None,
            }),
        })
        }));
        let owner = outcome?;
        // Original cache uncork follows leaving both PMS monitors, never a failure finally.
        native_framework::native_package_framework_cache::uncork_package_info_cache()
            .map_err(|code| format!("PackageInfo cache uncork failed: {code}"))?;
        owner.enabled_settings.constructor_finished();
        Ok(owner)
    }

    /// Returns Package's read-only snapshot authority for User/Permission adapters.
    pub fn snapshot_authority(&self) -> PackageSnapshotAuthority {
        self.snapshot_authority.clone()
    }

    /// Starts the first observable portion of API-34 `PackageManagerService.systemReady` after
    /// both Package Binders are published. The returned owner retains the two ContentService
    /// registrations and the live PMS-local instant-app state; later systemReady stages reuse
    /// this same object rather than registering replacement observers.
    pub fn start_system_ready_settings(
        &self,
        source: Arc<dyn PackageSystemReadySettingsSource>,
    ) -> Result<Arc<NativePackageSystemReadySettingsOwner>, String> {
        {
            let composition = self.lock_composition()?;
            if composition.publication != PackagePublicationState::Published {
                return Err(
                    "Package systemReady Settings requires both published Package Binders"
                        .to_owned(),
                );
            }
            if let Some(failure) = &composition.failure {
                return Err(format!("Package composition is invalid: {failure}"));
            }
        }
        let mut slot = self
            .system_ready_settings
            .lock()
            .map_err(|_| "Package systemReady Settings owner lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err("Package systemReady Settings owner was started more than once".to_owned());
        }
        let owner = NativePackageSystemReadySettingsOwner::new(
            self.snapshot_authority.clone(),
            Arc::clone(&self.enabled_settings),
            Arc::clone(&self.permission_policy_projection),
            source,
        );
        // Original PMS mSystemReady is set before observer registration. It remains true if
        // subsequent systemReady work throws; it is not the observer owner's success phase.
        self.snapshot_authority.system_ready.store(true, std::sync::atomic::Ordering::Release);
        owner.start()?;
        *slot = Some(Arc::clone(&owner));
        Ok(owner)
    }

    /// PMS StorageEventHelper.reconcileApps over the real Package settings and Environment path.
    /// Destructive orphan removal is not reached by the reference boot directory and remains an
    /// explicit missing operation, not an empty cleanup success or a substitute filesystem owner.
    pub fn reconcile_storage_apps(
        &self,
        volume_uuid: Option<&str>,
        is_stage_name: fn(&str) -> bool,
    ) -> Result<(), String> {
        let code_paths = {
            let snapshot = self.snapshot_authority.snapshot.read().map_err(|_| {
                "Package snapshot lock poisoned during app reconciliation".to_owned()
            })?;
            snapshot
                .settings
                .packages_in_array_map_order()
                .map(|(_, package)| package.code_path().to_owned())
                .collect::<Vec<_>>()
        };
        let directory = native_framework::AndroidUserStorageEnvironment::from_process_environment()?
            .data_app_directory(volume_uuid)?;
        let orphaned = storage_event_helper::PackageStorageEventHelper::orphaned_code_paths(
            &directory,
            &code_paths,
            is_stage_name,
        )?;
        if !orphaned.is_empty() {
            return Err(format!(
                "Package reconcileApps reached orphaned code paths {orphaned:?}; original logCriticalInfo/RemovePackageHelper cleanup is not implemented"
            ));
        }
        Ok(())
    }

    /// Returns the one Package-owned SELinuxMMAC policy generation used by both boot label
    /// derivation and ordinary install reconciliation.
    pub fn package_install_seinfo_source(&self) -> Arc<dyn PackageSeInfoSource> {
        self.seinfo.clone()
    }


    /// Returns Package's generation-bound half of API-34 application resource assets.
    ///
    /// The source retains this exact Package snapshot authority, owns no second package cache,
    /// and never reaches into OverlayManager or Resources. Integration gives it to the shared
    /// Resources owner, which joins the independent overlay projection and revalidates both
    /// generations immediately before constructing or reusing assets.
    pub fn resource_asset_facts_source(&self) -> PackageResourceAssetFactsSource {
        PackageResourceAssetFactsSource::new(self.snapshot_authority())
    }

    /// Returns Package's generation-bound source for OverlayManager reconciliation.
    ///
    /// `system_config` delegates to the real process-shared SystemConfig owner for named actors
    /// and the overlay-config-signature package. This source retains no Overlay settings, idmap,
    /// fabricated-overlay, or per-user runtime enablement state.
    pub fn overlay_package_facts_source(
        &self,
        system_config: Arc<dyn PackageOverlaySystemConfigSource>,
    ) -> PackageOverlayFactsSource {
        PackageOverlayFactsSource::new(self.snapshot_authority(), system_config)
    }

    /// Returns PackageManager's live raw-facts source for the SettingsProvider V2 image.
    ///
    /// The source owns no cache or policy. Integration adapts each result directly into the V2
    /// callback output and SettingsProvider retains moved/readable/restricted/AppOps/notification
    /// semantics. Cached callback results must be revalidated immediately before reuse.
    pub fn settings_provider_facts_source(&self) -> PackageSettingsProviderFactsSource {
        PackageSettingsProviderFactsSource::new(self.snapshot_authority())
    }

    /// Returns PackageManager's live source for WatchdogRollbackLogger's logging parent lookup.
    ///
    /// The source retains only Package's existing snapshot authority. Integration maps its
    /// immutable package/version value to Rollback's `VersionedPackage` and revalidates the
    /// receipt immediately before returning from `RollbackHealthEnvironment`.
    pub fn rollback_logging_parent_facts_source(&self) -> PackageRollbackLoggingParentFactsSource {
        PackageRollbackLoggingParentFactsSource::new(self.snapshot_authority())
    }

    /// Returns the existing API-34 PackageHandler for Package's process-local Backup
    /// `POST_INSTALL` gate.
    ///
    /// New PackageInstaller session-authority composition must use
    /// [`Self::take_package_install_session_authority_handoff`] so it receives the matching
    /// snapshot/lock and post-install endpoints rather than treating this queue as a second
    /// install authority.
    pub fn package_install_handler(&self) -> Result<PackageInstallHandlerExecutor, String> {
        let composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        Ok(self.package_install_handler.clone())
    }

    /// Moves the unique fresh-snapshot source into PackageInstaller's constructor.
    ///
    /// The returned source retains this Package owner's existing snapshot authority and creates
    /// no registry copy or queue. A second source could let two PackageInstaller owners claim the
    /// same Package publication contract, so the construction edge is exact-once.
    pub fn take_package_installer_snapshot_facts_source(
        &self,
    ) -> Result<PackageInstallerSnapshotFactsSource, String> {
        let composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        let metadata = composition.package_metadata_sources.clone();
        drop(composition);
        self.package_installer_snapshot_facts_source_taken
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| {
                "PackageInstaller fresh-snapshot facts source was already taken".to_owned()
            })?;
        Ok(PackageInstallerSnapshotFactsSource::new(
            self.snapshot_authority(), metadata,
        ))
    }

    /// Releases PackageManagerInternal's only legacy-OBB migration endpoint for Storage.
    ///
    /// Integration takes this before Package Binder publication and retains it in Storage's real
    /// `TYPE_EMULATED`/`STATE_MOUNTED` lifecycle. The source is intentionally not a Storage
    /// readiness acknowledgement: Storage still owns its app-data-isolation property, VolumeInfo
    /// truth, IVold currentness, FUSE set, replay completion, and AMS remount action. A duplicate
    /// source would permit competing Package completion generations, so it is rejected.
    pub fn take_legacy_obb_migration_source(
        &self,
    ) -> Result<PackageLegacyObbMigrationSource, String> {
        let composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        drop(composition);
        self.legacy_obb_migration_source_taken
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| "Package legacy OBB migration source was already taken".to_owned())?;
        Ok(PackageLegacyObbMigrationSource {
            package_handler: self.package_install_handler.clone(),
            runtime: Arc::clone(&self.legacy_obb_migration),
        })
    }

    /// Moves the unique Package-owned inputs for one real PackageInstaller install authority.
    ///
    /// Integration obtains this exactly once either while Package remains unpublished or after
    /// both Package Binders are fully published, then passes it to the Package install-effects
    /// constructor. The handoff is not a Package Binder-publication prerequisite: the current
    /// empty-session boot path does not enter an install operation. That constructor must use
    /// [`PackageSnapshotAuthority::with_install_lock`] followed by
    /// [`PackageSnapshotAuthority::with_install_snapshot_transaction`] on this exact authority,
    /// and must post all asynchronous install/POST_INSTALL work through this exact
    /// `PackageHandler`.  The handoff cannot be used to create a second session registry or to
    /// claim readiness before Permission, DomainVerification, Storage, Backup, D03, and
    /// staged/APEX participants have attached.
    pub fn take_package_install_session_authority_handoff(
        &self,
    ) -> Result<PackageInstallSessionAuthorityHandoff, String> {
        let composition = self.lock_composition()?;
        Self::ensure_operation_handoff_available(&composition)?;
        drop(composition);
        self.package_install_session_authority_handoff_taken
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| {
                "Package install session-authority handoff was already taken".to_owned()
            })?;
        let no_kill_observer_registrar: Arc<dyn PackageInstallNoKillObserverRegistrar> =
            self.system_data_loader_removal_package_callbacks.clone();
        let pending_kill_observer_registrar: Arc<dyn PackageInstallPendingKillObserverRegistrar> =
            self.system_data_loader_removal_package_callbacks.clone();
        let package_callbacks: Arc<dyn PackageInstallPackageCallbacks> =
            self.system_data_loader_removal_package_callbacks.clone();
        Ok(PackageInstallSessionAuthorityHandoff {
            snapshot_authority: self.snapshot_authority.clone(),
            abi_environment: Arc::clone(&self.abi_environment),
            package_handler: self.package_install_handler.clone(),
            integrity_verification_handoff_taken: Arc::new(AtomicBool::new(false)),
            no_kill_observer_registrar,
            pending_kill_observer_registrar,
            package_callbacks,
        })
    }

    /// Moves PackageManager's only direct-operation authority into PackageInstaller composition.
    ///
    /// Checksum work keeps this owner's live signing snapshot and existing `PackageManagerBg`;
    /// uninstall keeps the first ProtectedPackages stage, the late ATMS query, the private
    /// install/mutation lock path, the existing `PackageHandler`, and the pending-kill callback
    /// endpoint. ATMS attaches to its retained owner cell in normal system-server order; Package's
    /// `ProtectedPackages` object exists at PMS construction and receives later DPMS projections.
    /// No individual member can be taken separately and mistaken for a complete direct
    /// authority. Like the install handoff, this may be taken before publication or after the
    /// complete two-Binder publication transaction, but never during it.
    pub fn take_package_installer_direct_effects_handoff(
        &self,
    ) -> Result<PackageInstallerPackageDirectEffectsHandoff, String> {
        let composition = self.lock_composition()?;
        Self::ensure_operation_handoff_available(&composition)?;
        drop(composition);
        self.package_installer_direct_effects_handoff_taken
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| "PackageInstaller direct-effects handoff was already taken".to_owned())?;
        let uninstall_callbacks: Arc<dyn PackageUninstallPackageCallbacks> =
            self.system_data_loader_removal_package_callbacks.clone();
        Ok(PackageInstallerPackageDirectEffectsHandoff {
            checksum: PackageChecksumAuthorityHandoff {
                snapshot_authority: self.snapshot_authority.clone(),
                package_manager_bg_handler: self.package_manager_bg_handler.clone(),
            },
            snapshot_authority: self.snapshot_authority.clone(),
            package_handler: self.package_install_handler.clone(),
            protected_packages: PackageUninstallProtectedPackagesHandoff {
                consumer: self.uninstall_protected_packages.clone(),
                package_handler: self.package_install_handler.clone(),
            },
            locked_task: self.package_uninstall_locked_task.clone(),
            activity_manager: self.package_uninstall_activity_manager.clone(),
            permission: self.package_uninstall_permission.clone(),
            uninstall_callbacks,
        })
    }

    /// Attaches D03's ordinary PackageInstaller uninstall consumer exactly once.
    ///
    /// The attachment itself transfers this Package owner's real pending-kill callback endpoint
    /// before making AMS visible to direct-effects readiness. It remains valid after Package
    /// publication because AMS completes construction later in API 34.
    pub fn attach_package_uninstall_activity_manager_effects(
        &self,
        effects: Arc<dyn PackageUninstallActivityManagerEffects>,
    ) -> Result<(), String> {
        {
            let composition = self.lock_composition()?;
            if let Some(failure) = &composition.failure {
                return Err(format!("Package composition is invalid: {failure}"));
            }
        }
        let callbacks: Arc<dyn PackageUninstallPackageCallbacks> =
            self.system_data_loader_removal_package_callbacks.clone();
        self.package_uninstall_activity_manager
            .attach(effects, callbacks)
    }

    /// Attaches Permission's synchronous ordinary-uninstall lifecycle exactly once.
    ///
    /// This is intentionally independent from AMS's later `UID_REMOVED` callback. Until the
    /// Permission owner supplies this endpoint, direct-effects readiness and every uninstall
    /// attempt fail before Package mutation.
    pub fn attach_package_uninstall_permission_effects(
        &self,
        effects: Arc<dyn PackageUninstallPermissionEffects>,
    ) -> Result<(), String> {
        {
            let composition = self.lock_composition()?;
            if let Some(failure) = &composition.failure {
                return Err(format!("Package composition is invalid: {failure}"));
            }
        }
        self.package_uninstall_permission.attach(effects)
    }

    /// Attaches DevicePolicy's live active-admin/owner query used by internal `deletePackageX`.
    ///
    /// DevicePolicy is constructed after PMS in API 34, so this write-once edge remains valid
    /// after Package publication. It is intentionally independent from the external uninstall
    /// `ProtectedPackages` gate and from D04's locked-task query.
    pub fn attach_internal_removal_device_policy_source(
        &self,
        source: Arc<dyn PackageInternalRemovalDevicePolicySource>,
    ) -> Result<(), String> {
        {
            let composition = self.lock_composition()?;
            if let Some(failure) = &composition.failure {
                return Err(format!("Package composition is invalid: {failure}"));
            }
        }
        self.internal_removal_device_policy.attach(source)
    }

    /// Returns PackageManagerInternal's shared synchronous all-user removal authority.
    ///
    /// SharedLibraries and InstantAppRegistry retain clones of this one Package-owned endpoint;
    /// neither receives the snapshot, install lock, or any external-uninstall admission source.
    pub fn internal_removed_by_system_authority(
        &self,
    ) -> Result<PackageInternalRemovedBySystemAuthority, String> {
        let composition = self.lock_composition()?;
        if let Some(failure) = &composition.failure {
            return Err(format!("Package composition is invalid: {failure}"));
        }
        Ok(PackageInternalRemovedBySystemAuthority {
            runtime: Arc::clone(&self.system_data_loader_removal),
        })
    }

    /// Attaches the one mature Installer instance used by PMS free-storage ordering.
    pub fn attach_free_storage_installer(
        &self,
        installer: Arc<dyn PackageFreeStorageInstaller>,
    ) -> Result<(), String> {
        self.free_storage.attach_installer(installer)
    }

    /// Attaches StorageManager's live volume capacity and StorageManagerInternal cache endpoint.
    pub fn attach_free_storage_storage_source(
        &self,
        storage: Arc<dyn PackageFreeStorageStorageSource>,
    ) -> Result<(), String> {
        self.free_storage.attach_storage(storage)
    }

    /// Attaches SettingsProvider's live Global low-storage periods.
    pub fn attach_free_storage_settings_source(
        &self,
        settings: Arc<dyn PackageFreeStorageSettingsSource>,
    ) -> Result<(), String> {
        self.free_storage.attach_settings(settings)
    }

    /// Attaches PackageInstaller's owner-local eight-hour stage reclamation entry.
    pub fn attach_free_storage_package_installer_source(
        &self,
        package_installer: Arc<dyn PackageFreeStoragePackageInstallerSource>,
    ) -> Result<(), String> {
        self.free_storage
            .attach_package_installer(package_installer)
    }

    /// Returns PackageManagerInternal's one synchronous free-storage authority.
    pub fn free_storage_authority(&self) -> Result<PackageFreeStorageAuthority, String> {
        let composition = self.lock_composition()?;
        if let Some(failure) = &composition.failure {
            return Err(format!("Package composition is invalid: {failure}"));
        }
        Ok(PackageFreeStorageAuthority {
            runtime: Arc::clone(&self.free_storage),
        })
    }

    /// Attaches D04's real `ActivityTaskManagerInternal.isBaseOfLockedTask` projection once.
    ///
    /// API 34 constructs ATMS before PMS, while this one-way seam is attached as soon as both
    /// process-local owners exist. It accepts no cached package list and does not mark
    /// PackageInstaller ready by itself.
    pub fn attach_package_uninstall_locked_task_source(
        &self,
        source: Arc<dyn PackageUninstallLockedTaskSource>,
    ) -> Result<(), String> {
        {
            let composition = self.lock_composition()?;
            if let Some(failure) = &composition.failure {
                return Err(format!("Package composition is invalid: {failure}"));
            }
        }
        self.package_uninstall_locked_task.attach(source)
    }

    /// Returns PackageManagerInternal's live `ProtectedPackages` mirror endpoint. DPMS invokes
    /// it after restoring Owners and on later owner-protected-package changes; Package retains
    /// the state and all uninstall reads.
    pub fn device_policy_mirror(&self) -> PackageDevicePolicyMirror {
        self.device_policy_mirror.clone()
    }

    /// Returns Package's live narrow input surface for Permission composition.  The returned
    /// authority is another handle to the same snapshot and PMS monitor; it is not a copied
    /// PackageSnapshot or a host-owned cache.
    pub fn permission_package_authority(&self) -> PackageSnapshotAuthority {
        self.snapshot_authority()
    }

    /// Returns Package's one live, narrow API-34 `PermissionPolicyService` projection.
    ///
    /// The returned value retains this same Package snapshot and existing PackageSender observer
    /// endpoint; it is not a Package registry copy and has no dependency on Permission's crate.
    /// System-server composition adapts it to PermissionPolicy's traits without moving Package
    /// authority into the host. The matching D03 broadcast-delivery endpoint must be taken and
    /// acknowledged before the Policy adapter starts.
    pub fn permission_policy_package_projection(
        &self,
    ) -> Result<Arc<PackagePermissionPolicyProjection>, String> {
        let composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        Ok(Arc::clone(&self.permission_policy_projection))
    }

    /// Releases the one typed ingress that D03's real BroadcastQueue attaches for
    /// PermissionPolicy's `PACKAGE_ADDED`/`PACKAGE_CHANGED` receiver.
    ///
    /// The endpoint contains no broadcast queue, Package cache, or receiver registration state.
    /// D03 must connect it to the actual delivered receiver path and then call
    /// [`Self::acknowledge_permission_policy_broadcast_delivery_attachment`] before
    /// PermissionPolicy's Package observer is registered. A second handoff is rejected rather
    /// than allowing two broadcast paths to update the same policy.
    pub fn take_permission_policy_broadcast_delivery_endpoint(
        &self,
    ) -> Result<PackagePermissionPolicyBroadcastDeliveryEndpoint, String> {
        let composition = self.lock_composition()?;
        // PermissionPolicy starts after PMS.main published Package. This is a late receiver
        // attachment, not a Package publication prerequisite; preserve invalidation/exact-once.
        if let Some(failure) = &composition.failure {
            return Err(format!("Package composition is invalid: {failure}"));
        }
        drop(composition);
        self.permission_policy_broadcast_delivery_taken
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| {
                "PermissionPolicy Package broadcast-delivery endpoint was already taken".to_owned()
            })?;
        Ok(self
            .permission_policy_projection
            .broadcast_delivery_endpoint())
    }

    /// Records that the exact Package-provided broadcast ingress is connected to D03's original
    /// BroadcastQueue receiver path.
    ///
    /// This is an explicit external gate, not an assertion that Package sent a broadcast. Until
    /// it succeeds, PermissionPolicy registration fails before any PackageList observer is
    /// installed, so a missing D03 edge cannot create partial policy readiness.
    pub fn acknowledge_permission_policy_broadcast_delivery_attachment(
        &self,
    ) -> Result<(), String> {
        let composition = self.lock_composition()?;
        if let Some(failure) = &composition.failure {
            return Err(format!("Package composition is invalid: {failure}"));
        }
        if !self
            .permission_policy_broadcast_delivery_taken
            .load(Ordering::Acquire)
        {
            return Err(
                "PermissionPolicy Package broadcast delivery was acknowledged before its endpoint was taken"
                    .to_owned(),
            );
        }
        drop(composition);
        self.permission_policy_projection
            .acknowledge_broadcast_delivery_attachment()
    }

    /// Returns Package's settings-write authority for Permission definition persistence.
    /// Keeping this distinct at the API boundary prevents a host from reaching into Package
    /// settings or substituting a Permission-owned file writer.
    pub fn permission_settings_authority(&self) -> PackageSnapshotAuthority {
        self.snapshot_authority()
    }

    /// Returns Package's existing Settings scheduler for DomainVerification's one-shot
    /// post-restore attachment. The host adapter adds no file, state, queue, or serialization.
    pub fn domain_verification_settings_authority(&self) -> PackageSnapshotAuthority {
        self.snapshot_authority()
    }

    /// Returns Package's live read-only DomainVerification facts.
    ///
    /// The caller binds this same authority to DomainVerification's narrow Permission and
    /// Settings.Global sources exactly once.  It is deliberately separate from the Settings
    /// participant above: this handle exposes no Domain state or persistence operation and does
    /// not allow the host to retain a Package snapshot.
    pub fn domain_verification_package_authority(&self) -> PackageSnapshotAuthority {
        self.snapshot_authority()
    }

    /// Records that Integration successfully attached Package's real settings scheduler back to
    /// the same DomainVerification participant used during recovery. This acknowledgement is
    /// construction-only and gates Package Binder publication.
    pub fn acknowledge_domain_verification_settings_attachment(&self) -> Result<(), String> {
        let mut composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        if composition.domain_verification_settings_connected {
            return Err(Self::fail(
                &mut composition,
                "DomainVerification Package settings attachment was acknowledged more than once",
            ));
        }
        composition.domain_verification_settings_connected = true;
        Ok(())
    }

    /// Posts the recovered Package boot inventory to the one DomainVerification lifecycle
    /// adapter, then posts the API-34 `setProxy` replacement and the inventory-complete edge.
    ///
    /// This is deliberately invoked only after DomainVerification has attached its write path to
    /// the same Package settings participant used for resilient recovery. Package copies neither
    /// Domain settings nor Domain state: the queued work carries only active package names, and
    /// the Domain-side adapter reads each fresh Package projection when the actual work runs.
    ///
    /// Package releases its composition and snapshot/mutation locks, then submits the real boot
    /// batch to its existing Handler. Earlier system-package cleanup retains FIFO precedence;
    /// each recovered addPackage, setProxy and completion returns before publication. The same
    /// synchronous executor used by Package operations propagates rejection, operation failure
    /// and queue retirement without imposing an AOSP-nonexistent startup deadline.
    pub fn complete_domain_verification_boot_inventory(&self) -> Result<(), String> {
        let adapter = {
            let mut composition = self.lock_composition()?;
            Self::ensure_unpublished(&composition)?;
            if !composition.domain_verification_settings_connected {
                return Err(
                    "Package DomainVerification boot inventory is blocked until its restored settings attachment is acknowledged"
                        .to_owned(),
                );
            }
            if composition.domain_verification_boot_inventory_started {
                return Err(
                    "Package DomainVerification boot inventory was already started; it may not be announced twice"
                        .to_owned(),
                );
            }
            composition.domain_verification_boot_inventory_started = true;
            Arc::clone(&composition.domain_verification_lifecycle)
        };

        let enqueue_result = (|| {
            let _dispatch = self.lock_domain_verification_lifecycle_dispatch()?;
            let packages = self.domain_verification_boot_scan_package_names()?;
            self.package_install_handler.execute_sync(move || adapter.complete_boot_inventory(packages))
        })();

        let mut composition = self.lock_composition()?;
        match enqueue_result {
            Ok(()) => {
                if let Some(failure) = &composition.failure {
                    return Err(format!("Package composition is invalid: {failure}"));
                }
                composition.domain_verification_boot_inventory_complete = true;
                self.domain_verification_boot_inventory_complete
                    .store(true, Ordering::Release);
                Ok(())
            }
            Err(error) => Err(Self::fail(&mut composition, error)),
        }
    }

    /// Posts Package's `DomainVerificationManagerInternal.addPackage` edge after the caller has
    /// atomically published the new Package snapshot. The caller must be the existing serialized
    /// PackageManager lifecycle path, so its mutation and this queue edge remain in one FIFO with
    /// later fresh-projection execution. This method holds no Package state lock while crossing
    /// the owner boundary.
    pub fn on_domain_verification_package_added(&self, package_name: &str) -> Result<(), String> {
        self.require_active_domain_verification_package(package_name)?;
        self.post_domain_verification_lifecycle_event(
            PackageDomainVerificationLifecycleEvent::PackageAdded {
                package_name: package_name.to_owned(),
            },
        )
    }

    /// Posts Package's `DomainVerificationManagerInternal.migrateState` edge after a replacement
    /// snapshot is visible. A replacement is intentionally distinct from a fresh addition. Like
    /// add, this belongs on PackageManager's serialized lifecycle path.
    pub fn on_domain_verification_package_updated(&self, package_name: &str) -> Result<(), String> {
        self.require_active_domain_verification_package(package_name)?;
        self.post_domain_verification_lifecycle_event(
            PackageDomainVerificationLifecycleEvent::PackageUpdated {
                package_name: package_name.to_owned(),
            },
        )
    }

    /// Retains the unique PackageInstaller Binder returned through PackageManager's facade.
    ///
    /// The host passes the opaque Binder obtained from PackageInstaller's single release point;
    /// this Package owner retains it but has no typed dependency on PackageInstaller's business
    /// AIDL and therefore cannot become a second installer authority. Missing or duplicate
    /// handoff blocks Package Binder publication rather than publishing a facade with a noop or
    /// replacement Binder.
    pub fn attach_package_installer_binder(&self, binder: SpIBinder) -> Result<(), String> {
        {
            let composition = self.lock_composition()?;
            Self::ensure_unpublished(&composition)?;
        }
        if let Err(error) = self.package_installer_binder.attach(binder) {
            let mut composition = self.lock_composition()?;
            return Err(Self::fail(
                &mut composition,
                format!("PackageInstaller Binder handoff failed: {error}"),
            ));
        }
        Ok(())
    }

    /// Returns the exact PackageInstaller Binder retained for the future PackageManager facade.
    ///
    /// This is deliberately the only Package-side installer Binder access. The facade layer may
    /// reconstitute the Installer owner's typed interface from this Binder, but it must not add
    /// Package-local per-`IPackageManager` forwarding methods or cache installer state.
    pub fn package_installer_binder(&self) -> Result<SpIBinder, String> {
        self.package_installer_binder.binder()
    }

    /// Returns Package's one live `PackageSender`/PMS observer endpoint for the AMS removal
    /// bridge.
    ///
    /// Integration passes this exact value into its removal-effects adapter during the write-once
    /// attach below. It must neither construct a second observer registry nor cache Package
    /// replacement visibility decisions.
    pub fn system_data_loader_removal_package_callbacks(
        &self,
    ) -> Result<Arc<dyn PackageSystemDataLoaderRemovalPackageCallbacks>, String> {
        let composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        let callbacks: Arc<dyn PackageSystemDataLoaderRemovalPackageCallbacks> =
            self.system_data_loader_removal_package_callbacks.clone();
        Ok(callbacks)
    }

    /// Returns Package's sole ordinary-uninstall callback endpoint for D03.
    ///
    /// The same concrete endpoint owns PackageList removal observers, framework `UserPackage`
    /// cache invalidation, and the existing PackageHandler no-kill observer map. D03 receives
    /// only this trait and cannot inspect or replace any of that Package-owned state.
    pub fn package_uninstall_package_callbacks(
        &self,
    ) -> Result<Arc<dyn PackageUninstallPackageCallbacks>, String> {
        let composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        let callbacks: Arc<dyn PackageUninstallPackageCallbacks> =
            self.system_data_loader_removal_package_callbacks.clone();
        Ok(callbacks)
    }

    /// Returns the concrete Package-owned registry used by PackageInstaller and PackageList
    /// clients to register their existing observer callbacks.
    ///
    /// This remains a Package construction API, not an AMS callback type; AMS receives only the
    /// trait-object endpoint above.
    pub fn system_data_loader_removal_package_observer_endpoint(
        &self,
    ) -> Result<Arc<PackageSystemDataLoaderRemovalPackageCallbacksEndpoint>, String> {
        let composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        Ok(Arc::clone(
            &self.system_data_loader_removal_package_callbacks,
        ))
    }

    /// Returns Package's sole post-install no-kill observer registrar for the live
    /// PackageInstaller effects adapter.
    ///
    /// Integration must retain this before Package Binder publication and call it from the actual
    /// Package install/restore post-install boundary, after the effective kill decision and
    /// before D03 replacement dispatch. The trait has no PackageInstaller session source and
    /// cannot be used to synthesize an install result.
    pub fn package_install_no_kill_observer_registrar(
        &self,
    ) -> Result<Arc<dyn PackageInstallNoKillObserverRegistrar>, String> {
        let composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        let registrar: Arc<dyn PackageInstallNoKillObserverRegistrar> =
            self.system_data_loader_removal_package_callbacks.clone();
        Ok(registrar)
    }

    /// Returns Package's sole post-install PackageList callback endpoint.
    ///
    /// Integration attaches this exact object to its one D03 post-install broadcast bridge before
    /// Package Binder publication. The bridge calls it only for the envelope's final
    /// `NotifyPackageList` step, after every preceding PackageSender broadcast was accepted; it
    /// must not create another observer registry or call it before a real Package post-commit
    /// event exists.
    pub fn package_install_package_callbacks(
        &self,
    ) -> Result<Arc<dyn PackageInstallPackageCallbacks>, String> {
        let composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        let callbacks: Arc<dyn PackageInstallPackageCallbacks> =
            self.system_data_loader_removal_package_callbacks.clone();
        Ok(callbacks)
    }

    /// Attaches framework `UserPackage`'s real cache invalidator to PackageSender's observer
    /// endpoint. A missing source deliberately blocks DataLoader deletion-effects readiness;
    /// Package may not publish a no-op cache invalidation path.
    pub fn attach_system_data_loader_user_package_cache_invalidator(
        &self,
        invalidator: Arc<dyn PackageSystemDataLoaderUserPackageCacheInvalidator>,
    ) -> Result<(), String> {
        let composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        drop(composition);
        self.system_data_loader_removal_package_callbacks
            .attach_user_package_cache_invalidator(invalidator)
    }

    /// Returns the retained PackageHandler notifier for PackageInstaller's live IMAGE_READY
    /// system-DataLoader failure callback.
    ///
    /// Integration obtains this exactly once when the first system-DataLoader operation path is
    /// composed. It may do so before Package publication or after both Binders are fully
    /// published, but never during the publication transaction. The returned handle keeps the
    /// live Package authority alive without passing a session object or Package registry.
    pub fn system_data_loader_removal_notifier(
        &self,
    ) -> Result<PackageSystemDataLoaderRemovalNotifier, String> {
        let composition = self.lock_composition()?;
        Self::ensure_operation_handoff_available(&composition)?;
        drop(composition);
        self.system_data_loader_removal_notifier_taken
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| {
                "Package system-DataLoader removal notifier was already taken".to_owned()
            })?;
        Ok(PackageSystemDataLoaderRemovalNotifier {
            runtime: Arc::clone(&self.system_data_loader_removal),
        })
    }

    /// Attaches PackageInstaller's live staged-session projection exactly once.
    ///
    /// The Integration implementation must be a pure adapter over PackageInstaller's Weak-backed
    /// source. Package does not accept a registry, persistence path, or replace operation.
    pub fn attach_package_installer_staged_session_source(
        &self,
        source: Arc<dyn PackageStagedSessionSource>,
    ) -> Result<(), String> {
        let mut composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        let staging = composition
            .service
            .as_ref()
            .and_then(|service| service.staging.clone());
        let Some(staging) = staging else {
            return Err(Self::fail(
                &mut composition,
                "Package production service omitted its staged-session consumer",
            ));
        };
        if let Err(error) = staging.attach(source) {
            return Err(Self::fail(&mut composition, error));
        }
        Ok(())
    }

    /// Returns the narrow callback Integration must attach to PackageInstaller's real staged-APEX
    /// transition producer. The callback retains no PackageInstaller state and always queries the
    /// already attached live source when invoked.
    pub fn staged_apex_observer_notifier(
        &self,
    ) -> Result<PackageStagedApexObserverNotifier, String> {
        let composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        let staging = composition
            .service
            .as_ref()
            .and_then(|service| service.staging.clone())
            .ok_or_else(|| {
                "Package production service omitted its staged-APEX observer facade".to_owned()
            })?;
        staging.session_source()?;
        Ok(PackageStagedApexObserverNotifier { staging })
    }

    /// Returns Package's live narrow User adapter surface. This is another handle to the same
    /// snapshot and PMS monitor; User receives no PackageSnapshot and cannot cache Package
    /// lifecycle state outside this owner.
    pub fn user_package_authority(&self) -> PackageSnapshotAuthority {
        self.snapshot_authority()
    }

    /// Returns Package's live narrow CrossProfileApps projection.
    ///
    /// CrossProfileApps performs its own construction readiness check through this value.  The
    /// projection is another handle to the one Package snapshot/mutation authority; it neither
    /// waits for nor couples itself to AMS, User, Permission, AppOps, or D04 lifecycle state.
    pub fn cross_profile_apps_package_adapter(&self) -> NativeCrossProfileAppsPackageAdapter {
        self.snapshot_authority.cross_profile_apps_package_adapter()
    }

    /// Returns Package's live narrow Role legacy-migration projection.
    ///
    /// Role consumes this during its own per-user restore.  The one-shot browser mutation still
    /// enters Package's existing mutation monitor, while all other facts read the current
    /// immutable Package snapshot.
    pub fn role_legacy_package_adapter(&self) -> NativeRoleLegacyPackageAdapter {
        self.snapshot_authority.role_legacy_package_adapter()
    }

    /// Releases an Arc clone of Package's exact Resources-owned framework generation.
    ///
    /// The returned projection keeps the same immutable native asset graph alive for a later
    /// in-process Resources consumer. It carries no Package snapshot, idmap path, generation,
    /// readiness state, or cached resource value, and taking multiple clones never reloads
    /// `framework-res.apk`.
    pub fn framework_resources_live_projection(&self) -> Result<Arc<FrameworkResources>, String> {
        let composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        drop(composition);
        let snapshot = self.snapshot_authority.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for framework Resources".to_owned()
        })?;
        snapshot
            .framework_package_config
            .as_ref()
            .map(FrameworkPackageConfig::live_resources)
            .ok_or_else(|| {
                "Package framework Resources generation is unavailable before publication"
                    .to_owned()
            })
    }

    /// Returns Package's live half of the Restrictions production adapter.
    ///
    /// The host must combine it with User's live unlock-state projection for each local-approval
    /// call. This source reads safe mode from this exact Package runtime instance.
    pub fn restrictions_package_source(&self) -> PackageRestrictionsSource {
        PackageRestrictionsSource::new(self.snapshot_authority())
    }

    /// Returns PackageManager's current safe-mode state from this boot/runtime instance.
    pub fn restrictions_safe_mode(
        &self,
    ) -> restrictions_consumer::PackageRestrictionsResolveSafeMode {
        self.snapshot_authority.restrictions_safe_mode()
    }

    /// Applies PackageManager's one-way `enterSafeMode` transition before system readiness.
    ///
    /// The shared host calls this from the existing safe-mode detection/AMS route; no separate
    /// Package state is constructed for Restrictions.
    pub fn enter_safe_mode_before_system_ready(&self) {
        self.snapshot_authority.enter_restrictions_safe_mode();
    }

    /// Returns the one PMS mutation monitor supplied to User construction.
    pub fn mutation_lock(&self) -> PackageMutationLock {
        self.mutation_lock.clone()
    }

    /// Returns UserDataPreparer's exact whole-batch `mInstallLock` capability. The host must pass
    /// it unchanged to User together with [`Self::user_package_authority`].
    pub fn user_data_install_lock(&self) -> PackageUserDataInstallLock {
        PackageUserDataInstallLock {
            snapshot: Arc::downgrade(&self.snapshot_authority.snapshot),
            install_lock: self.snapshot_authority.install_lock.clone(),
        }
    }

    /// Composes the sole Power-facing Package shutdown endpoint with the real process-wide
    /// PackageWatchdog edge.
    ///
    /// API 34 does not construct `PackageWatchdog` as a prerequisite of
    /// `PackageManagerService.main()` Binder publication. `PackageManagerService.shutdown()`
    /// obtains that singleton only when the later Power shutdown path invokes it. Native keeps
    /// the same ordering: this exact-once endpoint may be taken while Package is unpublished or
    /// after both Package Binders are fully published, but never across the two-step publication
    /// transaction.
    pub fn take_shutdown_endpoint(
        &self,
        package_watchdog: Arc<dyn PackageWatchdogShutdownEndpoint>,
    ) -> Result<Arc<NativePackageManagerShutdownEndpoint>, String> {
        let composition = self.lock_composition()?;
        if let Some(failure) = &composition.failure {
            return Err(format!("Package composition is invalid: {failure}"));
        }
        if matches!(
            composition.publication,
            PackagePublicationState::PackageBinderReleased
                | PackagePublicationState::PackageNativeBinderReleased
        ) {
            return Err(
                "Package shutdown endpoint cannot be taken during Binder publication".to_owned(),
            );
        }
        drop(composition);
        self.shutdown_endpoint_taken
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| "Package shutdown endpoint was already taken".to_owned())?;
        let persistence: Arc<dyn PackageShutdownPersistence> = self.shutdown_persistence.clone();
        let endpoint =
            NativePackageManagerShutdownEndpoint::new(PackageManagerShutdownDependencies {
                package_watchdog,
                persistence,
            });
        self.shutdown_endpoint_ready.store(true, Ordering::Release);
        Ok(endpoint)
    }

    /// Moves Package's deferred AppData work to the SystemServer host exactly once.
    ///
    /// The host submits the returned task to the existing `SystemServerInitThreadPool`, then
    /// immediately returns that actual future through `attach_app_data_prepare_future`.
    /// A submit failure is a SystemServer construction failure; the task must not be rerouted to
    /// an owner-local thread or executed inline as a compatibility fallback.
    pub fn take_app_data_prepare_task(&self) -> Result<PackageAppDataPrepareTask, String> {
        let mut composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        if composition.app_data_prepare_task_taken {
            return Err(Self::fail(
                &mut composition,
                "Package boot AppData task was taken more than once",
            ));
        }
        let task = composition.app_data_prepare_task.take().ok_or_else(|| {
            Self::fail(
                &mut composition,
                "Package boot AppData task is missing from production composition",
            )
        })?;
        composition.app_data_prepare_task_taken = true;
        Ok(task)
    }

    /// Attaches the one future assigned to PMS.mPrepareAppDataFuture at boot construction.
    /// Package owns its lifetime; the host may not retain a parallel readiness handle.
    pub fn attach_app_data_prepare_future(
        &self,
        future: SystemServerInitFuture,
    ) -> Result<(), String> {
        let mut composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        if !composition.app_data_prepare_task_taken || composition.app_data_prepare_future_attached
        {
            return Err(Self::fail(
                &mut composition,
                "Package boot AppData future was attached without one preceding task handoff or more than once",
            ));
        }
        composition.app_data_prepare_future = Some(Arc::new(future));
        composition.app_data_prepare_future_attached = true;
        Ok(())
    }

    /// PMS.waitForAppDataPrepared, called by SystemServer's goingCallback before third-party
    /// app phase. No Package monitor is held across Future.get; failure retains the same future
    /// and its original exception for an attempted retry or outer RuntimeInit handling.
    pub fn wait_for_app_data_prepared(&self) -> Result<(), SystemServerInitThreadPoolError> {
        let future = {
            let composition = self
                .lock_composition()
                .map_err(SystemServerInitThreadPoolError::from)?;
            if !composition.app_data_prepare_future_attached {
                return Err(SystemServerInitThreadPoolError::from(
                    "Package boot AppData future was never attached".to_owned(),
                ));
            }
            composition.app_data_prepare_future.clone()
        };
        let Some(future) = future else {
            // A previous successful wait cleared PMS.mPrepareAppDataFuture.
            return Ok(());
        };
        future.wait("wait for prepareAppData")?;
        let mut composition = self
            .lock_composition()
            .map_err(SystemServerInitThreadPoolError::from)?;
        if composition
            .app_data_prepare_future
            .as_ref()
            .map_or(false, |stored| Arc::ptr_eq(stored, &future))
        {
            composition.app_data_prepare_future = None;
        }
        Ok(())
    }

    /// Returns Package's narrow immutable process-storage fact source for Integration.
    ///
    /// Integration takes this once while composing the unpublished owners, publishes its first
    /// complete projection to Storage, and retains the source only to re-pull after Package's
    /// existing PackageHandler added/changed/removed callbacks. The source contains no Storage
    /// authority and creates no Package cache, observer registry, Handler, or thread.
    pub fn process_storage_facts_source(
        &self,
    ) -> Result<Arc<PackageProcessStorageFactsSource>, String> {
        let composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        drop(composition);
        self.process_storage_facts_source_taken
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| "Package process-storage facts source was already taken".to_owned())?;
        Ok(Arc::new(PackageProcessStorageFactsSource {
            snapshot_authority: self.snapshot_authority.clone(),
        }))
    }

    /// Releases Package's one unpublished, owner-specific PermissionController Binder.
    ///
    /// The endpoint retains the same live Package snapshot and recovered Settings persistence
    /// sub-owner. Integration may carry it only through AMS's generation-checked bindApplication
    /// path; it is never registered in ServiceManager.
    pub fn take_permission_controller_binder(
        &self,
    ) -> Result<Strong<dyn INativePackagePermissionController>, String> {
        let composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        if !composition.runtime_permission_persistence_attached {
            return Err(
                "Package PermissionController Binder is blocked until runtime-permission recovery completes"
                    .to_owned(),
            );
        }
        let metadata_sources = Arc::clone(&composition.package_metadata_sources);
        let preferred_activities = composition.preferred_activities.clone();
        drop(composition);
        self.permission_controller_binder_taken
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| "Package PermissionController Binder was already taken".to_owned())?;
        let allowed_controller_app_id = self.snapshot_authority.permission_controller_app_id()?;
        Ok(
            permission_consumer::PackagePermissionControllerService::new(
                self.snapshot_authority.clone(),
                Arc::clone(&self.permission_policy_projection),
                allowed_controller_app_id,
                metadata_sources,
                preferred_activities,
            )?
            .into_binder(),
        )
    }

    /// Attaches the product build's complete Native application artifact inventory exactly once.
    ///
    /// Integration must pass records emitted by the build/install association for this product;
    /// Package accepts no package-name template, UID lookup, path hash, default ID, or inferred
    /// registry entry. Every record is checked against the already reconciled boot scan's exact
    /// PackageSetting code path/version and ABI-selected ISA before it enters this still-
    /// unpublished snapshot. Boot scan does not load every application's code: the file is
    /// opened and verified by ActivityThread's image host only when the application is bound.
    /// Requiring every image file here would add a Package readiness dependency absent from
    /// AOSP's Package scan and prevent unrelated services from starting. The attachment does
    /// not advance the generation because no Package consumer is publishable before this
    /// construction edge completes.
    pub fn attach_native_application_artifacts(
        &self,
        artifacts: Vec<NativeApplicationArtifact>,
    ) -> Result<(), String> {
        let mut composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        if composition.native_application_artifacts_attached {
            return Err(Self::fail(
                &mut composition,
                "Native application artifacts were attached to Package more than once",
            ));
        }
        if composition.activity_manager_consumer.is_some() {
            return Err(Self::fail(
                &mut composition,
                "Native application artifacts were attached after ActivityManager composition",
            ));
        }
        if artifacts.is_empty() {
            return Err(Self::fail(
                &mut composition,
                "Native application artifact inventory is empty",
            ));
        }
        let attach_result = self.mutation_lock.with_lock(|| {
            let mut snapshot = self
                .snapshot_authority
                .snapshot
                .write()
                .map_err(|_| "Package snapshot write lock poisoned".to_owned())?;
            if snapshot.native_application_artifacts.is_some() {
                return Err("Package snapshot already has a Native artifact inventory".to_owned());
            }
            let mut attached = BTreeMap::new();
            for artifact in artifacts {
                validate_native_application_artifact(
                    &snapshot,
                    self.abi_environment.as_ref(),
                    &artifact,
                )?;
                let package_name = artifact.package_name().to_owned();
                if attached.insert(package_name.clone(), artifact).is_some() {
                    return Err(format!(
                        "Native application artifact inventory duplicates package {package_name:?}"
                    ));
                }
            }
            snapshot.native_application_artifacts = Some(attached);
            Ok::<(), String>(())
        });
        if let Err(error) = attach_result {
            return Err(Self::fail(
                &mut composition,
                format!("Native application artifact attachment failed: {error}"),
            ));
        }
        composition.native_application_artifacts_attached = true;
        Ok(())
    }

    /// Attaches ActivityManager's real User and Permission projections. Exactly one adapter is
    /// constructed and retained by this Package owner; ABI facts come from Package's composition,
    /// not from a second host-provided environment. The Permission GID source must be the exact
    /// source returned by Permission's post-`complete_package_boot` lifecycle getter; that getter
    /// is what proves Package scan reconciliation, runtime-permission restore, and AMS's
    /// Permission UID-source attachment have completed. Package separately verifies that the
    /// same Permission composition already attached its generation-bound grant projection to
    /// Package Settings' physical persistence owner.
    pub fn attach_activity_manager_consumer(
        &self,
        users: Arc<UserControllerAuthority>,
        permission_gids: Arc<dyn ActivityManagerPermissionGidSource>,
        permission_queries: Arc<dyn crate::native_permission_client::PackageInfoPermissionSource>,
    ) -> Result<Arc<ActivityManagerPackageConsumer>, PackageConstructionFailure> {
        let mut composition = self.lock_composition()?;
        Self::ensure_unpublished(&composition)?;
        if !composition.runtime_permission_persistence_attached {
            return Err(
                "Package ActivityManager consumer is blocked until Permission attaches its runtime-permission grant projection to Package Settings"
                    .to_owned().into(),
            );
        }
        if !composition.native_application_artifacts_attached {
            return Err(
                "Package ActivityManager consumer is blocked until the build-produced Native application artifact inventory is attached"
                    .to_owned().into(),
            );
        }
        if composition.activity_manager_consumer.is_some() {
            return Err(Self::fail(
                &mut composition,
                "Package ActivityManager consumer was attached more than once",
            ).into());
        }
        // `Settings.writeLPr()` refreshes packages.list only after Permission has reconciled its
        // grants. Package core restoration intentionally precedes Permission, so complete the
        // same derived-file edge here, still before either Package Binder is publishable.
        let package_list_result = self.mutation_lock.with_lock(|| -> Result<(), crate::native_package_state::package_list::JournalFailure> {
            let snapshot = self
                .snapshot_authority
                .snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
            for (package_name, setting) in snapshot.settings.packages() {
                self.abi_environment
                    .process_instruction_set(setting.primary_cpu_abi())
                    .map_err(|error| {
                        format!(
                            "Package setting {package_name:?} has an invalid selected process ABI: {error}"
                        )
                    })?;
            }
            let write_package_list = !snapshot.boot_global_settings_write_failed;
            drop(snapshot);
            if !write_package_list { return Ok(()); }
            let package_list = self.snapshot_authority.package_list_persistence.lock()
                .map_err(|_| "Package list persistence lock poisoned".to_owned())?
                .clone().ok_or_else(|| "Package list persistence is not attached".to_owned())?;
            package_list.write_now()
        });
        if let Err(error) = package_list_result {
            return Err(match error {
                crate::native_package_state::package_list::JournalFailure::Original(error) => PackageConstructionFailure::Original(error),
                crate::native_package_state::package_list::JournalFailure::Diagnostic(error) => Self::fail(
                    &mut composition, format!("Package packages.list finalization failed: {error}")).into(),
            });
        }
        let consumer = Arc::new(ActivityManagerPackageConsumer::new(
            self.snapshot_authority.clone(),
            Arc::clone(&composition.package_metadata_sources),
            self.package_install_handler.clone(),
            permission_queries,
            Arc::clone(&users),
            permission_gids,
            Arc::clone(&self.abi_environment),
            Arc::clone(
                &self
                    .uninstall_protected_packages
                    .device_provisioning_package,
            ),
        ));
        // DataLoaderManager performs the same explicit service query after PMS is live. Reuse
        // this exact attached Package/AMS resolver rather than creating a second component or
        // Package snapshot source for the later DataLoader attachment.
        let data_loader_package_resolver = Arc::new(PackageDataLoaderResolver::new(
            Arc::clone(&consumer), self.snapshot_authority.explicit_intent_filter_compat.clone()));
        let profile_broadcast = Arc::new(NativeDevicePolicyProfileBroadcastPackageAdapter::new(
            self.snapshot_authority.clone(),
            users,
        ));
        composition.activity_manager_consumer = Some(Arc::clone(&consumer));
        composition.data_loader_package_resolver = Some(data_loader_package_resolver);
        composition.device_policy_profile_broadcast = Some(profile_broadcast);
        Ok(consumer)
    }

    /// Returns the unique Package-owned ActivityManager adapter after it has been attached.
    pub fn activity_manager_consumer(&self) -> Result<Arc<ActivityManagerPackageConsumer>, String> {
        let composition = self.lock_composition()?;
        if let Some(failure) = &composition.failure {
            return Err(format!("Package composition is invalid: {failure}"));
        }
        composition.activity_manager_consumer.clone().ok_or_else(|| {
            "Package ActivityManager consumer has not been attached; Package Binder publication is blocked"
                .to_owned()
        })
    }

    /// Returns Package's unique generation-bound ContentProvider facts source for AMS
    /// composition. The trait object is an unsized clone of the already attached
    /// `ActivityManagerPackageConsumer`; it does not construct another resolver, snapshot source,
    /// registry, or cache.
    pub fn content_provider_package_facts_source(
        &self,
    ) -> Result<Arc<dyn ContentProviderPackageFactsSource>, String> {
        let consumer = self.activity_manager_consumer()?;
        let source: Arc<dyn ContentProviderPackageFactsSource> = consumer;
        Ok(source)
    }

    /// Storage's PackageManagerInternal metadata query, sharing the live Package and User
    /// references without borrowing AMS process-launch prerequisites.
    pub fn system_provider_metadata_source(
        &self,
    ) -> Result<Arc<dyn activity_manager_consumer::SystemContentProviderMetadataSource>, String>
    {
        let composition = self.lock_composition()?;
        Ok(Arc::new(
            package_binder::NativeSystemProviderMetadataSource {
                authority: self.snapshot_authority.clone(),
                metadata: Arc::clone(&composition.package_metadata_sources),
            },
        ))
    }

    /// Original PMI ApplicationInfo queries for PlatformCompat, sharing PMS's live metadata
    /// dependencies and snapshot authority. No second state table or service is constructed.
    pub fn compat_package_source(
        &self,
    ) -> Result<Arc<dyn crate::native_platform_compat_runtime::CompatPackageSource>, String> {
        let composition = self.lock_composition()?;
        Ok(Arc::new(compat_consumer::NativeCompatPackageSource {
            authority: self.snapshot_authority.clone(),
            metadata: Arc::clone(&composition.package_metadata_sources),
        }))
    }

    /// Returns Package's unique generation- and boot-instance-bound ExternalStorageService facts
    /// source for the AMS/Storage composition route. This is a narrow trait view of the already
    /// attached `ActivityManagerPackageConsumer`; it creates no service resolver, bind state,
    /// session cache, registry, or thread.
    pub fn external_storage_service_package_facts_source(
        &self,
    ) -> Result<Arc<dyn PackageExternalStorageServiceFactsSource>, String> {
        let consumer = self.activity_manager_consumer()?;
        let source: Arc<dyn PackageExternalStorageServiceFactsSource> = consumer;
        Ok(source)
    }

    /// Returns Package's one generation-bound `checkPackageStartable` source for ProcessList.
    ///
    /// This is an unsized view of the already attached `ActivityManagerPackageConsumer`; it
    /// creates no Package snapshot, process registry, user-key cache, or replacement start
    /// policy. The D03 consumer must obtain Storage's live user-key result before the initial
    /// check and again immediately before PID publication, retaining the receipt only between
    /// those two Package calls.
    pub fn process_package_startability_source(
        &self,
    ) -> Result<Arc<dyn PackageProcessStartabilitySource>, String> {
        let consumer = self.activity_manager_consumer()?;
        let source: Arc<dyn PackageProcessStartabilitySource> = consumer;
        Ok(source)
    }

    /// Returns Package's unique generation-bound BackupAgent process-start facts source for AMS
    /// composition. This is another narrow trait view of the already attached
    /// `ActivityManagerPackageConsumer`; it creates no Backup state, resolver, cache, or thread.
    ///
    /// AMS owns BackupRecord mode/restricted-bind/start-sequence decisions and must bind the
    /// nonzero Package generation returned by this source to that existing lifecycle state.
    pub fn backup_agent_process_start_package_facts_source(
        &self,
    ) -> Result<Arc<dyn BackupAgentProcessStartPackageFactsSource>, String> {
        let consumer = self.activity_manager_consumer()?;
        let source: Arc<dyn BackupAgentProcessStartPackageFactsSource> = consumer;
        Ok(source)
    }

    /// Returns Package's unique generation-bound BackupAgent singleton source for AMS
    /// composition. This is a narrow trait view of the already attached
    /// `ActivityManagerPackageConsumer`; it creates no configured-component cache, Backup state,
    /// resolver, or thread.
    ///
    /// AMS must use its `instantiated_user_id` and nonzero generation for the subsequent
    /// process-start query; it must not derive a singleton boolean or substitute a user itself.
    pub fn backup_agent_singleton_package_source(
        &self,
    ) -> Result<Arc<dyn BackupAgentSingletonPackageSource>, String> {
        let consumer = self.activity_manager_consumer()?;
        let source: Arc<dyn BackupAgentSingletonPackageSource> = consumer;
        Ok(source)
    }

    /// Returns Package's one live `ACTION_LOAD_DATA` resolver for DataLoaderManager.
    ///
    /// Integration adapts this source directly to DataLoader's narrow trait after PMS/AMS
    /// composition. Each call still enters `ActivityManagerPackageConsumer` and reads a fresh
    /// Package snapshot; neither this owner nor the host retains a service candidate or caller
    /// visibility result.
    pub fn data_loader_package_resolver(&self) -> Result<Arc<PackageDataLoaderResolver>, String> {
        let composition = self.lock_composition()?;
        if let Some(failure) = &composition.failure {
            return Err(format!("Package composition is invalid: {failure}"));
        }
        composition.data_loader_package_resolver.clone().ok_or_else(|| {
            "Package DataLoader resolver has not been attached with the ActivityManager component source"
                .to_owned()
        })
    }

    /// Attaches the original PlatformCompat intent-filter policy once after Package reconciliation.
    pub(crate) fn attach_explicit_intent_filter_compat_source(
        &self,
        source: Arc<dyn ExplicitIntentFilterCompatSource>,
    ) -> Result<(), String> {
        let mut composition = self.lock_composition()?;
        if let Some(failure) = &composition.failure {
            return Err(format!("Package composition is invalid: {failure}"));
        }
        if let Err(error) = self.snapshot_authority.explicit_intent_filter_compat.attach(source) {
            return Err(Self::fail(
                &mut composition,
                format!("Package explicit-intent PlatformCompat attach failed: {error}"),
            ));
        }
        Ok(())
    }

    /// Returns Package's one live local projection for DevicePolicy's API-34 managed-profile
    /// manifest broadcasts.  The final SystemServer composition adapts this Package-owned value
    /// to DevicePolicy's narrow trait; Package intentionally has no dependency on DevicePolicy.
    ///
    /// It is constructed beside the mandatory ActivityManager component consumer, before Package
    /// Binder publication, so it shares the same current Package snapshot and User direct-Boot
    /// authority rather than creating a second resolver or caching package facts in the host.
    pub fn device_policy_profile_broadcast_package_adapter(
        &self,
    ) -> Result<Arc<NativeDevicePolicyProfileBroadcastPackageAdapter>, String> {
        let composition = self.lock_composition()?;
        if let Some(failure) = &composition.failure {
            return Err(format!("Package composition is invalid: {failure}"));
        }
        composition
            .device_policy_profile_broadcast
            .clone()
            .ok_or_else(|| {
                "Package DevicePolicy profile-broadcast adapter has not been attached; Package Binder publication is blocked"
                    .to_owned()
            })
    }

    /// Verifies the common API-34 pre-publication gate for both Package Binder endpoints.
    ///
    /// `package` and `package_native` are separate Binder objects, but neither may expose a
    /// partially reconciled Package owner. API-34 `PackageManagerService.main` constructs and
    /// retains PackageInstaller's nested Binder before it publishes these endpoints; it does not
    /// wait for `PackageInstallerService.systemReady()` or
    /// `restoreAndApplyStagedSessionIfNeeded()`. The constructed staged-APEX facade remains a
    /// real Package-native Binder dependency, while each later staged-APEX operation re-enters
    /// PackageInstaller's live source and fails closed until that owner is ready.
    fn ensure_binder_publication_ready(
        &self,
        expected_publication: PackagePublicationState,
    ) -> Result<(), String> {
        let composition = self.lock_composition()?;
        if let Some(failure) = &composition.failure {
            return Err(format!("Package composition is invalid: {failure}"));
        }
        if composition.publication != expected_publication {
            return Err(format!(
                "Package Binder publication is out of order: expected {expected_publication:?}, found {:?}",
                composition.publication
            ));
        }
        if !composition.runtime_permission_persistence_attached {
            return Err(
                "Package Binder publication is blocked until Permission's runtime-permission grant projection is attached exactly once"
                    .to_owned(),
            );
        }
        if !composition.native_application_artifacts_attached {
            return Err(
                "Package Binder publication is blocked until the build-produced Native application artifact inventory is attached exactly once"
                    .to_owned(),
            );
        }
        if composition.activity_manager_consumer.is_none() {
            return Err(
                "Package Binder publication is blocked until the ActivityManager Package consumer is attached exactly once"
                    .to_owned(),
            );
        }
        if !self
            .package_installer_snapshot_facts_source_taken
            .load(Ordering::Acquire)
        {
            return Err(
                "Package Binder publication is blocked until PackageInstaller consumes the one fresh-snapshot facts source"
                    .to_owned(),
            );
        }
        if !self
            .legacy_obb_migration_source_taken
            .load(Ordering::Acquire)
        {
            return Err(
                "Package Binder publication is blocked until Storage consumes the one legacy-OBB migration source"
                    .to_owned(),
            );
        }
        if !self
            .process_storage_facts_source_taken
            .load(Ordering::Acquire)
        {
            return Err(
                "Package Binder publication is blocked until Storage consumes the one process-storage facts source"
                    .to_owned(),
            );
        }
        if !composition.app_data_prepare_future_attached {
            return Err(
                "Package Binder publication is blocked until the boot AppData task's actual SystemServerInitThreadPool future is attached"
                    .to_owned(),
            );
        }
        if !composition.domain_verification_settings_connected {
            return Err(
                "Package Binder publication is blocked until DomainVerification attaches the Package settings scheduler exactly once"
                    .to_owned(),
            );
        }
        if !composition.domain_verification_boot_inventory_complete {
            return Err(
                "Package Binder publication is blocked until DomainVerification accepts the complete Package boot inventory and setProxy event"
                .to_owned(),
            );
        }
        if !self.package_installer_binder.is_attached()? {
            return Err(
                "Package Binder publication is blocked until PackageInstaller hands off its one real Binder"
                    .to_owned(),
            );
        }
        let staging = composition
            .service
            .as_ref()
            .and_then(|service| service.staging.as_ref())
            .ok_or_else(|| {
                "Package Binder publication is blocked: staged-APEX facade is missing".to_owned()
            })?;
        if !staging.is_attached()? {
            return Err(
                "Package Binder publication is blocked until PackageInstaller attaches its live staged-session source"
                    .to_owned(),
            );
        }
        // API 34 publishes both Package Binder endpoints from `PackageManagerService.main`,
        // before `PackageManagerService.systemReady` invokes
        // `PackageInstallerService.systemReady` and restores `install_sessions.xml`. Requiring a
        // staged-session query here would invert that lifecycle. Exact-once attachment proves
        // that the facade is wired to the real PackageInstaller owner; the facade's later Binder
        // operations perform their own fresh query and remain fail-closed until restore finishes.
        Ok(())
    }

    /// SliceManager's explicit-user PackageManagerInternal Home query consumes the same
    /// Computer result and original candidate order as the other Home queries.
    pub fn slice_home_packages(&self, user: i32) -> binder::Result<(Option<String>, Option<String>)> {
        let authority = &self.snapshot_authority;
        let computer = authority.computer_snapshots.unfiltered(authority)
            .map_err(|error| remote_error(&error))?;
        let sources = self.lock_composition().map_err(|error| remote_error(&error))?
            .package_metadata_sources.lock()
            .map_err(|_| remote_error("Package metadata source lock poisoned"))?.clone()
            .ok_or_else(|| remote_error("Package metadata sources missing before publication"))?;
        let caller = binder::ThreadState::get_calling_uid() as i32;
        let (selected, candidates) = package_binder::NativePackageManagerService::home_activities_from_computer(
            authority, &computer, &sources, caller, user, &mut |_| Ok(()))?;
        let fallback = if selected.is_none() {
            candidates.into_iter().filter(|candidate| candidate.application_flags & 1 != 0)
                .max_by_key(|candidate| candidate.priority).map(|candidate| candidate.package_name)
        } else { None };
        Ok((selected.map(|component| component.package_name().to_owned()), fallback))
    }

    /// Attaches original metadata dependencies before the package Binder can be published.
    pub fn attach_metadata_query_sources(
        &self,
        sources: PackageMetadataQuerySources,
    ) -> Result<(), String> {
        let composition = self.lock_composition()?;
        if composition.publication != PackagePublicationState::Unpublished {
            return Err("Package metadata sources must precede Binder publication".to_owned());
        }
        let mut target = composition
            .package_metadata_sources
            .lock()
            .map_err(|_| "Package metadata source lock poisoned".to_owned())?;
        if target.is_some() {
            return Err("Package metadata sources already attached".to_owned());
        }
        *target = Some(sources);
        Ok(())
    }

    /// Releases the unique owner-specific Native Framework Binder for publication as `package`.
    ///
    /// This facade contains Package identity and permission declaration queries. It is
    /// a distinct object from the mature `IPackageManagerNative` endpoint and carries no
    /// PackageInstaller forwarding method, mutation path, copied state, cache, or fallback.
    pub fn release_package_binder_for_publication(
        &self,
    ) -> Result<Strong<dyn INativePackageManager>, String> {
        self.ensure_binder_publication_ready(PackagePublicationState::Unpublished)?;
        let mut composition = self.lock_composition()?;
        if composition
            .package_metadata_sources
            .lock()
            .map_err(|_| "Package metadata source lock poisoned".to_owned())?
            .is_none()
        {
            return Err("Package metadata sources must be attached before publication".to_owned());
        }
        if let Some(failure) = &composition.failure {
            return Err(format!("Package composition is invalid: {failure}"));
        }
        if composition.publication != PackagePublicationState::Unpublished {
            return Err(format!(
                "Package `package` Binder publication is out of order: found {:?}",
                composition.publication
            ));
        }
        let binder = composition.package_binder.take().ok_or_else(|| {
            "Package `package` Binder has already been released for publication".to_owned()
        })?;
        composition.publication = PackagePublicationState::PackageBinderReleased;
        Ok(binder)
    }

    /// Releases the unique mature `IPackageManagerNative` Binder for `package_native`.
    ///
    /// API-34 publishes `package` first. Requiring the separate facade handoff before this one
    /// prevents an Integration caller from accidentally substituting or renaming
    /// `IPackageManagerNative` as the primary Package service.
    pub fn release_binder_for_publication(
        &self,
    ) -> Result<Strong<dyn IPackageManagerNative>, String> {
        self.ensure_binder_publication_ready(PackagePublicationState::PackageBinderReleased)?;
        let mut composition = self.lock_composition()?;
        if let Some(failure) = &composition.failure {
            return Err(format!("Package composition is invalid: {failure}"));
        }
        if composition.publication != PackagePublicationState::PackageBinderReleased {
            return Err(format!(
                "Package `package_native` Binder publication is out of order: found {:?}",
                composition.publication
            ));
        }
        let service = composition.service.take().ok_or_else(|| {
            "Package `package_native` Binder has already been released for publication".to_owned()
        })?;
        let binder = service.into_binder();
        composition.publication = PackagePublicationState::PackageNativeBinderReleased;
        Ok(binder)
    }

    /// Records the host's successful API-34 registration of both Package Binder endpoints.
    ///
    /// The host must call this immediately after `ServiceManager.addService` has accepted the
    /// `package` Binder released by [`Self::release_package_binder_for_publication`] and the
    /// `package_native` Binder released by [`Self::release_binder_for_publication`], in that
    /// order. Registration itself remains outside Package; this explicit acknowledgement avoids
    /// treating a Binder handoff as a successful ServiceManager publication.
    pub fn publication_complete(&self) -> Result<(), String> {
        let mut composition = self.lock_composition()?;
        if let Some(failure) = &composition.failure {
            return Err(format!("Package composition is invalid: {failure}"));
        }
        match composition.publication {
            PackagePublicationState::PackageNativeBinderReleased => {
                composition.publication = PackagePublicationState::Published;
                Ok(())
            }
            PackagePublicationState::Unpublished => Err(
                "Package publication completed before the `package` Binder was released".to_owned(),
            ),
            PackagePublicationState::PackageBinderReleased => Err(
                "Package publication completed before the `package_native` Binder was released"
                    .to_owned(),
            ),
            PackagePublicationState::Published => {
                Err("Package publication was completed more than once".to_owned())
            }
        }
    }

    /// Returns the exact recovered scan order that Package recorded from the successful boot
    /// reconciliation pass. This is a short-lived Package-owned list used only to enqueue the
    /// initial DomainVerification events; it is never retained as Domain state.
    fn domain_verification_boot_scan_package_names(&self) -> Result<Vec<String>, String> {
        let snapshot = self
            .snapshot_authority
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let scan_order = snapshot.permission_boot_scan_order.as_ref().ok_or_else(|| {
            "Package DomainVerification boot inventory has no successful scan-reconciliation order"
                .to_owned()
        })?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package DomainVerification boot inventory has no reconciled manifest authority"
                .to_owned()
        })?;
        for package_name in scan_order {
            if snapshot.settings.package(package_name).is_none()
                || snapshot.packages.package(package_name).is_none()
                || manifests.package(package_name).is_none()
            {
                return Err(format!(
                    "Package DomainVerification boot scan order contains inactive package {package_name:?}"
                ));
            }
        }
        let scan_order = scan_order.clone();
        drop(snapshot);
        for package_name in &scan_order {
            self.snapshot_authority
                .domain_verification_package_facts(package_name)
                .map_err(|error| {
                    format!(
                        "Package DomainVerification boot scan has incomplete Package facts for {package_name:?}: {error}"
                    )
                })?;
        }
        Ok(scan_order)
    }

    /// Ensures add/update events are emitted only after the matching Package state is visible to
    /// a fresh snapshot. The read guard is dropped before handing the event to DomainVerification.
    fn require_active_domain_verification_package(&self, package_name: &str) -> Result<(), String> {
        if package_name.is_empty() {
            return Err("DomainVerification cannot use an empty Package name".to_owned());
        }
        let snapshot = self
            .snapshot_authority
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for DomainVerification lifecycle".to_owned()
        })?;
        if snapshot.settings.package(package_name).is_none()
            || snapshot.packages.package(package_name).is_none()
            || manifests.package(package_name).is_none()
        {
            return Err(format!(
                "DomainVerification add/update was requested before Package atomically published {package_name:?}"
            ));
        }
        drop(snapshot);
        self.snapshot_authority
            .domain_verification_package_facts(package_name)
            .map_err(|error| {
                format!(
                    "DomainVerification add/update has incomplete Package facts for {package_name:?}: {error}"
                )
            })?;
        Ok(())
    }

    /// Clones the one retained lifecycle adapter while holding Package's composition mutex, then
    /// drops that mutex before the cross-owner queue call. The adapter itself owns the Domain
    /// queue and must not synchronously reenter Package.
    fn post_domain_verification_lifecycle_event(
        &self,
        event: PackageDomainVerificationLifecycleEvent,
    ) -> Result<(), String> {
        let adapter = {
            let composition = self.lock_composition()?;
            if let Some(failure) = &composition.failure {
                return Err(format!("Package composition is invalid: {failure}"));
            }
            if !composition.domain_verification_boot_inventory_complete {
                return Err(
                    "DomainVerification Package lifecycle event preceded accepted boot inventory"
                        .to_owned(),
                );
            }
            Arc::clone(&composition.domain_verification_lifecycle)
        };
        let enqueue_result = self
            .lock_domain_verification_lifecycle_dispatch()
            .and_then(|_dispatch| adapter.post_event(event));
        match enqueue_result {
            Ok(()) => Ok(()),
            Err(error) => {
                let mut composition = self.lock_composition()?;
                Err(Self::fail(
                    &mut composition,
                    format!("enqueue DomainVerification Package lifecycle event failed: {error}"),
                ))
            }
        }
    }

    fn lock_domain_verification_lifecycle_dispatch(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, ()>, String> {
        self.domain_verification_lifecycle_dispatch
            .lock()
            .map_err(|_| "Package DomainVerification lifecycle-dispatch lock poisoned".to_owned())
    }

    fn lock_composition(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, PackageSystemServerComposition>, String> {
        self.composition
            .lock()
            .map_err(|_| "Package unpublished-composition lock poisoned".to_owned())
    }

    fn ensure_unpublished(composition: &PackageSystemServerComposition) -> Result<(), String> {
        if let Some(failure) = &composition.failure {
            return Err(format!("Package composition is invalid: {failure}"));
        }
        if composition.service.is_none() {
            return Err(
                "Package Binder was already released; late attachment is forbidden".to_owned(),
            );
        }
        Ok(())
    }

    fn ensure_operation_handoff_available(
        composition: &PackageSystemServerComposition,
    ) -> Result<(), String> {
        if let Some(failure) = &composition.failure {
            return Err(format!("Package composition is invalid: {failure}"));
        }
        match composition.publication {
            PackagePublicationState::Unpublished | PackagePublicationState::Published => Ok(()),
            PackagePublicationState::PackageBinderReleased
            | PackagePublicationState::PackageNativeBinderReleased => Err(
                "Package operation handoff cannot be taken during Binder publication".to_owned(),
            ),
        }
    }

    fn fail(
        composition: &mut PackageSystemServerComposition,
        message: impl Into<String>,
    ) -> String {
        let message = message.into();
        composition
            .failure
            .get_or_insert_with(|| message.clone())
            .clone()
    }
}

impl Interface for PackageManagerNativeService {}

impl IPackageManagerNative for PackageManagerNativeService {
    fn r#getNamesForUids(&self, uids: &[i32]) -> binder::Result<Vec<String>> {
        let _transaction = BinderTransactionContext::capture();
        let snapshot = self.snapshot()?;
        let caller = snapshot.core_query_caller(Self::calling_uid()?)?;
        if caller.is_instant_app() {
            return Ok(vec![String::new(); uids.len()]);
        }
        uids.iter()
            .map(|uid| {
                let uid = snapshot
                    .uid_owners
                    .normalize_name_query_uid(*uid)
                    .map_err(|error| remote_error(&error.to_string()))?;
                let Ok(uid) = u32::try_from(uid) else {
                    return Ok(String::new());
                };
                let name = match snapshot.packages.name_for_uid(uid) {
                    AppIdName::Package(name) => {
                        if snapshot.including_uninstalled_visible(name, &caller)? {
                            name.to_owned()
                        } else {
                            String::new()
                        }
                    }
                    AppIdName::Shared(name) => {
                        if snapshot.uid_name_visible(uid % PER_USER_RANGE, &caller)? {
                            format!("shared:{name}")
                        } else {
                            String::new()
                        }
                    }
                    AppIdName::AmbiguousSharedUid | AppIdName::Unknown => String::new(),
                };
                Ok(name)
            })
            .collect()
    }

    fn r#getInstallerForPackage(&self, package_name: &str) -> binder::Result<String> {
        let _transaction = BinderTransactionContext::capture();
        let snapshot = self.snapshot()?;
        let caller = snapshot.core_query_caller(Self::calling_uid()?)?;
        if !snapshot.including_uninstalled_visible(package_name, &caller)? {
            return Err(remote_error(&format!("Unknown package: {package_name}")));
        }
        let package = snapshot
            .packages
            .package(package_name)
            .expect("visibility requires active package");
        if let InstallSource::Package(installer) = &package.install_source {
            if snapshot.including_uninstalled_visible(installer, &caller)? {
                return Ok(installer.clone());
            }
        }
        if snapshot
            .ordinary_metadata_package_name(package_name, Self::calling_uid()?)?
            .and_then(|name| snapshot.settings.location_flags(&name))
            .map_or(false, |flags| flags & 1 != 0)
        {
            return Ok("preload".to_owned());
        }
        Ok(String::new())
    }

    fn r#getVersionCodeForPackage(&self, package_name: &str) -> binder::Result<i64> {
        let _transaction = BinderTransactionContext::capture();
        // PackageManagerNative catches Exception around this specific query and returns zero.
        // Other metadata methods below must not inherit that error-to-zero conversion.
        let query = || -> binder::Result<i64> {
            let snapshot = self.snapshot()?;
            Ok(snapshot
                .ordinary_metadata_package_name(package_name, Self::calling_uid()?)?
                .and_then(|name| {
                    snapshot
                        .manifests
                        .as_ref()
                        .and_then(|manifests| manifests.package(&name))
                        .map(|manifest| manifest.version_code)
                })
                .unwrap_or(0))
        };
        Ok(query().unwrap_or(0))
    }

    fn r#isAudioPlaybackCaptureAllowed(
        &self,
        package_names: &[String],
    ) -> binder::Result<Vec<bool>> {
        let _transaction = BinderTransactionContext::capture();
        let snapshot = self.snapshot()?;
        let calling_uid = Self::calling_uid()?;
        let mut results = vec![false; package_names.len()];
        // AOSP queries in reverse while preserving the caller's result positions.
        for index in (0..package_names.len()).rev() {
            results[index] = snapshot
                .ordinary_metadata_package_name(&package_names[index], calling_uid)?
                .map_or(false, |name| {
                    snapshot.settings.is_audio_playback_capture_allowed(&name)
                });
        }
        Ok(results)
    }

    fn r#getLocationFlags(&self, package_name: &str) -> binder::Result<i32> {
        let _transaction = BinderTransactionContext::capture();
        let snapshot = self.snapshot()?;
        snapshot
            .ordinary_metadata_package_name(package_name, Self::calling_uid()?)?
            .and_then(|name| snapshot.settings.location_flags(&name))
            .ok_or_else(|| {
                remote_error(&format!(
                    "Couldn't get ApplicationInfo for package {package_name}"
                ))
            })
    }

    fn r#getTargetSdkVersionForPackage(&self, package_name: &str) -> binder::Result<i32> {
        let _transaction = BinderTransactionContext::capture();
        let snapshot = self.snapshot()?;
        let caller = snapshot.core_query_caller(Self::calling_uid()?)?;
        snapshot
            .including_uninstalled_visible(package_name, &caller)?
            .then(|| {
                snapshot
                    .packages
                    .package(package_name)
                    .and_then(|package| package.target_sdk_version())
            })
            .flatten()
            .ok_or_else(|| {
                remote_error(&format!(
                    "Couldn't get targetSdkVersion for package {package_name}"
                ))
            })
    }

    fn r#getModuleMetadataPackageName(&self) -> binder::Result<String> {
        let _transaction = BinderTransactionContext::capture();
        self.module_info.package_name().map_err(|message| {
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(&message))
        })
    }

    fn r#hasSha256SigningCertificate(
        &self,
        package_name: &str,
        certificate: &[u8],
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        let snapshot = self.snapshot()?;
        let caller = snapshot.core_query_caller(Self::calling_uid()?)?;
        Ok(
            snapshot.including_uninstalled_visible(package_name, &caller)?
                && snapshot
                    .settings
                    .has_sha256_signing_certificate(package_name, certificate),
        )
    }

    fn r#isPackageDebuggable(&self, package_name: &str) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        let snapshot = self.snapshot()?;
        snapshot
            .ordinary_metadata_package_name(package_name, Self::calling_uid()?)?
            .and_then(|name| {
                snapshot
                    .manifests
                    .as_ref()
                    .and_then(|manifests| manifests.package(&name))
                    .map(|manifest| manifest.debuggable)
            })
            .ok_or_else(|| {
                remote_error(&format!(
                    "Couldn't get debug flag for package {package_name}"
                ))
            })
    }

    fn r#hasSystemFeature(&self, feature_name: &str, version: i32) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        Ok(self.snapshot()?.features.has(feature_name, version))
    }

    fn r#registerStagedApexObserver(
        &self,
        observer: &Strong<dyn IStagedApexObserver>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.staging("registerStagedApexObserver")?
            .register(observer)
    }

    fn r#unregisterStagedApexObserver(
        &self,
        observer: &Strong<dyn IStagedApexObserver>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.staging("unregisterStagedApexObserver")?
            .unregister(observer)
    }

    fn r#getStagedApexModuleNames(&self) -> binder::Result<Vec<String>> {
        let _transaction = BinderTransactionContext::capture();
        self.staging("getStagedApexModuleNames")?.module_names()
    }

    fn r#getStagedApexInfo(&self, module_name: &str) -> binder::Result<Option<StagedApexInfo>> {
        let _transaction = BinderTransactionContext::capture();
        self.staging("getStagedApexInfo")?.info(module_name)
    }
}

fn remote_error(message: &str) -> Status {
    let message = CString::new(message)
        .unwrap_or_else(|_| CString::new("package error message contains NUL").unwrap());
    Status::new_exception(ExceptionCode::TRANSACTION_FAILED, Some(&message))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_package_state::apps_filter::AppsFilterConfig;
    use crate::native_package_state::manifest::PackageManifest;
    use crate::native_package_state::staging::ApexSessionQuery;
    use packagemanager_aidl::aidl::android::content::pm::IStagedApexObserver::{
        BnStagedApexObserver, IStagedApexObserver,
    };
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn first_complete_package_snapshot_has_nonzero_provider_generation() {
        let mut snapshot =
            PackageSnapshot::new(PackageRegistry::default(), FeatureRegistry::default());
        assert_eq!(snapshot.generation, 1);
        assert_eq!(snapshot.computer_pending_version(), 1);
        let old = snapshot.clone();
        assert!(Arc::ptr_eq(&snapshot.state, &old.state));
        let mut detached = old.clone();
        detached.generation = 4;
        assert!(!Arc::ptr_eq(&detached.state, &old.state));
        assert_eq!(old.generation, 1);
        snapshot.on_computer_state_changed();
        assert_eq!(snapshot.computer_pending_version(), 2);
        assert_eq!(snapshot.generation, 1);
        assert_eq!(old.computer_pending_version(), 2);
        let mut replacement =
            PackageSnapshot::new(PackageRegistry::default(), FeatureRegistry::default());
        replacement.generation = 9;
        snapshot.replace_live_state(replacement);
        assert_eq!(snapshot.generation, 9);
        assert_eq!(old.generation, 1);
        assert_eq!(snapshot.computer_pending_version(), 3);
        assert_eq!(old.computer_pending_version(), 3);
        snapshot
            .computer_pending_version
            .store(i32::MAX, std::sync::atomic::Ordering::SeqCst);
        snapshot.on_computer_state_changed();
        assert_eq!(snapshot.computer_pending_version(), i32::MIN);
    }

    #[cfg(target_os = "android")]
    #[test]
    fn legacy_obb_migration_request_requires_the_exact_storage_trigger() {
        assert!(
            PackageLegacyObbMigrationRequest::from_mounted_emulated_volume(0, 0, 28, true).is_err()
        );
        assert!(
            PackageLegacyObbMigrationRequest::from_mounted_emulated_volume(9, 10, 28, true)
                .is_err()
        );
        assert!(
            PackageLegacyObbMigrationRequest::from_mounted_emulated_volume(9, 0, 29, true).is_err()
        );
        assert!(
            PackageLegacyObbMigrationRequest::from_mounted_emulated_volume(9, 0, 28, false)
                .is_err()
        );

        let request =
            PackageLegacyObbMigrationRequest::from_mounted_emulated_volume(9, 0, 28, true).unwrap();
        assert_eq!(request.storage_vold_connection_generation(), 9);
    }

    #[cfg(target_os = "android")]
    struct RecordingNoKillInstallObserver;

    #[cfg(target_os = "android")]
    impl PackageSystemDataLoaderNoKillInstallObserver for RecordingNoKillInstallObserver {
        fn on_package_replaced_received(&self, _package_name: &str) -> Result<(), String> {
            Ok(())
        }
    }

    #[cfg(target_os = "android")]
    fn no_kill_capability(
        session_id: i32,
        user_id: i32,
        generation: u64,
        package_name: &str,
    ) -> PackageInstallNoKillObserverCapability {
        PackageInstallNoKillObserverCapability::new(
            session_id,
            user_id,
            generation,
            package_name.to_owned(),
            Arc::new(RecordingNoKillInstallObserver),
        )
        .unwrap()
    }

    #[cfg(target_os = "android")]
    #[test]
    fn system_data_loader_removal_rejects_escaping_or_root_data_paths() {
        assert!(is_internal_data_loader_removal_path(
            "/data/app/~~random/com.example/base.apk"
        ));
        assert!(is_internal_data_loader_removal_path(
            "/data/user/0/com.example"
        ));
        assert!(!is_internal_data_loader_removal_path("/data"));
        assert!(!is_internal_data_loader_removal_path(
            "/data/../system/app/base.apk"
        ));
        assert!(!is_internal_data_loader_removal_path(
            "/mnt/expand/uuid/app/base.apk"
        ));
    }

    #[test]
    fn package_mutation_monitor_is_reentrant_and_shared_with_user_construction() {
        let package_lock = PackageMutationLock::default();
        let user_lock = package_lock.clone();
        let (sender, receiver) = mpsc::channel();

        let worker = package_lock.with_lock(|| {
            // Package callbacks can re-enter the same Java monitor on their owner thread.
            package_lock.with_lock(|| {});
            let worker = std::thread::spawn(move || {
                user_lock.with_lock(|| sender.send(()).unwrap());
            });
            assert!(receiver.recv_timeout(Duration::from_millis(20)).is_err());
            worker
        });

        receiver.recv_timeout(Duration::from_secs(1)).unwrap();
        worker.join().unwrap();
    }

    #[cfg(target_os = "android")]
    #[test]
    fn post_install_no_kill_registration_keeps_only_eligible_leaf_ids() {
        let leaves = [
            PackageInstallPostInstallLeaf::new(
                41,
                0,
                Some("com.example.replace".to_owned()),
                true,
                true,
                false,
            )
            .unwrap(),
            PackageInstallPostInstallLeaf::new(
                42,
                0,
                Some("com.example.new".to_owned()),
                true,
                false,
                false,
            )
            .unwrap(),
            PackageInstallPostInstallLeaf::new(
                43,
                0,
                Some("com.example.kill".to_owned()),
                true,
                true,
                true,
            )
            .unwrap(),
            PackageInstallPostInstallLeaf::new(
                44,
                0,
                Some("com.example.failed".to_owned()),
                false,
                true,
                false,
            )
            .unwrap(),
            PackageInstallPostInstallLeaf::new(45, 0, None, false, false, false).unwrap(),
        ];
        let registrations = prepare_no_kill_install_observer_registrations(
            &leaves,
            vec![
                no_kill_capability(41, 0, 7, "com.example.replace"),
                no_kill_capability(42, 0, 7, "com.example.new"),
                no_kill_capability(43, 0, 7, "com.example.kill"),
                no_kill_capability(44, 0, 7, "com.example.failed"),
                no_kill_capability(45, 0, 7, "com.example.abandoned"),
            ],
        )
        .unwrap();

        assert_eq!(registrations.len(), 1);
        assert_eq!(registrations[0].0, "com.example.replace");
        assert_eq!(registrations[0].1.session_id, 41);
        assert_eq!(registrations[0].1.generation, 7);
    }

    #[cfg(target_os = "android")]
    #[test]
    fn post_install_no_kill_registration_rejects_eligible_identity_change() {
        let leaf = PackageInstallPostInstallLeaf::new(
            41,
            0,
            Some("com.example.replace".to_owned()),
            true,
            true,
            false,
        )
        .unwrap();
        let error = prepare_no_kill_install_observer_registrations(
            &[leaf],
            vec![no_kill_capability(41, 10, 7, "com.example.replace")],
        )
        .err()
        .expect("changed-user observer must be rejected");
        assert!(error.contains("changed user"));
    }

    struct FakeApexSource {
        queries: Arc<Mutex<Vec<ApexSessionQuery>>>,
    }

    impl ApexInfoSource for FakeApexSource {
        fn staged_apex_infos(&self, query: &ApexSessionQuery) -> Result<Vec<ApexInfo>, String> {
            self.queries.lock().unwrap().push(query.clone());
            let ids = if query.child_session_ids.is_empty() {
                vec![query.session_id]
            } else {
                query.child_session_ids.clone()
            };
            Ok(ids
                .into_iter()
                .map(|id| ApexInfo {
                    module_name: format!("module{id}"),
                    module_path: format!("/data/apex/sessions/{id}.apex"),
                    version_code: i64::from(id),
                    version_name: format!("v{id}"),
                    has_class_path_jars: id % 2 == 0,
                })
                .collect())
        }
    }

    struct FakeStagedSessionSource;

    impl PackageStagedSessionSource for FakeStagedSessionSource {
        fn ready_apex_queries(&self) -> Result<Vec<ApexSessionQuery>, String> {
            Ok(vec![
                ApexSessionQuery {
                    session_id: 239,
                    child_session_ids: vec![201, 202],
                },
                ApexSessionQuery {
                    session_id: 240,
                    child_session_ids: Vec::new(),
                },
            ])
        }
    }

    struct RecordingObserver {
        events: Arc<Mutex<Vec<Vec<String>>>>,
    }

    impl Interface for RecordingObserver {}

    impl IStagedApexObserver for RecordingObserver {
        fn r#onApexStaged(&self, event: &ApexStagedEvent) -> binder::Result<()> {
            self.events
                .lock()
                .unwrap()
                .push(event.r#stagedApexModuleNames.clone());
            Ok(())
        }
    }

    #[test]
    fn package_installer_binder_handoff_is_single_and_fails_closed_when_missing() {
        let handoff = PackageInstallerBinderHandoff::new();
        assert!(handoff.binder().is_err());
        assert!(!handoff.is_attached().unwrap());

        // The Package-side handoff intentionally treats the Installer Binder as opaque. A local
        // Binder makes the retention/one-shot contract testable without making this crate depend
        // on PackageInstaller's business AIDL.
        let observer = BnStagedApexObserver::new_binder(
            RecordingObserver {
                events: Arc::new(Mutex::new(Vec::new())),
            },
            BinderFeatures::default(),
        );
        let binder = observer.as_binder();
        handoff.attach(binder.clone()).unwrap();
        assert!(handoff.is_attached().unwrap());
        assert_eq!(handoff.binder().unwrap(), binder);
        assert!(handoff.attach(observer.as_binder()).is_err());
    }

    fn service() -> PackageManagerNativeService {
        let packages = PackageRegistry::parse(
            concat!(
                "com.android.system 10042 1 /data/a default:targetSdkVersion=34 none 0 9 0 @system\n",
                "com.example.installed 10043 0 /data/b default:targetSdkVersion=28 none 0 7 0 com.example.store\n",
                "com.example.store 10044 0 /data/c default:targetSdkVersion=34 none 0 3 0 @system\n",
            )
            .as_bytes(),
        )
        .unwrap();
        let mut features = FeatureRegistry::default();
        features.add("android.hardware.camera", 3);
        let settings = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.android.system" codePath="/product/app/System"
                    publicFlags="1" privateFlags="134742016" userId="10042">
                    <sigs count="1" schemeVersion="3">
                        <cert index="0" key="616263"/>
                    </sigs>
                </package>
                <package name="com.example.installed" codePath="/data/app/installed/base.apk"
                    publicFlags="0" privateFlags="0" userId="10043">
                    <sigs count="1" schemeVersion="3"><cert index="0"/></sigs>
                </package>
                <package name="com.example.store" codePath="/system/app/Store"
                    publicFlags="1" privateFlags="0" userId="10044"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        PackageManagerNativeService::new(PackageSnapshot::with_settings(
            packages, settings, features,
        ))
    }

    #[test]
    fn implemented_native_queries_match_aosp_results() {
        let service = service();
        assert_eq!(
            service.r#getNamesForUids(&[10042, 1_010_043, -1]).unwrap(),
            ["com.android.system", "com.example.installed", ""]
        );
        assert_eq!(
            service
                .r#getInstallerForPackage("com.android.system")
                .unwrap(),
            "preload"
        );
        assert_eq!(
            service
                .r#getInstallerForPackage("com.example.installed")
                .unwrap(),
            "com.example.store"
        );
        assert!(service.r#getInstallerForPackage("missing").is_err());
        assert_eq!(
            service
                .r#getVersionCodeForPackage("com.android.system")
                .unwrap(),
            9
        );
        assert_eq!(service.r#getVersionCodeForPackage("missing").unwrap(), 0);
        assert_eq!(
            service
                .r#getTargetSdkVersionForPackage("com.example.installed")
                .unwrap(),
            28
        );
        assert!(service.r#isPackageDebuggable("com.android.system").unwrap());
        assert!(service
            .r#hasSystemFeature("android.hardware.camera", 3)
            .unwrap());
        assert!(!service
            .r#hasSystemFeature("android.hardware.camera", 4)
            .unwrap());
        assert_eq!(
            service
                .r#getModuleMetadataPackageName()
                .unwrap_err()
                .exception_code(),
            binder::ExceptionCode::ILLEGAL_STATE
        );
        assert_eq!(
            service
                .r#isAudioPlaybackCaptureAllowed(&[
                    "com.android.system".to_owned(),
                    "com.example.installed".to_owned(),
                    "missing".to_owned(),
                ])
                .unwrap(),
            [true, false, false]
        );
        assert_eq!(service.r#getLocationFlags("com.android.system").unwrap(), 5);
        let abc_sha256 = [
            0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
            0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
            0xf2, 0x00, 0x15, 0xad,
        ];
        assert!(service
            .r#hasSha256SigningCertificate("com.android.system", &abc_sha256)
            .unwrap());
    }

    #[test]
    fn unknown_packages_follow_method_specific_error_contracts() {
        let service = service();
        assert!(service.r#getTargetSdkVersionForPackage("missing").is_err());
        assert!(service.r#isPackageDebuggable("missing").is_err());
        assert!(service.r#getLocationFlags("missing").is_err());
        assert!(!service
            .r#hasSha256SigningCertificate("missing", &[0; 32])
            .unwrap());
    }

    #[test]
    fn incomplete_authority_paths_fail_instead_of_publishing_false_answers() {
        let service = service();
        assert!(service.r#getNamesForUids(&[20_042]).is_err());
        assert!(service.r#getStagedApexModuleNames().is_err());
        assert!(service.r#getStagedApexInfo("com.android.apex").is_err());
    }

    #[test]
    fn complete_visibility_policy_enables_application_callers_without_bypass() {
        let base = service();
        let mut snapshot = Arc::try_unwrap(base.snapshot)
            .unwrap()
            .into_inner()
            .unwrap();
        let mut manifests = PackageManifestRegistry::default();
        for (name, _) in snapshot.settings.packages() {
            let mut manifest = PackageManifest {
                package_name: name.to_owned(),
                ..PackageManifest::default()
            };
            if name == "com.android.system" {
                manifest
                    .queries_packages
                    .insert("com.example.installed".to_owned());
            }
            manifests.insert(manifest).unwrap();
        }
        let apps_filter = AppsFilterState::build(
            &snapshot.packages,
            &snapshot.settings,
            &manifests,
            AppsFilterConfig::default(),
        )
        .unwrap();
        snapshot = snapshot.with_visibility_policy(
            manifests,
            apps_filter,
            PackageVisibilityState::default(),
        );

        let caller = snapshot.core_query_caller(10_042).unwrap();
        assert!(snapshot
            .application_visible("com.android.system", &caller)
            .unwrap());
        assert!(snapshot
            .application_visible("com.example.installed", &caller)
            .unwrap());
        assert!(!snapshot
            .application_visible("com.example.store", &caller)
            .unwrap());
    }

    #[test]
    fn per_user_install_filter_differs_for_application_and_settings_queries() {
        let base = service();
        let mut snapshot = Arc::try_unwrap(base.snapshot)
            .unwrap()
            .into_inner()
            .unwrap();
        let mut states = PackageUserStates::default();
        states.insert(
            0,
            PackageUserStateRegistry::parse(
                br#"<package-restrictions>
                    <pkg name="com.example.installed" inst="false"/>
                    <pkg name="com.android.system" inst="true" hidden="true"/>
                </package-restrictions>"#
                    .as_slice(),
            )
            .unwrap(),
        );
        snapshot = snapshot.with_runtime_state(states, UidOwnerRegistry::default());

        let native_daemon = snapshot.core_query_caller(1041).unwrap();
        assert!(!snapshot
            .application_visible("com.example.installed", &native_daemon)
            .unwrap());
        assert!(!snapshot
            .including_uninstalled_visible("com.example.installed", &native_daemon)
            .unwrap());

        let root = snapshot.core_query_caller(0).unwrap();
        assert!(!snapshot
            .application_visible("com.example.installed", &root)
            .unwrap());
        assert!(snapshot
            .including_uninstalled_visible("com.example.installed", &root)
            .unwrap());
        assert!(snapshot.core_query_caller(10_042).is_err());
        // Privileged callers still pass ordinary metadata through PackageUserStateUtils;
        // MATCH_UNINSTALLED settings queries keep their separate original behavior.
        for caller in [&native_daemon, &root] {
            assert!(!snapshot
                .application_visible("com.android.system", caller)
                .unwrap());
            assert!(snapshot
                .including_uninstalled_visible("com.android.system", caller)
                .unwrap());
        }
    }

    #[test]
    fn staged_apex_queries_mapping_and_observers_match_aosp() {
        let queries = Arc::new(Mutex::new(Vec::new()));
        let authority = StagingAuthority::new(Arc::new(FakeApexSource {
            queries: queries.clone(),
        }));
        authority.attach(Arc::new(FakeStagedSessionSource)).unwrap();
        let base = service();
        let snapshot = Arc::try_unwrap(base.snapshot)
            .unwrap()
            .into_inner()
            .unwrap();
        let service = PackageManagerNativeService::with_staging(snapshot, authority.clone());

        assert_eq!(
            service.r#getStagedApexModuleNames().unwrap(),
            ["module201", "module202", "module240"]
        );
        assert_eq!(
            queries.lock().unwrap().as_slice(),
            [
                ApexSessionQuery {
                    session_id: 239,
                    child_session_ids: vec![201, 202]
                },
                ApexSessionQuery {
                    session_id: 240,
                    child_session_ids: vec![]
                },
            ]
        );
        let info = service.r#getStagedApexInfo("module202").unwrap().unwrap();
        assert_eq!(info.r#moduleName, "module202");
        assert_eq!(info.r#diskImagePath, "/data/apex/sessions/202.apex");
        assert_eq!(info.r#versionCode, 202);
        assert_eq!(info.r#versionName, "v202");
        assert!(info.r#hasClassPathJars);
        assert!(service.r#getStagedApexInfo("missing").unwrap().is_none());

        let events = Arc::new(Mutex::new(Vec::new()));
        let observer = BnStagedApexObserver::new_binder(
            RecordingObserver {
                events: events.clone(),
            },
            BinderFeatures::default(),
        );
        service.r#registerStagedApexObserver(&observer).unwrap();
        authority.notify_observers().unwrap();
        assert_eq!(
            events.lock().unwrap().as_slice(),
            [["module201", "module202", "module240"]]
        );
        service.r#unregisterStagedApexObserver(&observer).unwrap();
        authority.notify_observers().unwrap();
        assert_eq!(events.lock().unwrap().len(), 1);
    }

    #[cfg(target_os = "android")]
    #[test]
    fn live_boot_scanner_reconstructs_every_reference_setting_from_apexd_roots() {
        let active_apexes = NativeApexInfoSource.active_apex_infos().unwrap();
        assert!(!active_apexes.is_empty());
        let scanner = crate::native_package_state::scanner::BootScanner::android(&active_apexes).unwrap();
        let report = scanner.scan("/system/framework/framework-res.apk");
        let settings = PackageSettingsRegistry::load("/data/system/packages.xml").unwrap();
        let reconciliation = report.reconcile(&settings);

        assert_eq!(settings.len(), 137);
        assert!(!report.has_data_parse_failure());
        assert_eq!(report.failures().len(), 3);
        assert!(
            reconciliation.is_existing_boot_complete(&settings),
            "parsed={}, active={}, missing={:?}, new={:?}, shadowed={:?}, ignored_system_duplicates={:?}, unexpected={:?}, rejected_data={:?}, duplicate={:?}",
            report.packages().len(),
            reconciliation.active_manifests().len(),
            reconciliation.missing_settings_paths(),
            reconciliation.new_system_packages(),
            reconciliation.shadowed_system_packages(),
            reconciliation.ignored_system_duplicates(),
            reconciliation.unexpected_system_paths(),
            reconciliation.rejected_data_packages(),
            reconciliation.duplicate_active_packages()
        );
    }

    #[cfg(target_os = "android")]
    #[test]
    fn live_apex_bridge_preserves_service_exception_as_empty_result() {
        let result = NativeApexInfoSource
            .staged_apex_infos(&ApexSessionQuery {
                session_id: 2_147_000_000,
                child_session_ids: Vec::new(),
            })
            .unwrap();
        assert!(result.is_empty());
    }
}
