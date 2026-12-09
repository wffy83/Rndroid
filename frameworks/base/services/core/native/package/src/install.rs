// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package installation prepare, scan, reconciliation, and in-memory commit semantics.
//!
//! The phase boundaries follow Android 14 `InstallPackageHelper` and
//! `ReconcilePackageUtils`: untrusted staged APKs are parsed and cryptographically verified before
//! state allocation, a complete batch is reconciled against a cloned settings snapshot, and only
//! then may the caller publish the next Package-owner state.

use super::settings::CertificateBytes;
use super::abi::{
    prepare_package_abi, NativeLibraryInspector, PackageAbiEnvironment, PackageAbiProjection,
    PackageAbiRequest, PreparedPackageAbi,
};
use super::apps_filter::AppsFilterState;
use super::features::FeatureRegistry;
use super::manifest::{finalize_package_identity, PackageManifest, PackageManifestRegistry};
use super::package_list::{InstallSource, PackageRecord, PackageRegistry};
use super::resilient::WriteOutcome;
use super::scanner::volume_uuid_from_code_path;
use super::selinux_mmac::{PackageSeInfo, PackageSeInfoFacts, PackageSeInfoSource};
use super::settings::{
    PackageDomainSetIdSource, PackageDomainVerificationSettingsFragments, PackageSettingRecord,
    PackageSettingsRegistry, PendingPackageSetting, PendingSharedUserSetting,
    SharedUserSettingRecord, VersionedLibrarySetting,
};
use super::shared_libraries::{
    IncomingLibraryPackage, LibraryKey, ProviderSigning, ResolvedLibraries, SharedLibraryError,
    SharedLibraryErrorKind, SharedLibraryKind, SharedLibraryRegistry,
};
use super::signing::{verify_package_signing, ApkSignatureScheme, VerifiedPackageSigning};
use super::user_state::{PackageUserState, PackageUserStateRegistry, PackageUserStates};
use openssl::sha::Sha512;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const CURRENT_API_LEVEL: i32 = 34;
const MIN_INSTALLABLE_TARGET_SDK: i32 = 23;
const INSTANT_APP_MIN_TARGET_SDK: i32 = 26;
const FIRST_APPLICATION_UID: u32 = 10_000;

pub(crate) const CERT_CAPABILITY_INSTALLED_DATA: u32 = 1;
const CERT_CAPABILITY_SHARED_USER_ID: u32 = 2;
pub(crate) const CERT_CAPABILITY_ROLLBACK: u32 = 8;

const FLAG_SYSTEM: u32 = 1;
const FLAG_UPDATED_SYSTEM_APP: u32 = 1 << 7;
const FLAG_DEBUGGABLE: u32 = 1 << 1;
const FLAG_HAS_CODE: u32 = 1 << 2;
const FLAG_PERSISTENT: u32 = 1 << 3;
const FLAG_ALLOW_TASK_REPARENTING: u32 = 1 << 5;
const FLAG_ALLOW_CLEAR_USER_DATA: u32 = 1 << 6;
const FLAG_TEST_ONLY: u32 = 1 << 8;
const FLAG_SUPPORTS_SMALL_SCREENS: u32 = 1 << 9;
const FLAG_SUPPORTS_NORMAL_SCREENS: u32 = 1 << 10;
const FLAG_SUPPORTS_LARGE_SCREENS: u32 = 1 << 11;
const FLAG_RESIZEABLE_FOR_SCREENS: u32 = 1 << 12;
const FLAG_SUPPORTS_SCREEN_DENSITIES: u32 = 1 << 13;
const FLAG_VM_SAFE_MODE: u32 = 1 << 14;
const FLAG_ALLOW_BACKUP: u32 = 1 << 15;
const FLAG_KILL_AFTER_RESTORE: u32 = 1 << 16;
const FLAG_RESTORE_ANY_VERSION: u32 = 1 << 17;
const FLAG_EXTERNAL_STORAGE: u32 = 1 << 18;
const FLAG_SUPPORTS_XLARGE_SCREENS: u32 = 1 << 19;
const FLAG_LARGE_HEAP: u32 = 1 << 20;
const FLAG_SUPPORTS_RTL: u32 = 1 << 22;
const FLAG_IS_GAME: u32 = 1 << 25;
const FLAG_FULL_BACKUP_ONLY: u32 = 1 << 26;
const FLAG_USES_CLEARTEXT_TRAFFIC: u32 = 1 << 27;
const FLAG_EXTRACT_NATIVE_LIBS: u32 = 1 << 28;
const FLAG_HARDWARE_ACCELERATED: u32 = 1 << 29;
const FLAG_MULTIARCH: u32 = 1 << 31;
const MANAGED_PUBLIC_FLAGS: u32 = FLAG_DEBUGGABLE
    | FLAG_HAS_CODE
    | FLAG_PERSISTENT
    | FLAG_ALLOW_TASK_REPARENTING
    | FLAG_ALLOW_CLEAR_USER_DATA
    | FLAG_TEST_ONLY
    | FLAG_SUPPORTS_SMALL_SCREENS
    | FLAG_SUPPORTS_NORMAL_SCREENS
    | FLAG_SUPPORTS_LARGE_SCREENS
    | FLAG_RESIZEABLE_FOR_SCREENS
    | FLAG_SUPPORTS_SCREEN_DENSITIES
    | FLAG_VM_SAFE_MODE
    | FLAG_ALLOW_BACKUP
    | FLAG_KILL_AFTER_RESTORE
    | FLAG_RESTORE_ANY_VERSION
    | FLAG_EXTERNAL_STORAGE
    | FLAG_SUPPORTS_XLARGE_SCREENS
    | FLAG_LARGE_HEAP
    | FLAG_SUPPORTS_RTL
    | FLAG_IS_GAME
    | FLAG_FULL_BACKUP_ONLY
    | FLAG_USES_CLEARTEXT_TRAFFIC
    | FLAG_EXTRACT_NATIVE_LIBS
    | FLAG_HARDWARE_ACCELERATED
    | FLAG_MULTIARCH;
const PRIVATE_FLAG_CANT_SAVE_STATE: u32 = 1 << 1;
const PRIVATE_FLAG_HAS_DOMAIN_URLS: u32 = 1 << 4;
const PRIVATE_FLAG_DEFAULT_TO_DEVICE_PROTECTED_STORAGE: u32 = 1 << 5;
const PRIVATE_FLAG_DIRECT_BOOT_AWARE: u32 = 1 << 6;
const PRIVATE_FLAG_PARTIALLY_DIRECT_BOOT_AWARE: u32 = 1 << 8;
const PRIVATE_FLAG_ACTIVITIES_RESIZE_MODE_RESIZEABLE: u32 = 1 << 10;
const PRIVATE_FLAG_ACTIVITIES_RESIZE_MODE_UNRESIZEABLE: u32 = 1 << 11;
const PRIVATE_FLAG_ACTIVITIES_RESIZE_MODE_RESIZEABLE_VIA_SDK_VERSION: u32 = 1 << 12;
const PRIVATE_FLAG_BACKUP_IN_FOREGROUND: u32 = 1 << 13;
const PRIVATE_FLAG_STATIC_SHARED_LIBRARY: u32 = 1 << 14;
const PRIVATE_FLAG_ISOLATED_SPLIT_LOADING: u32 = 1 << 15;
const PRIVATE_FLAG_PRODUCT: u32 = 1 << 19;
const PRIVATE_FLAG_USES_NON_SDK_API: u32 = 1 << 22;
const PRIVATE_FLAG_PROFILEABLE_BY_SHELL: u32 = 1 << 23;
const PRIVATE_FLAG_HAS_FRAGILE_USER_DATA: u32 = 1 << 24;
const PRIVATE_FLAG_USE_EMBEDDED_DEX: u32 = 1 << 25;
const PRIVATE_FLAG_ALLOW_CLEAR_USER_DATA_ON_FAILED_RESTORE: u32 = 1 << 26;
const PRIVATE_FLAG_ALLOW_AUDIO_PLAYBACK_CAPTURE: u32 = 1 << 27;
const PRIVATE_FLAG_IS_RESOURCE_OVERLAY: u32 = 1 << 28;
const PRIVATE_FLAG_REQUEST_LEGACY_EXTERNAL_STORAGE: u32 = 1 << 29;
const PRIVATE_FLAG_ALLOW_NATIVE_HEAP_POINTER_TAGGING: u32 = 1 << 31;
const MANAGED_PRIVATE_FLAGS: u32 = PRIVATE_FLAG_CANT_SAVE_STATE
    | PRIVATE_FLAG_HAS_DOMAIN_URLS
    | PRIVATE_FLAG_DEFAULT_TO_DEVICE_PROTECTED_STORAGE
    | PRIVATE_FLAG_DIRECT_BOOT_AWARE
    | PRIVATE_FLAG_PARTIALLY_DIRECT_BOOT_AWARE
    | PRIVATE_FLAG_ACTIVITIES_RESIZE_MODE_RESIZEABLE
    | PRIVATE_FLAG_ACTIVITIES_RESIZE_MODE_UNRESIZEABLE
    | PRIVATE_FLAG_ACTIVITIES_RESIZE_MODE_RESIZEABLE_VIA_SDK_VERSION
    | PRIVATE_FLAG_BACKUP_IN_FOREGROUND
    | PRIVATE_FLAG_STATIC_SHARED_LIBRARY
    | PRIVATE_FLAG_ISOLATED_SPLIT_LOADING
    | PRIVATE_FLAG_USES_NON_SDK_API
    | PRIVATE_FLAG_PROFILEABLE_BY_SHELL
    | PRIVATE_FLAG_HAS_FRAGILE_USER_DATA
    | PRIVATE_FLAG_USE_EMBEDDED_DEX
    | PRIVATE_FLAG_ALLOW_CLEAR_USER_DATA_ON_FAILED_RESTORE
    | PRIVATE_FLAG_ALLOW_AUDIO_PLAYBACK_CAPTURE
    | PRIVATE_FLAG_IS_RESOURCE_OVERLAY
    | PRIVATE_FLAG_REQUEST_LEGACY_EXTERNAL_STORAGE
    | PRIVATE_FLAG_ALLOW_NATIVE_HEAP_POINTER_TAGGING;

/// Returns API-34 `ApplicationInfo.allowsNativeHeapPointerTagging()` from persisted private flags.
pub fn allows_native_heap_pointer_tagging(private_flags: u32) -> bool {
    private_flags & PRIVATE_FLAG_ALLOW_NATIVE_HEAP_POINTER_TAGGING != 0
}

/// Caller-controlled PackageManager install decisions after permission checks have authorized
/// their use.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InstallFlags {
    /// Permit replacement when a package of the same name is already installed.
    pub replace_existing: bool,
    /// Permit an APK whose manifest declares `testOnly`.
    pub allow_test: bool,
    /// Install as an instant application for the selected user.
    pub instant_app: bool,
    /// Convert an existing instant application to a full application.
    pub full_app: bool,
    /// PackageInstaller authorized this package as a virtual preload.
    pub virtual_preload: bool,
    /// The request belongs to a staged install and may replace a persistent package.
    pub staged: bool,
    /// The request is a rollback to content previously installed on this device.
    pub rollback: bool,
    /// Explicitly request a version downgrade.
    pub request_downgrade: bool,
    /// System-server authorization to downgrade a non-debuggable package on a user build.
    pub allow_downgrade: bool,
    /// Authorized bypass for the platform minimum target-SDK block.
    pub bypass_low_target_sdk: bool,
    /// The requested install volume is external storage.
    pub external_storage: bool,
    /// Request originated from ADB, which alone may replace an existing static-library version.
    pub from_adb: bool,
}

/// One staged package install request after caller identity and flags have been authorized.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstallRequest {
    /// Session-owned APK or cluster path. The Package owner does not follow an arbitrary final
    /// path supplied by the caller.
    pub stage_code_path: PathBuf,
    /// Exact nullable `PackageInstaller.SessionParams.volumeUuid`. `None` is AOSP's internal
    /// private-volume value; a present value must match the Package-owned final data-app root.
    pub volume_uuid: Option<String>,
    /// Android user receiving the installation state.
    pub user_id: u32,
    /// Explicit installer package, when PackageInstaller recorded one.
    pub installer_package: Option<String>,
    /// Package that initiated this install, when present.
    pub initiating_package: Option<String>,
    /// Package authorized to own future updates, when present.
    pub update_owner_package: Option<String>,
    /// Optional exact currently-installed version precondition.
    pub required_installed_version_code: Option<i64>,
    /// Authorized install behavior switches.
    pub flags: InstallFlags,
}

/// Stable failure category corresponding to Android PackageManager install outcomes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallErrorKind {
    /// APK path, manifest, or signing content is invalid.
    InvalidPackage,
    /// Target SDK is below the platform install floor.
    DeprecatedSdk,
    /// Minimum SDK is newer than this Android 14 platform.
    OlderSdk,
    /// A test-only package was installed without authorization.
    TestOnly,
    /// Instant/static-library or other session constraints are invalid.
    InvalidSession,
    /// The package already exists and replacement was not requested.
    AlreadyExists,
    /// Update would cross from the runtime-permission model back to the legacy model.
    PermissionModelDowngrade,
    /// A non-staged request attempted to replace a persistent package.
    PersistentPackage,
    /// New version is older and downgrade authorization is insufficient.
    VersionDowngrade,
    /// Required installed-version precondition was not met.
    WrongInstalledVersion,
    /// Existing package signing identity is incompatible.
    UpdateIncompatible,
    /// Shared-UID signing identity or lineage is incompatible.
    SharedUserIncompatible,
    /// No application appId remains available.
    AppIdExhausted,
    /// A multi-package request contains the same package more than once.
    DuplicatePackage,
    /// One required built-in, dynamic, static, SDK, or native shared library is unavailable.
    MissingSharedLibrary,
    /// A static/SDK dependency declares malformed certificate-digest hexadecimal.
    BadSharedLibraryCertificate,
    /// Persisted Package state is internally inconsistent.
    InvalidState,
    /// Local filesystem or entropy source failed.
    Io,
}

/// Install failure with a stable category and owner diagnostic.
/// - original / member / exact unchecked journal producer / final propagated error holder.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstallError {
    kind: InstallErrorKind,
    message: String,
    original: Option<native_handler_runtime::CallbackFailure>,
    durable: bool,
}

impl InstallError {
    /// Failure category suitable for mapping to the PackageManager result code.
    pub fn kind(&self) -> InstallErrorKind {
        self.kind
    }
    /// Same uncaught packages.list producer, before install-result mapping.
    pub fn original_failure(&self) -> Option<&native_handler_runtime::CallbackFailure> {
        self.original.as_ref()
    }
    /// packages.xml and its preceding file/ABI effects already became authoritative.
    pub fn is_durable_commit(&self) -> bool { self.durable }
    /// Existing owner precondition, before any durable filesystem prefix.
    pub fn precondition(message: impl Into<String>) -> Self {
        failure(InstallErrorKind::InvalidState, message)
    }
    fn journal(error: std::io::Error) -> Self {
        Self { kind: InstallErrorKind::Io, message: "packages.list failed".to_owned(),
            original: Some(super::package_list::journal_callback_failure(error)), durable: true }
    }
}

impl fmt::Display for InstallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "package install {:?}: {}",
            self.kind, self.message
        )
    }
}

impl std::error::Error for InstallError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.original.as_ref().map(|error| error as &(dyn std::error::Error + 'static))
    }
}

/// Package facts that passed the prepare phase and are safe to reconcile against owner state.
#[derive(Clone, Debug)]
pub struct PreparedInstall {
    request: InstallRequest,
    manifest: Arc<PackageManifest>,
    signing: SigningState,
    effective_shared_user: Option<String>,
    preloaded_system_manifest: Option<PackageManifest>,
    replacing: bool,
}

/// Active and disabled-system manifests reconstructed from one coherent Package boot snapshot.
#[derive(Clone, Copy, Debug)]
pub struct InstalledManifestSnapshot<'a> {
    active: &'a PackageManifestRegistry,
    disabled_system: &'a PackageManifestRegistry,
}

impl<'a> InstalledManifestSnapshot<'a> {
    /// Binds the active settings manifests to the exact preloaded manifests hidden by updates.
    pub fn new(
        active: &'a PackageManifestRegistry,
        disabled_system: &'a PackageManifestRegistry,
    ) -> Self {
        Self {
            active,
            disabled_system,
        }
    }
}

impl PreparedInstall {
    /// Validated manifest package name.
    pub fn package_name(&self) -> &str {
        &self.manifest.package_name
    }

    /// Whether this request replaces existing global package state.
    pub fn is_replacing(&self) -> bool {
        self.replacing
    }

    /// Shared-user name effective for this install after API-34 migration rules.
    pub fn shared_user_name(&self) -> Option<&str> {
        self.effective_shared_user.as_deref()
    }

    /// Fully parsed base/split manifest facts.
    pub fn manifest(&self) -> &PackageManifest {
        &self.manifest
    }
}

/// One batch member after appId, signing state, and final code path have reconciled.
#[derive(Clone, Debug)]
pub struct ReconciledInstall {
    prepared: PreparedInstall,
    package_setting: PendingPackageSetting,
    shared_user_setting: Option<PendingSharedUserSetting>,
    final_code_path: PathBuf,
    old_code_path: Option<PathBuf>,
    resolved_libraries: ResolvedLibraries,
}

/// One atomic multi-package reconciliation result and its next shared-library snapshot.
#[derive(Clone, Debug)]
pub struct ReconciledInstallBatch {
    installs: Vec<ReconciledInstall>,
    shared_libraries: SharedLibraryRegistry,
    libraries: BTreeMap<String, (Vec<LibraryKey>, Vec<PathBuf>)>,
}

impl ReconciledInstallBatch {
    /// Reconciled packages in request order.
    pub fn installs(&self) -> &[ReconciledInstall] {
        &self.installs
    }

    /// Provider/dependency snapshot that must publish with the package settings transaction.
    pub fn shared_libraries(&self) -> &SharedLibraryRegistry {
        &self.shared_libraries
    }
}

impl Deref for ReconciledInstallBatch {
    type Target = [ReconciledInstall];

    fn deref(&self) -> &Self::Target {
        &self.installs
    }
}

/// Permission/AppData/SELinux-derived fields required by the native `packages.list` contract for
/// one reconciled package.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstallRuntimeInfo {
    /// Package name to bind these facts to.
    pub package_name: String,
    /// User-zero credential- or device-protected data directory.
    pub data_dir: String,
    /// Final SELinux `seinfo`, including target SDK.
    pub seinfo: String,
    /// Supplementary GIDs derived across active Android users by the Permission owner.
    pub gids: Vec<u32>,
}

/// Permission-owned portion of one candidate `packages.list` row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstallPermissionRuntimeInfo {
    /// Package name bound to these Permission facts.
    pub package_name: String,
    /// Package-authoritative application ID checked against reconciliation.
    pub app_id: u32,
    /// Supplementary GIDs derived across active Android users.
    pub gids: Vec<u32>,
}

/// Complete unpublished Package-owned generation after scan/reconcile and before ABI,
/// Permission, Domain, persistence, or live publication.
#[derive(Clone, Debug)]
pub struct ReconciledPackageWorkingState {
    settings: PackageSettingsRegistry,
    user_state: PackageUserStateRegistry,
    shared_libraries: SharedLibraryRegistry,
    manifests: PackageManifestRegistry,
}

impl ReconciledPackageWorkingState {
    /// Returns the unpublished global Package Settings registry.
    pub fn settings(&self) -> &PackageSettingsRegistry {
        &self.settings
    }

    /// Returns the unpublished per-user package state.
    pub fn user_state(&self) -> &PackageUserStateRegistry {
        &self.user_state
    }

    /// Returns the unpublished shared-library provider graph.
    pub fn shared_libraries(&self) -> &SharedLibraryRegistry {
        &self.shared_libraries
    }

    /// Returns parsed manifests for the unpublished generation.
    pub fn manifests(&self) -> &PackageManifestRegistry {
        &self.manifests
    }
}

/// Constructs the Package portion of an install transaction entirely on cloned registries.
pub fn prepare_reconciled_working_state(
    batch: &ReconciledInstallBatch,
    settings: &PackageSettingsRegistry,
    user_state: &PackageUserStateRegistry,
    shared_libraries: &SharedLibraryRegistry,
    manifests: &PackageManifestRegistry,
) -> Result<ReconciledPackageWorkingState, InstallError> {
    let mut working = ReconciledPackageWorkingState {
        settings: settings.clone(),
        user_state: user_state.clone(),
        shared_libraries: shared_libraries.clone(),
        manifests: manifests.clone(),
    };
    commit_reconciled_state(
        batch,
        &mut working.settings,
        &mut working.user_state,
        &mut working.shared_libraries,
    )?;
    for install in &batch.installs {
        working
            .manifests
            .upsert_reconciled(install.prepared.manifest.clone())
            .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;
    }
    Ok(working)
}

/// Session-owned ABI switches which cannot be inferred from the parsed manifest.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstallAbiInput {
    /// Package name binding this session input to a reconciled member.
    pub package_name: String,
    /// Authorized request to prefer a 32-bit primary ABI.
    pub prefer_32_bit_abi: bool,
    /// Whether this session is backed by IncrementalService.
    pub is_incremental: bool,
    /// Authorized and normalized installer ABI override.
    pub cpu_abi_override: Option<String>,
}

/// Prepares ABI projections and exact native-library actions for an unpublished reconciled batch.
///
/// The returned capabilities have not touched the filesystem. The Package executor applies them
/// only after Permission/Domain preparation succeeds, and retains their rollback guards until the
/// outer settings transaction and live snapshot publish have completed.
pub fn prepare_install_abis(
    batch: &ReconciledInstallBatch,
    working_settings: &PackageSettingsRegistry,
    inputs: &[InstallAbiInput],
    environment: &PackageAbiEnvironment,
    inspector: &dyn NativeLibraryInspector,
) -> Result<Vec<PreparedPackageAbi>, InstallError> {
    if inputs.len() != batch.installs.len() {
        return Err(failure(
            InstallErrorKind::InvalidState,
            "ABI session inputs do not cover the complete install batch",
        ));
    }
    let mut seen = BTreeSet::new();
    let mut prepared = Vec::with_capacity(batch.installs.len());
    for install in &batch.installs {
        let package_name = install.package_name();
        let input = inputs
            .iter()
            .find(|input| input.package_name == package_name)
            .ok_or_else(|| {
                failure(
                    InstallErrorKind::InvalidState,
                    format!("ABI session inputs omit {package_name:?}"),
                )
            })?;
        if !seen.insert(input.package_name.as_str()) {
            return Err(failure(
                InstallErrorKind::InvalidState,
                format!("ABI session inputs repeat {package_name:?}"),
            ));
        }
        let setting = working_settings.package(package_name).ok_or_else(|| {
            failure(
                InstallErrorKind::InvalidState,
                format!("ABI working settings omit {package_name:?}"),
            )
        })?;
        if setting.app_id() != install.app_id() {
            return Err(failure(
                InstallErrorKind::InvalidState,
                format!("ABI working setting identity disagrees for {package_name:?}"),
            ));
        }

        let scan_code_path = install.stage_code_path().to_owned();
        let mut apk_paths = Vec::with_capacity(1 + install.manifest().split_code_paths.len());
        apk_paths.push(rebase_abi_scan_path(
            &install.manifest().base_apk_path,
            install.final_code_path(),
            install.stage_code_path(),
        )?);
        for final_path in install.manifest().split_code_paths.values() {
            apk_paths.push(rebase_abi_scan_path(
                final_path,
                install.final_code_path(),
                install.stage_code_path(),
            )?);
        }
        let request = PackageAbiRequest {
            package_name: package_name.to_owned(),
            scan_code_path,
            final_code_path: install.final_code_path().to_owned(),
            final_base_apk_path: install.manifest().base_apk_path.clone(),
            apk_paths,
            multi_arch: install.manifest().multi_arch,
            prefer_32_bit_abi: input.prefer_32_bit_abi,
            extract_native_libs: install.manifest().extract_native_libs,
            debuggable: install.manifest().debuggable,
            is_library: install.manifest().static_shared_library
                || install.manifest().sdk_library_name.is_some(),
            is_system_app: setting.is_system(),
            is_updated_system_app: setting.is_updated_system_app(),
            is_incremental: input.is_incremental,
            cpu_abi_override: input.cpu_abi_override.clone(),
        };
        prepared.push(
            prepare_package_abi(request, environment, inspector)
                .map_err(|error| failure(InstallErrorKind::InvalidPackage, error.to_string()))?,
        );
    }
    Ok(prepared)
}

fn rebase_abi_scan_path(
    final_path: &Path,
    final_code_path: &Path,
    stage_code_path: &Path,
) -> Result<PathBuf, InstallError> {
    let relative = final_path.strip_prefix(final_code_path).map_err(|_| {
        failure(
            InstallErrorKind::InvalidState,
            format!(
                "reconciled APK {} escapes final code path {}",
                final_path.display(),
                final_code_path.display()
            ),
        )
    })?;
    if relative.as_os_str().is_empty() {
        Ok(stage_code_path.to_owned())
    } else {
        Ok(stage_code_path.join(relative))
    }
}

/// Builds exact `packages.list` runtime rows from the reconciled Package generation plus the
/// Permission and SELinux projections prepared for that same unpublished transaction.
pub fn build_install_runtime_info(
    batch: &ReconciledInstallBatch,
    permission: &[InstallPermissionRuntimeInfo],
    seinfo: &BTreeMap<String, PackageSeInfo>,
) -> Result<Vec<InstallRuntimeInfo>, InstallError> {
    if permission.len() != batch.installs.len() || seinfo.len() != batch.installs.len() {
        return Err(failure(
            InstallErrorKind::InvalidState,
            "Permission/SELinux runtime projections do not cover the complete install batch",
        ));
    }
    let mut seen = BTreeSet::new();
    let mut rows = Vec::with_capacity(batch.installs.len());
    for install in &batch.installs {
        let package_name = install.package_name();
        let permission = permission
            .iter()
            .find(|projection| projection.package_name == package_name)
            .ok_or_else(|| {
                failure(
                    InstallErrorKind::InvalidState,
                    format!("Permission omitted packages.list facts for {package_name:?}"),
                )
            })?;
        if !seen.insert(permission.package_name.as_str()) || permission.app_id != install.app_id() {
            return Err(failure(
                InstallErrorKind::InvalidState,
                format!("Permission packages.list identity disagrees for {package_name:?}"),
            ));
        }
        let label = seinfo.get(package_name).ok_or_else(|| {
            failure(
                InstallErrorKind::InvalidState,
                format!("SELinuxMMAC omitted packages.list facts for {package_name:?}"),
            )
        })?;
        if label.target_sdk_version() < 0 || label.value().is_empty() {
            return Err(failure(
                InstallErrorKind::InvalidState,
                format!("SELinuxMMAC returned an invalid label for {package_name:?}"),
            ));
        }
        let data_dir = if install.manifest().default_to_device_protected_storage {
            format!("/data/user_de/0/{package_name}")
        } else {
            format!("/data/user/0/{package_name}")
        };
        rows.push(InstallRuntimeInfo {
            package_name: package_name.to_owned(),
            data_dir,
            seinfo: label.value().to_owned(),
            gids: permission.gids.clone(),
        });
    }
    if seen.len() != permission.len() {
        return Err(failure(
            InstallErrorKind::InvalidState,
            "Permission supplied duplicate or foreign packages.list facts",
        ));
    }
    Ok(rows)
}

/// Resolves SELinuxMMAC labels for the exact unpublished Settings/manifest generation.
pub fn build_install_seinfo(
    batch: &ReconciledInstallBatch,
    settings: &PackageSettingsRegistry,
    manifests: &PackageManifestRegistry,
    source: &dyn PackageSeInfoSource,
) -> Result<BTreeMap<String, PackageSeInfo>, InstallError> {
    let generation = source
        .policy_generation()
        .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;
    let mut labels = BTreeMap::new();
    for install in &batch.installs {
        let package_name = install.package_name();
        let setting = settings.package(package_name).ok_or_else(|| {
            failure(
                InstallErrorKind::InvalidState,
                format!("SELinuxMMAC working settings omit {package_name:?}"),
            )
        })?;
        let mut target_sdk = install.manifest().target_sdk_version;
        let mut privileged = setting.is_privileged();
        if setting.has_shared_user() {
            for (other_name, other) in settings.packages() {
                if other.app_id() != setting.app_id() {
                    continue;
                }
                let other_manifest = batch
                    .installs
                    .iter()
                    .find(|candidate| candidate.package_name() == other_name)
                    .map(ReconciledInstall::manifest)
                    .or_else(|| manifests.package(other_name))
                    .ok_or_else(|| {
                        failure(
                            InstallErrorKind::InvalidState,
                            format!("SELinuxMMAC shared UID manifest omits {other_name:?}"),
                        )
                    })?;
                target_sdk = target_sdk.min(other_manifest.target_sdk_version);
                privileged |= other.is_privileged();
            }
        }
        let facts = PackageSeInfoFacts::new(
            package_name,
            setting.current_signing_certificates(),
            setting.past_signing_certificates(),
            None,
            privileged,
            target_sdk,
        );
        let label = source
            .get_se_info(&facts)
            .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;
        if label.generation() != generation {
            return Err(failure(
                InstallErrorKind::InvalidState,
                format!("SELinuxMMAC generation changed while labeling {package_name:?}"),
            ));
        }
        if labels.insert(package_name.to_owned(), label).is_some() {
            return Err(failure(
                InstallErrorKind::InvalidState,
                format!("SELinuxMMAC repeated {package_name:?}"),
            ));
        }
    }
    Ok(labels)
}

/// Applies the metadata half of a reconciled install to one unpublished Package generation.
///
/// This is deliberately before ABI effects and `packages.list` construction.  Permission must
/// derive its one whole-session GID projection from the candidate Settings/manifests/user state,
/// while `packages.list` cannot be materialized until that projection exists.  No filesystem,
/// Permission, Domain, or live Package state changes here.
pub fn apply_reconciled_working_metadata(
    batch: &ReconciledInstallBatch,
    settings: &mut PackageSettingsRegistry,
    user_state: &mut PackageUserStateRegistry,
    shared_libraries: &mut SharedLibraryRegistry,
    manifests: &mut PackageManifestRegistry,
) -> Result<(), InstallError> {
    let working =
        prepare_reconciled_working_state(batch, settings, user_state, shared_libraries, manifests)?;
    *settings = working.settings;
    *user_state = working.user_state;
    *shared_libraries = working.shared_libraries;
    *manifests = working.manifests;
    Ok(())
}

/// Finalizes ABI and runtime-derived state for an already-applied unpublished metadata batch.
///
/// The caller supplies the exact Permission GID and SELinux projections returned for the same
/// candidate Package generation.  It may call this only once after
/// [`apply_reconciled_working_metadata`]; a failure leaves the caller's unpublished generation
/// discardable and does not publish or durably write Package state.
pub fn apply_reconciled_working_runtime(
    batch: &ReconciledInstallBatch,
    settings: &mut PackageSettingsRegistry,
    manifests: &PackageManifestRegistry,
    package_list: &mut PackageRegistry,
    apps_filter: &AppsFilterState,
    abi: &[PackageAbiProjection],
    runtime_info: &[InstallRuntimeInfo],
) -> Result<AppsFilterState, InstallError> {
    if abi.len() != batch.installs.len() {
        return Err(failure(
            InstallErrorKind::InvalidState,
            "ABI projections do not cover the complete install batch",
        ));
    }
    let mut seen_abi = BTreeSet::new();
    for install in &batch.installs {
        let projection = abi
            .iter()
            .find(|projection| projection.settings().package_name() == install.package_name())
            .ok_or_else(|| {
                failure(
                    InstallErrorKind::InvalidState,
                    format!("ABI omitted projection for {:?}", install.package_name()),
                )
            })?;
        if !seen_abi.insert(projection.settings().package_name())
            || projection.final_code_path() != install.final_code_path()
        {
            return Err(failure(
                InstallErrorKind::InvalidState,
                format!("ABI projection disagrees for {:?}", install.package_name()),
            ));
        }
        settings
            .apply_package_abi_projection(projection.settings())
            .map_err(|error| failure(InstallErrorKind::InvalidState, error))?;
    }
    let next_package_list = build_next_package_list(&batch.installs, package_list, runtime_info)?;
    let next_apps_filter = apps_filter
        .rebuild_after_package_mutation(&next_package_list, settings, manifests, None)
        .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;
    *package_list = next_package_list;
    Ok(next_apps_filter)
}

/// Applies a complete reconciled install to cloned Package owner state without persistence or
/// live publication.
///
/// This is the compatibility composition of the metadata and runtime phases.  New Package
/// install authorities use the two phases explicitly so their one Permission batch can bridge
/// the real GID dependency without publishing an intermediate Package snapshot.
///
/// The mutable registries are grouped by [`ReconciledWorkingStateTargets`] because they are one
/// unpublished Package generation, not independent optional effects.
pub fn apply_reconciled_working_state(
    batch: &ReconciledInstallBatch,
    targets: ReconciledWorkingStateTargets<'_>,
    abi: &[PackageAbiProjection],
    runtime_info: &[InstallRuntimeInfo],
) -> Result<(), InstallError> {
    let ReconciledWorkingStateTargets {
        settings,
        user_state,
        shared_libraries,
        manifests,
        package_list,
        apps_filter,
    } = targets;
    apply_reconciled_working_metadata(batch, settings, user_state, shared_libraries, manifests)?;
    *apps_filter = apply_reconciled_working_runtime(
        batch,
        settings,
        manifests,
        package_list,
        apps_filter,
        abi,
        runtime_info,
    )?;
    Ok(())
}

/// Mutable Package registries that form one unpublished install generation.
pub struct ReconciledWorkingStateTargets<'a> {
    settings: &'a mut PackageSettingsRegistry,
    user_state: &'a mut PackageUserStateRegistry,
    shared_libraries: &'a mut SharedLibraryRegistry,
    manifests: &'a mut PackageManifestRegistry,
    package_list: &'a mut PackageRegistry,
    apps_filter: &'a mut AppsFilterState,
}

impl<'a> ReconciledWorkingStateTargets<'a> {
    /// Binds all Package-owned mutable registries from the same unpublished generation.
    pub fn new(
        settings: &'a mut PackageSettingsRegistry,
        user_state: &'a mut PackageUserStateRegistry,
        shared_libraries: &'a mut SharedLibraryRegistry,
        manifests: &'a mut PackageManifestRegistry,
        package_list: &'a mut PackageRegistry,
        apps_filter: &'a mut AppsFilterState,
    ) -> Self {
        Self {
            settings,
            user_state,
            shared_libraries,
            manifests,
            package_list,
            apps_filter,
        }
    }
}

/// Durable owner-persistence diagnostics and paths retired by a successful commit.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct InstallCommitOutcome {
    /// Old active code paths that are no longer referenced. Cleanup remains a separate precise
    /// step after dependent processes and rollback users release them.
    pub obsolete_code_paths: Vec<PathBuf>,
    /// Non-fatal failure to create the `packages.xml` reserve copy.
    pub settings_reserve_copy_error: Option<String>,
    /// Non-fatal failure to enable integrity on Package settings copies.
    pub settings_integrity_error: Option<String>,
    /// Non-fatal failure to create the per-user restrictions reserve copy.
    pub user_reserve_copy_error: Option<String>,
    /// Non-fatal failure to enable integrity on per-user restrictions copies.
    pub user_integrity_error: Option<String>,
}

impl ReconciledInstall {
    /// Package name committed by this member.
    pub fn package_name(&self) -> &str {
        self.prepared.package_name()
    }

    /// Assigned application appId, shared across Android users.
    pub fn app_id(&self) -> u32 {
        self.package_setting.app_id
    }

    /// Exact nullable `PackageSetting.volumeUuid` selected by this install-session candidate.
    pub fn volume_uuid(&self) -> Option<&str> {
        self.package_setting.volume_uuid.as_deref()
    }

    /// Package-owner-selected final directory below `/data/app`.
    pub fn final_code_path(&self) -> &Path {
        &self.final_code_path
    }

    /// Previous active code path that becomes eligible for cleanup after a successful update.
    pub fn old_code_path(&self) -> Option<&Path> {
        self.old_code_path.as_deref()
    }

    /// Session-owned path containing the scanned base/split APKs before the final rename.
    pub fn stage_code_path(&self) -> &Path {
        &self.prepared.request.stage_code_path
    }

    /// Whether this member replaces an existing Package setting.
    pub fn is_replacing(&self) -> bool {
        self.prepared.is_replacing()
    }

    /// Manifest facts to publish with the next Package snapshot.
    pub fn manifest(&self) -> &PackageManifest {
        &self.prepared.manifest
    }

    /// Direct shared libraries and transitive provider code paths selected for this package.
    pub fn resolved_libraries(&self) -> &ResolvedLibraries {
        &self.resolved_libraries
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SigningState {
    pub(crate) scheme_version: i32,
    pub(crate) current: Vec<CertificateBytes>,
    pub(crate) past: Vec<CertificateBytes>,
    pub(crate) past_flags: Vec<u32>,
}

impl SigningState {
    pub(crate) fn from_verified(verified: &VerifiedPackageSigning) -> Result<Self, InstallError> {
        let scheme = verified.schemes().first().copied().ok_or_else(|| {
            failure(
                InstallErrorKind::InvalidPackage,
                "verified package has no base APK",
            )
        })?;
        let scheme_version = match scheme {
            ApkSignatureScheme::V1 => 1,
            ApkSignatureScheme::V2 => 2,
            ApkSignatureScheme::V3 => 3,
        };
        let (past, past_flags) = verified
            .proof_of_rotation()
            .map(|lineage| {
                (
                    lineage
                        .iter()
                        .map(|signer| signer.shared_certificate_der())
                        .collect::<Vec<_>>(),
                    lineage
                        .iter()
                        .map(|signer| signer.flags())
                        .collect::<Vec<_>>(),
                )
            })
            .unwrap_or_default();
        let state = Self {
            scheme_version,
            current: verified.current_signing_certificates().to_vec(),
            past,
            past_flags,
        };
        state.validate()?;
        Ok(state)
    }

    pub(crate) fn from_package(setting: &PackageSettingRecord) -> Self {
        Self {
            scheme_version: setting.signing_scheme_version(),
            current: setting.current_signing_certificates().to_vec(),
            past: setting.past_signing_certificates().to_vec(),
            past_flags: setting.past_signing_certificate_flags().to_vec(),
        }
    }

    fn from_shared_user(setting: &SharedUserSettingRecord) -> Self {
        Self {
            scheme_version: setting.signing_scheme_version(),
            current: setting.current_signing_certificates().to_vec(),
            past: setting.past_signing_certificates().to_vec(),
            past_flags: setting.past_signing_certificate_flags().to_vec(),
        }
    }

    fn validate(&self) -> Result<(), InstallError> {
        if self.scheme_version <= 0
            || self.current.is_empty()
            || self.current.iter().any(|certificate| certificate.is_empty())
        {
            return Err(failure(
                InstallErrorKind::InvalidPackage,
                "empty or unversioned signing identity",
            ));
        }
        if self.past.len() != self.past_flags.len()
            || (!self.past.is_empty()
                && (self.current.len() != 1 || self.past.last() != self.current.first()))
        {
            return Err(failure(
                InstallErrorKind::InvalidPackage,
                "signing lineage does not terminate in the current signer",
            ));
        }
        Ok(())
    }

    fn signatures_match_exactly(&self, other: &Self) -> bool {
        self.current.len() == other.current.len()
            && self
                .current
                .iter()
                .all(|signer| other.current.contains(signer))
            && other
                .current
                .iter()
                .all(|signer| self.current.contains(signer))
    }

    fn has_certificate(&self, certificate: &[u8], capability: Option<u32>) -> bool {
        if self.current.len() != 1 {
            return false;
        }
        if self.current[0].as_slice() == certificate {
            return true;
        }
        if self.past.len() > 1 {
            for (signer, flags) in self.past[..self.past.len() - 1]
                .iter()
                .zip(&self.past_flags[..self.past_flags.len() - 1])
            {
                if signer.as_slice() == certificate
                    && capability
                        .map(|required| flags & required == required)
                        .unwrap_or(true)
                {
                    return true;
                }
            }
        }
        false
    }

    pub(crate) fn check_capability(&self, old: &Self, capability: u32) -> bool {
        if old.current.len() > 1 {
            self.signatures_match_exactly(old)
        } else {
            old.current
                .first()
                .map(|signer| self.has_certificate(signer, Some(capability)))
                .unwrap_or(false)
        }
    }

    pub(crate) fn has_ancestor_or_self(&self, old: &Self) -> bool {
        if old.current.len() > 1 {
            self.signatures_match_exactly(old)
        } else {
            old.current
                .first()
                .map(|signer| self.has_certificate(signer, None))
                .unwrap_or(false)
        }
    }

    fn has_ancestor(&self, old: &Self) -> bool {
        !self.signatures_match_exactly(old) && self.has_ancestor_or_self(old)
    }

    fn has_common_ancestor(&self, other: &Self) -> bool {
        if self.current.len() > 1 || other.current.len() > 1 {
            return self.signatures_match_exactly(other);
        }
        self.has_ancestor_or_self(other) || other.has_ancestor_or_self(self)
    }
}

/// Parses and fully verifies one staged package, then applies Android 14 prepare policy without
/// mutating Package state.
pub fn prepare_install(
    request: InstallRequest,
    settings: &PackageSettingsRegistry,
    installed_manifests: InstalledManifestSnapshot<'_>,
    user_state: &PackageUserStateRegistry,
    available_features: &FeatureRegistry,
    framework_res_apk: impl AsRef<Path>,
    platform_debuggable: bool,
) -> Result<PreparedInstall, InstallError> {
    let mut manifest = PackageManifest::scan(&request.stage_code_path, framework_res_apk)
        .map_err(|error| failure(InstallErrorKind::InvalidPackage, error.to_string()))?;
    resolve_persistent_feature(&mut manifest, available_features);
    let verified = verify_package_signing(&request.stage_code_path, CURRENT_API_LEVEL as u32)
        .map_err(|error| failure(InstallErrorKind::InvalidPackage, error.to_string()))?;
    let minimum_signing_scheme =
        if manifest.target_sdk_version >= 30 || manifest.static_shared_library {
            2
        } else {
            1
        };
    if verified
        .schemes()
        .iter()
        .any(|scheme| signature_scheme_version(*scheme) < minimum_signing_scheme)
    {
        return Err(failure(
            InstallErrorKind::InvalidPackage,
            format!(
                "one or more APKs use a signature scheme below required v{minimum_signing_scheme}"
            ),
        ));
    }
    let signing = SigningState::from_verified(&verified)?;
    prepare_install_from_facts_with_user_state(
        request,
        manifest,
        signing,
        settings,
        installed_manifests,
        user_state,
        platform_debuggable,
    )
}

fn prepare_install_from_facts_with_user_state(
    request: InstallRequest,
    mut manifest: PackageManifest,
    signing: SigningState,
    settings: &PackageSettingsRegistry,
    installed_manifests: InstalledManifestSnapshot<'_>,
    user_state: &PackageUserStateRegistry,
    platform_debuggable: bool,
) -> Result<PreparedInstall, InstallError> {
    finalize_package_identity(&mut manifest);
    signing.validate()?;
    let minimum_signing_scheme =
        if manifest.target_sdk_version >= 30 || manifest.static_shared_library {
            2
        } else {
            1
        };
    if signing.scheme_version < minimum_signing_scheme {
        return Err(failure(
            InstallErrorKind::InvalidPackage,
            format!(
                "signature scheme v{} is below required v{minimum_signing_scheme}",
                signing.scheme_version
            ),
        ));
    }
    let existing = settings.package(&manifest.package_name);
    let old_manifest = match existing {
        Some(_) => Some(
            installed_manifests
                .active
                .package(&manifest.package_name)
                .ok_or_else(|| {
                    failure(
                        InstallErrorKind::InvalidState,
                        format!(
                            "installed package {:?} has no manifest snapshot",
                            manifest.package_name
                        ),
                    )
                })?,
        ),
        None => None,
    };
    let preloaded_system_manifest = match existing {
        Some(existing) if existing.is_updated_system_app() => {
            if !existing.is_system() {
                return Err(failure(
                    InstallErrorKind::InvalidState,
                    format!(
                        "updated system package {:?} is not marked as a system package",
                        manifest.package_name
                    ),
                ));
            }
            let disabled = settings
                .disabled_system_package(&manifest.package_name)
                .ok_or_else(|| {
                    failure(
                        InstallErrorKind::InvalidState,
                        format!(
                            "updated system package {:?} has no disabled built-in setting",
                            manifest.package_name
                        ),
                    )
                })?;
            if disabled.app_id() != existing.app_id()
                || disabled.has_shared_user() != existing.has_shared_user()
            {
                return Err(failure(
                    InstallErrorKind::InvalidState,
                    format!(
                        "updated and disabled settings for {:?} disagree on appId ownership",
                        manifest.package_name
                    ),
                ));
            }
            let preloaded = installed_manifests
                .disabled_system
                .package(&manifest.package_name)
                .ok_or_else(|| {
                    failure(
                        InstallErrorKind::InvalidState,
                        format!(
                            "updated system package {:?} has no preloaded manifest snapshot",
                            manifest.package_name
                        ),
                    )
                })?;
            if preloaded.version_code != disabled.version_code() {
                return Err(failure(
                    InstallErrorKind::InvalidState,
                    format!(
                        "preloaded manifest version {} differs from disabled setting version {}",
                        preloaded.version_code,
                        disabled.version_code()
                    ),
                ));
            }
            Some(preloaded)
        }
        Some(existing) if existing.is_system() => {
            if settings
                .disabled_system_package(&manifest.package_name)
                .is_some()
            {
                return Err(failure(
                    InstallErrorKind::InvalidState,
                    format!(
                        "built-in system package {:?} unexpectedly has a disabled setting",
                        manifest.package_name
                    ),
                ));
            }
            old_manifest
        }
        Some(_) => {
            if settings
                .disabled_system_package(&manifest.package_name)
                .is_some()
            {
                return Err(failure(
                    InstallErrorKind::InvalidState,
                    format!(
                        "non-system package {:?} unexpectedly has a disabled system setting",
                        manifest.package_name
                    ),
                ));
            }
            None
        }
        None => None,
    };

    if existing.is_some() && !request.flags.replace_existing {
        return Err(failure(
            InstallErrorKind::AlreadyExists,
            format!("package {:?} is already installed", manifest.package_name),
        ));
    }
    if existing.is_some()
        && request.flags.instant_app
        && !user_state.state(&manifest.package_name).instant_app
    {
        return Err(failure(
            InstallErrorKind::InvalidSession,
            format!(
                "cannot replace full package {:?} with an instant app for user {}",
                manifest.package_name, request.user_id
            ),
        ));
    }
    if let Some(required) = request.required_installed_version_code {
        if existing.map(PackageSettingRecord::version_code) != Some(required) {
            return Err(failure(
                InstallErrorKind::WrongInstalledVersion,
                format!("required installed version {required} is not active"),
            ));
        }
    }
    if manifest.min_sdk_version > CURRENT_API_LEVEL {
        return Err(failure(
            InstallErrorKind::OlderSdk,
            format!(
                "minimum SDK {} is newer than platform SDK {CURRENT_API_LEVEL}",
                manifest.min_sdk_version
            ),
        ));
    }
    if !request.flags.bypass_low_target_sdk
        && !manifest.test_only
        && manifest.target_sdk_version < MIN_INSTALLABLE_TARGET_SDK
    {
        return Err(failure(
            InstallErrorKind::DeprecatedSdk,
            format!(
                "target SDK {} is below {}",
                manifest.target_sdk_version, MIN_INSTALLABLE_TARGET_SDK
            ),
        ));
    }
    if manifest.test_only && !request.flags.allow_test {
        return Err(failure(
            InstallErrorKind::TestOnly,
            "test-only package requires allow-test authorization",
        ));
    }

    let leaving_shared_user = manifest.shared_user_max_sdk_version != 0
        && manifest.shared_user_max_sdk_version < CURRENT_API_LEVEL;
    let ignore_leaving_shared_user = leaving_shared_user
        && existing
            .map(|setting| !setting.has_shared_user())
            .unwrap_or(true);
    let effective_shared_user = if ignore_leaving_shared_user {
        None
    } else {
        manifest.shared_user_id.clone()
    };

    if request.flags.instant_app {
        if manifest.target_sdk_version < INSTANT_APP_MIN_TARGET_SDK {
            return Err(failure(
                InstallErrorKind::InvalidSession,
                "instant app must target at least API 26",
            ));
        }
        if effective_shared_user.is_some() {
            return Err(failure(
                InstallErrorKind::InvalidSession,
                "instant app may not declare a shared user",
            ));
        }
        if signing.scheme_version < 2 {
            return Err(failure(
                InstallErrorKind::InvalidSession,
                "instant app must use APK Signature Scheme v2 or newer",
            ));
        }
    }
    validate_static_shared_library(&manifest, request.flags)?;
    if manifest.static_shared_library {
        if existing.is_some() && !request.flags.from_adb {
            return Err(failure(
                InstallErrorKind::DuplicatePackage,
                "an installed static shared-library version can only be replaced from ADB",
            ));
        }
        if installed_manifests
            .active
            .package(&manifest.manifest_package_name)
            .is_some()
        {
            return Err(failure(
                InstallErrorKind::DuplicatePackage,
                format!(
                    "static library manifest package {:?} collides with an installed package",
                    manifest.manifest_package_name
                ),
            ));
        }
    }
    if request.flags.external_storage
        && (request.flags.instant_app || manifest.static_shared_library)
    {
        return Err(failure(
            InstallErrorKind::InvalidSession,
            "instant apps and static shared libraries require internal storage",
        ));
    }

    if let (Some(existing), Some(old_manifest)) = (existing, old_manifest) {
        if old_manifest.version_code != existing.version_code() {
            return Err(failure(
                InstallErrorKind::InvalidState,
                format!(
                    "installed manifest version {} differs from settings version {}",
                    old_manifest.version_code,
                    existing.version_code()
                ),
            ));
        }
        if old_manifest.shared_user_id != manifest.shared_user_id {
            return Err(failure(
                InstallErrorKind::UpdateIncompatible,
                "update changed its sharedUserId declaration",
            ));
        }
        let old_leaving_shared_user = old_manifest.shared_user_max_sdk_version != 0
            && old_manifest.shared_user_max_sdk_version < CURRENT_API_LEVEL;
        if old_leaving_shared_user && !leaving_shared_user {
            return Err(failure(
                InstallErrorKind::UpdateIncompatible,
                "package attempted to rejoin a shared UID",
            ));
        }
        let persisted_shared = if existing.has_shared_user() {
            Some(
                settings
                    .shared_user_name(existing.app_id())
                    .ok_or_else(|| {
                        failure(
                            InstallErrorKind::InvalidState,
                            format!(
                                "package {:?} has an unresolved shared appId",
                                manifest.package_name
                            ),
                        )
                    })?,
            )
        } else {
            None
        };
        if persisted_shared != effective_shared_user.as_deref() {
            return Err(failure(
                InstallErrorKind::UpdateIncompatible,
                "update attempted to change shared-user ownership",
            ));
        }
        if old_manifest.target_sdk_version > 22 && manifest.target_sdk_version <= 22 {
            return Err(failure(
                InstallErrorKind::PermissionModelDowngrade,
                "update attempted to leave the runtime-permission model",
            ));
        }
        if existing.public_flags() & FLAG_PERSISTENT != 0 && !request.flags.staged {
            return Err(failure(
                InstallErrorKind::PersistentPackage,
                "persistent package updates must be staged",
            ));
        }
        if old_manifest.no_app_data_storage != manifest.no_app_data_storage {
            return Err(failure(
                InstallErrorKind::UpdateIncompatible,
                "update changed PROPERTY_NO_APP_DATA_STORAGE",
            ));
        }
        let downgrade_permitted = request.flags.request_downgrade
            && (platform_debuggable || old_manifest.debuggable || request.flags.allow_downgrade);
        if !downgrade_permitted {
            if let Some(diagnostic) = version_downgrade(old_manifest, &manifest) {
                return Err(failure(InstallErrorKind::VersionDowngrade, diagnostic));
            }
        } else if existing.is_system() && !platform_debuggable {
            let preloaded = preloaded_system_manifest.ok_or_else(|| {
                failure(
                    InstallErrorKind::InvalidState,
                    format!(
                        "system package {:?} has no preloaded version authority",
                        manifest.package_name
                    ),
                )
            })?;
            if !preloaded.debuggable {
                if let Some(diagnostic) = version_downgrade(preloaded, &manifest) {
                    return Err(failure(
                        InstallErrorKind::VersionDowngrade,
                        format!(
                            "system package cannot be downgraded below preloaded version: {diagnostic}"
                        ),
                    ));
                }
            }
        }
        let old_signing = SigningState::from_package(existing);
        let compatible = signing.check_capability(&old_signing, CERT_CAPABILITY_INSTALLED_DATA)
            || old_signing.check_capability(&signing, CERT_CAPABILITY_ROLLBACK)
            || (request.flags.rollback && old_signing.has_ancestor_or_self(&signing));
        if !compatible {
            return Err(failure(
                InstallErrorKind::UpdateIncompatible,
                "new package has a different signing identity",
            ));
        }
        if existing.is_system() {
            let restriction_authority = preloaded_system_manifest.unwrap_or(old_manifest);
            if let Some(expected_hash) = restriction_authority.restrict_update_hash.as_deref() {
                let actual_hash = package_content_sha512(&manifest)?;
                if actual_hash != expected_hash {
                    return Err(failure(
                        InstallErrorKind::InvalidPackage,
                        format!(
                            "new package {:?} fails the system restrict-update hash",
                            manifest.package_name
                        ),
                    ));
                }
                manifest.restrict_update_hash = Some(expected_hash.to_vec());
            }
        }
    }

    if let Some(shared_name) = effective_shared_user.as_deref() {
        if let Some(shared) = settings.shared_user(shared_name) {
            verify_shared_user_join(
                &manifest.package_name,
                &signing,
                shared,
                settings,
                existing.is_some(),
            )?;
        } else if existing.is_some() {
            return Err(failure(
                InstallErrorKind::InvalidState,
                format!("missing shared-user setting {shared_name:?}"),
            ));
        }
    }

    Ok(PreparedInstall {
        request,
        manifest: Arc::new(manifest),
        signing,
        effective_shared_user,
        preloaded_system_manifest: preloaded_system_manifest.cloned(),
        replacing: existing.is_some(),
    })
}

fn validate_static_shared_library(
    manifest: &PackageManifest,
    install_flags: InstallFlags,
) -> Result<(), InstallError> {
    if !manifest.static_shared_library {
        return Ok(());
    }
    if manifest.static_shared_library_name.is_none() {
        return Err(failure(
            InstallErrorKind::InvalidPackage,
            "static shared library has no declared library name",
        ));
    }
    if manifest.target_sdk_version < 26 {
        return Err(failure(
            InstallErrorKind::InvalidPackage,
            "static shared libraries must target API 26 or newer",
        ));
    }
    if install_flags.instant_app {
        return Err(failure(
            InstallErrorKind::InvalidSession,
            "static shared libraries cannot be instant apps",
        ));
    }
    if manifest.has_original_package {
        return Err(failure(
            InstallErrorKind::InvalidPackage,
            "static shared libraries cannot declare original-package renames",
        ));
    }
    if !manifest.library_names.is_empty() {
        return Err(failure(
            InstallErrorKind::InvalidPackage,
            "static shared libraries cannot also declare dynamic libraries",
        ));
    }
    if manifest.shared_user_id.is_some() {
        return Err(failure(
            InstallErrorKind::InvalidPackage,
            "static shared libraries cannot declare shared users",
        ));
    }
    if !manifest.components.is_empty() {
        return Err(failure(
            InstallErrorKind::InvalidPackage,
            "static shared libraries cannot declare application components",
        ));
    }
    if manifest.defines_permission_group {
        return Err(failure(
            InstallErrorKind::InvalidPackage,
            "static shared libraries cannot declare permission groups",
        ));
    }
    if manifest.declares_attribution {
        return Err(failure(
            InstallErrorKind::InvalidPackage,
            "static shared libraries cannot declare attributions",
        ));
    }
    if !manifest.defined_permissions.is_empty() {
        return Err(failure(
            InstallErrorKind::InvalidPackage,
            "static shared libraries cannot define permissions",
        ));
    }
    if !manifest.protected_broadcasts.is_empty() {
        return Err(failure(
            InstallErrorKind::InvalidPackage,
            "static shared libraries cannot define protected broadcasts",
        ));
    }
    if manifest.overlay_target.is_some() {
        return Err(failure(
            InstallErrorKind::InvalidPackage,
            "static shared libraries cannot be runtime resource overlays",
        ));
    }
    Ok(())
}

/// Reconciles a complete prepared batch against one immutable settings snapshot, allocating appIds
/// and Package-owned final code paths without modifying the filesystem.
///
/// `domain_set_ids` is the one live DomainVerification allocator for an incoming package without
/// a persisted ID. Failure leaves the caller's immutable settings snapshot untouched.
pub fn reconcile_installs(
    prepared: Vec<PreparedInstall>,
    settings: &PackageSettingsRegistry,
    shared_libraries: &SharedLibraryRegistry,
    domain_set_ids: &dyn PackageDomainSetIdSource,
    data_app_root: impl AsRef<Path>,
    now_millis: i64,
) -> Result<ReconciledInstallBatch, InstallError> {
    let mut entropy = || {
        let mut bytes = [0_u8; 16];
        File::open("/dev/urandom")
            .and_then(|mut source| source.read_exact(&mut bytes))
            .map_err(|error| failure(InstallErrorKind::Io, error.to_string()))?;
        Ok(bytes)
    };
    reconcile_installs_with_entropy_and_domain_set_ids(
        prepared,
        settings,
        shared_libraries,
        data_app_root.as_ref(),
        now_millis,
        &mut entropy,
        domain_set_ids,
    )
}

fn reconcile_installs_with_entropy_and_domain_set_ids<F>(
    mut prepared: Vec<PreparedInstall>,
    settings: &PackageSettingsRegistry,
    shared_libraries: &SharedLibraryRegistry,
    data_app_root: &Path,
    now_millis: i64,
    entropy: &mut F,
    domain_set_ids: &dyn PackageDomainSetIdSource,
) -> Result<ReconciledInstallBatch, InstallError>
where
    F: FnMut() -> Result<[u8; 16], InstallError>,
{
    let Some(batch_user_id) = prepared.first().map(|install| install.request.user_id) else {
        return Err(failure(
            InstallErrorKind::InvalidSession,
            "install batch is empty",
        ));
    };
    if prepared
        .iter()
        .any(|install| install.request.user_id != batch_user_id)
    {
        return Err(failure(
            InstallErrorKind::InvalidSession,
            "multi-package batch spans more than one Android user",
        ));
    }
    validate_batch_volume_root(&prepared, data_app_root)?;
    let mut names = BTreeSet::new();
    for install in &prepared {
        if !names.insert(install.package_name().to_owned()) {
            return Err(failure(
                InstallErrorKind::DuplicatePackage,
                format!(
                    "duplicate package {:?} in install batch",
                    install.package_name()
                ),
            ));
        }
    }

    let mut reserved_paths = BTreeSet::new();
    let mut final_code_paths = BTreeMap::new();
    for install in &mut prepared {
        let final_code_path = allocate_code_path(
            data_app_root,
            install.package_name(),
            &reserved_paths,
            entropy,
        )?;
        reserved_paths.insert(final_code_path.clone());
        rebase_manifest_code_paths(
            // An independently retained prepare result keeps its stage paths. Reconciliation
            // changes this working copy before sharing it with libraries and mPackages.
            Arc::make_mut(&mut install.manifest),
            &install.request.stage_code_path,
            &final_code_path,
        )?;
        final_code_paths.insert(install.package_name().to_owned(), final_code_path);
    }

    validate_versioned_provider_signing(&prepared, settings, shared_libraries)?;
    let incoming_libraries = prepared
        .iter()
        .map(|install| {
            let existing = settings.package(install.package_name());
            let system = existing.map_or(false, PackageSettingRecord::is_system);
            IncomingLibraryPackage {
                manifest: &install.manifest,
                signing: ProviderSigning::new(
                    install.signing.current.clone(),
                    install.signing.past.clone(),
                ),
                system,
                updated_system: system,
                preloaded: install.preloaded_system_manifest.as_ref(),
            }
        })
        .collect::<Vec<_>>();
    let library_batch = shared_libraries
        .reconcile_incoming(&incoming_libraries)
        .map_err(install_library_error)?;
    let next_shared_libraries = library_batch.registry;
    let mut library_resolutions = library_batch.package_resolutions;
    // Keep results for existing dependents as well as incoming packages. Resource queries
    // consume these PackageSetting fields after publication instead of resolving again.
    let libraries = library_resolutions.iter().map(|(name, resolution)| {
        let keys = resolution.libraries().iter().map(|lib| lib.key().clone()).collect();
        (name.clone(), (keys, resolution.code_paths().to_vec()))
    }).collect();

    let mut working = settings.clone();
    let mut reconciled = Vec::with_capacity(prepared.len());
    for install in prepared {
        let resolved_libraries = library_resolutions
            .remove(install.package_name())
            .ok_or_else(|| {
                failure(
                    InstallErrorKind::InvalidState,
                    format!(
                        "shared-library reconciliation omitted {:?}",
                        install.package_name()
                    ),
                )
            })?;
        let existing = working.package(install.package_name()).cloned();
        let final_code_path = final_code_paths
            .remove(install.package_name())
            .expect("every prepared install received a final code path");

        let (app_id, shared_user_setting) = if let Some(shared_name) =
            install.effective_shared_user.as_deref()
        {
            if let Some(shared) = working.shared_user(shared_name).cloned() {
                verify_shared_user_join(
                    install.package_name(),
                    &install.signing,
                    &shared,
                    &working,
                    existing.is_some(),
                )?;
                let merged = merge_shared_signing(
                    &SigningState::from_shared_user(&shared),
                    &install.signing,
                    &working,
                    shared.app_id(),
                );
                let pending = pending_shared_user(shared_name, shared.app_id(), &merged);
                working
                    .upsert_shared_user(pending.clone())
                    .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;
                (shared.app_id(), Some(pending))
            } else {
                let app_id = working
                    .first_available_app_id(FIRST_APPLICATION_UID)
                    .ok_or_else(|| {
                        failure(
                            InstallErrorKind::AppIdExhausted,
                            "application appId space is full",
                        )
                    })?;
                let pending = pending_shared_user(shared_name, app_id, &install.signing);
                working
                    .upsert_shared_user(pending.clone())
                    .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;
                (app_id, Some(pending))
            }
        } else if let Some(existing) = &existing {
            (existing.app_id(), None)
        } else {
            (
                working
                    .first_available_app_id(FIRST_APPLICATION_UID)
                    .ok_or_else(|| {
                        failure(
                            InstallErrorKind::AppIdExhausted,
                            "application appId space is full",
                        )
                    })?,
                None,
            )
        };

        let domain_set_id = match existing
            .as_ref()
            .and_then(PackageSettingRecord::domain_set_id)
            .filter(|value| !value.is_empty())
        {
            Some(value) => value.to_owned(),
            None => domain_set_ids.generate_new_id().map_err(|error| {
                failure(
                    InstallErrorKind::InvalidState,
                    format!("allocate DomainVerification domainSetId: {error}"),
                )
            })?,
        };
        let calculated_public =
            manifest_public_flags(&install.manifest, install.request.flags.external_storage);
        let calculated_private = manifest_private_flags(&install.manifest);
        let public_flags = existing
            .as_ref()
            .map(|setting| setting.public_flags() & !MANAGED_PUBLIC_FLAGS)
            .unwrap_or(0)
            | calculated_public;
        let public_flags = if existing
            .as_ref()
            .map_or(false, PackageSettingRecord::is_system)
        {
            public_flags | FLAG_UPDATED_SYSTEM_APP
        } else {
            public_flags
        };
        let private_flags = existing
            .as_ref()
            .map(|setting| setting.private_flags() & !MANAGED_PRIVATE_FLAGS)
            .unwrap_or(0)
            | calculated_private;
        let package_setting = PendingPackageSetting {
            name: install.package_name().to_owned(),
            code_path: final_code_path.to_string_lossy().into_owned(),
            volume_uuid: install.request.volume_uuid.clone(),
            app_id,
            shared_user_name: install.effective_shared_user.clone(),
            public_flags,
            private_flags,
            version_code: install.manifest.version_code,
            installer_package: install.request.installer_package.clone(),
            initiating_package: install.request.initiating_package.clone(),
            update_owner_package: install.request.update_owner_package.clone(),
            force_queryable_override: install.manifest.force_queryable,
            uses_sdk_libraries: install
                .manifest
                .uses_sdk_libraries
                .iter()
                .map(|dependency| {
                    VersionedLibrarySetting::new(&dependency.name, dependency.version)
                })
                .collect(),
            uses_static_libraries: install
                .manifest
                .uses_static_libraries
                .iter()
                .map(|dependency| {
                    VersionedLibrarySetting::new(&dependency.name, dependency.version)
                })
                .collect(),
            signing_scheme_version: install.signing.scheme_version,
            current_signers: install.signing.current.clone(),
            past_signers: install.signing.past.clone(),
            past_signer_flags: install.signing.past_flags.clone(),
            modified_time_millis: existing
                .as_ref()
                .map(PackageSettingRecord::modified_time_millis)
                .unwrap_or(now_millis),
            legacy_first_install_time_millis: existing
                .as_ref()
                .map(PackageSettingRecord::legacy_first_install_time_millis)
                .unwrap_or(0),
            update_time_millis: now_millis,
            domain_set_id,
        };
        if let Some(shared) = &shared_user_setting {
            working
                .upsert_shared_user(shared.clone())
                .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;
        }
        if existing.as_ref().map_or(false, |setting| {
            setting.is_system() && !setting.is_updated_system_app()
        }) && !working
            .disable_system_package(install.package_name())
            .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?
        {
            return Err(failure(
                InstallErrorKind::InvalidState,
                format!(
                    "failed to snapshot built-in package {:?}",
                    install.package_name()
                ),
            ));
        }
        working
            .upsert_package(package_setting.clone())
            .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;
        let old_code_path = existing.and_then(|setting| {
            let path = PathBuf::from(setting.code_path());
            is_strict_normal_descendant(&path, data_app_root).then_some(path)
        });
        reconciled.push(ReconciledInstall {
            prepared: install,
            package_setting,
            shared_user_setting,
            final_code_path,
            old_code_path,
            resolved_libraries,
        });
    }
    Ok(ReconciledInstallBatch {
        installs: reconciled,
        shared_libraries: next_shared_libraries,
        libraries,
    })
}

/// The Package authority receives one final `Environment.getDataAppDirectory(volumeUuid)` root
/// for an atomic install batch. Reject a mixed or mismatched volume before allocating an appId,
/// final path, or settings candidate; Package must not repair a Storage/PackageInstaller mismatch
/// by persisting an inferred internal volume.
fn validate_batch_volume_root(
    prepared: &[PreparedInstall],
    data_app_root: &Path,
) -> Result<(), InstallError> {
    let data_app_volume = volume_uuid_from_code_path(data_app_root)
        .map_err(|error| failure(InstallErrorKind::InvalidSession, error))?;
    let Some(first) = prepared.first() else {
        return Ok(());
    };
    let expected_volume = first.request.volume_uuid.as_deref();
    if matches!(expected_volume, Some("")) {
        return Err(failure(
            InstallErrorKind::InvalidSession,
            "install session has an empty private-volume UUID",
        ));
    }
    if prepared.iter().skip(1).any(|install| {
        install.request.volume_uuid.as_deref() != expected_volume
            || matches!(install.request.volume_uuid.as_deref(), Some(""))
    }) {
        return Err(failure(
            InstallErrorKind::InvalidSession,
            "multi-package install spans more than one Package volume",
        ));
    }
    if data_app_volume.as_deref() != expected_volume {
        return Err(failure(
            InstallErrorKind::InvalidSession,
            format!(
                "Package final data-app root {} selects volume {:?}, session selects {:?}",
                data_app_root.display(),
                data_app_volume,
                expected_volume
            ),
        ));
    }
    Ok(())
}

fn validate_versioned_provider_signing(
    prepared: &[PreparedInstall],
    settings: &PackageSettingsRegistry,
    shared_libraries: &SharedLibraryRegistry,
) -> Result<(), InstallError> {
    for (index, install) in prepared.iter().enumerate() {
        let Some((library_name, kind)) = versioned_provider(&install.manifest) else {
            continue;
        };
        for info in shared_libraries.versioned_family(library_name, kind) {
            let provider_package = info.package_name().ok_or_else(|| {
                failure(
                    InstallErrorKind::InvalidState,
                    format!("versioned library {library_name:?} has no provider package"),
                )
            })?;
            let provider_setting = settings.package(provider_package).ok_or_else(|| {
                failure(
                    InstallErrorKind::InvalidState,
                    format!("library provider {provider_package:?} has no package setting"),
                )
            })?;
            verify_library_family_signing(
                install,
                &SigningState::from_package(provider_setting),
                provider_package,
            )?;
        }
        for other in &prepared[..index] {
            let Some((other_name, other_kind)) = versioned_provider(&other.manifest) else {
                continue;
            };
            if library_name == other_name && kind == other_kind {
                verify_library_family_signing(install, &other.signing, other.package_name())?;
            }
        }
    }
    Ok(())
}

fn versioned_provider(manifest: &PackageManifest) -> Option<(&str, SharedLibraryKind)> {
    manifest
        .sdk_library_name
        .as_deref()
        .map(|name| (name, SharedLibraryKind::Sdk))
        .or_else(|| {
            manifest
                .static_shared_library_name
                .as_deref()
                .map(|name| (name, SharedLibraryKind::Static))
        })
}

fn verify_library_family_signing(
    incoming: &PreparedInstall,
    existing: &SigningState,
    existing_package: &str,
) -> Result<(), InstallError> {
    if incoming
        .signing
        .check_capability(existing, CERT_CAPABILITY_INSTALLED_DATA)
        || existing.check_capability(&incoming.signing, CERT_CAPABILITY_ROLLBACK)
        || (incoming.request.flags.rollback && existing.has_ancestor_or_self(&incoming.signing))
    {
        return Ok(());
    }
    Err(failure(
        InstallErrorKind::UpdateIncompatible,
        format!(
            "library provider {:?} is signed differently from family member {existing_package:?}",
            incoming.package_name()
        ),
    ))
}

fn install_library_error(error: SharedLibraryError) -> InstallError {
    let kind = match error.kind() {
        SharedLibraryErrorKind::InvalidState => InstallErrorKind::InvalidState,
        SharedLibraryErrorKind::DuplicateProvider => InstallErrorKind::DuplicatePackage,
        SharedLibraryErrorKind::MissingRequired
        | SharedLibraryErrorKind::DifferentCertificate
        | SharedLibraryErrorKind::DependencyCycle
        | SharedLibraryErrorKind::LibraryInUse => InstallErrorKind::MissingSharedLibrary,
        SharedLibraryErrorKind::BadCertificateDigest => {
            InstallErrorKind::BadSharedLibraryCertificate
        }
        SharedLibraryErrorKind::VersionOrdering => InstallErrorKind::InvalidPackage,
    };
    failure(kind, error.to_string())
}

/// Atomically publishes a reconciled batch to cloned in-memory global and per-user Package state.
/// Filesystem code-path and resilient-file commits are intentionally a later commit boundary.
pub fn commit_reconciled_state(
    batch: &ReconciledInstallBatch,
    settings: &mut PackageSettingsRegistry,
    user_state: &mut PackageUserStateRegistry,
    shared_libraries: &mut SharedLibraryRegistry,
) -> Result<(), InstallError> {
    apply_reconciled_state(batch, settings, user_state)?;
    *shared_libraries = batch.shared_libraries.clone();
    Ok(())
}

fn apply_reconciled_state(
    batch: &ReconciledInstallBatch,
    settings: &mut PackageSettingsRegistry,
    user_state: &mut PackageUserStateRegistry,
) -> Result<(), InstallError> {
    let mut next_settings = settings.clone();
    let mut next_user_state = user_state.clone();
    for install in &batch.installs {
        let existing_package = next_settings.package(install.package_name()).is_some();
        if next_settings.package(install.package_name()).is_some_and(|setting| setting.is_system()) {
            next_user_state.clear_component_presentations(install.package_name());
        }
        if let Some(shared) = &install.shared_user_setting {
            next_settings
                .upsert_shared_user(shared.clone())
                .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;
        }
        if next_settings
            .package(install.package_name())
            .map_or(false, |setting| {
                setting.is_system() && !setting.is_updated_system_app()
            })
            && !next_settings
                .disable_system_package(install.package_name())
                .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?
        {
            return Err(failure(
                InstallErrorKind::InvalidState,
                format!(
                    "failed to snapshot built-in package {:?}",
                    install.package_name()
                ),
            ));
        }
        next_settings
            .upsert_package(install.package_setting.clone())
            .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;
        // `InstallPackageHelper` preserves the timestamp for an already installed user, but
        // assigns the install time again when a previously uninstalled user's package is restored.
        let existing_user_state = next_user_state.state(install.package_name());
        let first_install_time_millis = if existing_user_state.installed
            && existing_user_state.first_install_time_millis != 0
        {
            existing_user_state.first_install_time_millis
        } else {
            install.package_setting.update_time_millis
        };
        let instant_app = if !existing_package {
            install.prepared.request.flags.instant_app
        } else if install.prepared.request.flags.instant_app {
            true
        } else if install.prepared.request.flags.full_app {
            false
        } else {
            existing_user_state.instant_app
        };
        let virtual_preload = if existing_package {
            existing_user_state.virtual_preload
        } else {
            install.prepared.request.flags.virtual_preload
        };
        next_user_state
            .set_state(
                install.package_name(),
                PackageUserState {
                    installed: true,
                    instant_app,
                    suspended: false,
                    virtual_preload,
                    first_install_time_millis,
                    ce_data_inode: 0,
                },
            )
            .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;
    }
    for (name, (keys, files)) in &batch.libraries {
        next_settings.set_package_libraries(name, keys.clone(), files.clone())
            .map_err(|error| failure(InstallErrorKind::InvalidState, error))?;
    }
    *settings = next_settings;
    *user_state = next_user_state;
    Ok(())
}

/// Mutable Package state and durable-file inputs for a reconciled filesystem commit.
pub struct ReconciledFilesystemCommitTargets<'a> {
    settings: &'a mut PackageSettingsRegistry,
    user_state: &'a mut PackageUserStateRegistry,
    shared_libraries: &'a mut SharedLibraryRegistry,
    package_list: &'a mut PackageRegistry,
    runtime_info: &'a [InstallRuntimeInfo],
    system_dir: &'a Path,
}

impl<'a> ReconciledFilesystemCommitTargets<'a> {
    /// Binds registries and derived rows from one reconciled Package generation.
    pub fn new(
        settings: &'a mut PackageSettingsRegistry,
        user_state: &'a mut PackageUserStateRegistry,
        shared_libraries: &'a mut SharedLibraryRegistry,
        package_list: &'a mut PackageRegistry,
        runtime_info: &'a [InstallRuntimeInfo],
        system_dir: &'a Path,
    ) -> Self {
        Self {
            settings,
            user_state,
            shared_libraries,
            package_list,
            runtime_info,
            system_dir,
        }
    }
}

/// Immutable, fully materialized Package state required by the final durable install commit.
pub struct PreparedFilesystemCommitInputs<'a> {
    previous_user_states: &'a PackageUserStates,
    settings: &'a PackageSettingsRegistry,
    user_states: &'a PackageUserStates,
    package_list: &'a PackageRegistry,
    system_dir: &'a Path,
}

impl<'a> PreparedFilesystemCommitInputs<'a> {
    /// Binds the before/after state needed for durable commit and rollback.
    pub fn new(
        previous_user_states: &'a PackageUserStates,
        settings: &'a PackageSettingsRegistry,
        user_states: &'a PackageUserStates,
        package_list: &'a PackageRegistry,
        system_dir: &'a Path,
    ) -> Self {
        Self {
            previous_user_states,
            settings,
            user_states,
            package_list,
            system_dir,
        }
    }
}

/// Renames verified session directories to their Package-owned final paths and durably commits
/// global settings plus every affected user's restrictions. All serialization and path validation happens
/// before the first rename; failures before the global settings commit restore moved session
/// directories and the previous per-user state.
pub fn commit_reconciled_filesystem(
    batch: &ReconciledInstallBatch,
    targets: ReconciledFilesystemCommitTargets<'_>,
) -> Result<InstallCommitOutcome, InstallError> {
    commit_reconciled_filesystem_inner(batch, targets, None)
}

/// Commits Package and DomainVerification sibling settings in one resilient `packages.xml`
/// transaction. The Domain owner must acknowledge its opaque prepared token only after this
/// function succeeds.
pub fn commit_reconciled_filesystem_with_domain_verification(
    batch: &ReconciledInstallBatch,
    targets: ReconciledFilesystemCommitTargets<'_>,
    domain_verification_fragments: &PackageDomainVerificationSettingsFragments,
) -> Result<InstallCommitOutcome, InstallError> {
    commit_reconciled_filesystem_inner(batch, targets, Some(domain_verification_fragments))
}

/// Durably commits a fully materialized unpublished Package generation.
///
/// Unlike [`commit_reconciled_filesystem_with_domain_verification`], this entry point does not
/// re-run reconciliation. ABI settings, Permission-derived `packages.list` GIDs, SELinux labels,
/// manifests and AppsFilter must already have been applied to the caller's working generation.
/// Permission documents remain owner-private and are committed by Permission only after this
/// Package transaction succeeds.
pub fn commit_prepared_install_filesystem_with_domain_verification(
    batch: &ReconciledInstallBatch,
    inputs: PreparedFilesystemCommitInputs<'_>,
    domain_verification_fragments: &PackageDomainVerificationSettingsFragments,
) -> Result<InstallCommitOutcome, InstallError> {
    let PreparedFilesystemCommitInputs {
        previous_user_states,
        settings,
        user_states,
        package_list,
        system_dir,
    } = inputs;
    let installs = batch.installs.as_slice();
    let user_id = installs
        .first()
        .map(|install| install.prepared.request.user_id)
        .ok_or_else(|| failure(InstallErrorKind::InvalidSession, "install batch is empty"))?;
    if installs
        .iter()
        .any(|install| install.prepared.request.user_id != user_id)
    {
        return Err(failure(
            InstallErrorKind::InvalidSession,
            "multi-package commit spans more than one Android user",
        ));
    }

    prevalidate_stage_moves(installs)?;
    let mut serialized_settings = Vec::new();
    settings
        .write_abx_with_domain_verification(&mut serialized_settings, domain_verification_fragments)
        .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;
    let user_ids = user_states.user_ids().collect::<Vec<_>>();
    if previous_user_states.user_ids().collect::<Vec<_>>() != user_ids {
        return Err(failure(
            InstallErrorKind::InvalidState,
            "Package install changed the known Android user set",
        ));
    }
    for user_id in &user_ids {
        let user_state = user_states.registry(*user_id).ok_or_else(|| {
            failure(
                InstallErrorKind::InvalidState,
                format!("Package install lost restrictions for user {user_id}"),
            )
        })?;
        let mut serialized_user_state = Vec::new();
        user_state
            .write_abx(&mut serialized_user_state)
            .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;
    }
    let mut serialized_package_list = Vec::new();
    package_list
        .write(&mut serialized_package_list)
        .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;

    let moved = move_stages(installs)?;
    let mut user_outcomes = Vec::with_capacity(user_ids.len());
    for user_id in &user_ids {
        let user_state = user_states
            .registry(*user_id)
            .expect("validated Package user restrictions remain present");
        match user_state.write_resilient(system_dir, *user_id) {
            Ok(outcome) => user_outcomes.push((*user_id, outcome)),
            Err(error) => {
                let mut rollback = restore_install_user_states(
                    previous_user_states,
                    system_dir,
                    user_outcomes.iter().map(|(user_id, _)| *user_id),
                );
                rollback.extend(rollback_stage_moves(&moved));
                return Err(failure(
                    InstallErrorKind::Io,
                    append_rollback(
                        format!("failed to write user {user_id} restrictions: {error}"),
                        rollback,
                    ),
                ));
            }
        }
    }
    let settings_outcome = match settings
        .write_resilient_with_domain_verification(system_dir, domain_verification_fragments)
    {
        Ok(outcome) => outcome,
        Err(error) => {
            let mut rollback = restore_install_user_states(
                previous_user_states,
                system_dir,
                user_ids.iter().copied(),
            );
            rollback.extend(rollback_stage_moves(&moved));
            return Err(failure(
                InstallErrorKind::Io,
                append_rollback(
                    format!("failed to write global package settings: {error}"),
                    rollback,
                ),
            ));
        }
    };
    package_list
        .write_journaled(system_dir)
        .map_err(InstallError::journal)?;

    let final_paths = installs
        .iter()
        .map(|install| install.final_code_path.as_path())
        .collect::<BTreeSet<_>>();
    let mut obsolete_code_paths = installs
        .iter()
        .filter_map(|install| install.old_code_path.clone())
        .filter(|path| !final_paths.contains(path.as_path()))
        .collect::<Vec<_>>();
    obsolete_code_paths.sort();
    obsolete_code_paths.dedup();
    Ok(InstallCommitOutcome {
        obsolete_code_paths,
        settings_reserve_copy_error: settings_outcome.reserve_copy_error,
        settings_integrity_error: settings_outcome.integrity_error,
        user_reserve_copy_error: collect_user_commit_warnings(
            &user_outcomes,
            true,
        ),
        user_integrity_error: collect_user_commit_warnings(
            &user_outcomes,
            false,
        ),
    })
}

fn restore_install_user_states(
    previous_user_states: &PackageUserStates,
    system_dir: &Path,
    user_ids: impl IntoIterator<Item = u32>,
) -> Vec<String> {
    let mut failures = Vec::new();
    let user_ids = user_ids.into_iter().collect::<Vec<_>>();
    for user_id in user_ids.into_iter().rev() {
        let Some(previous) = previous_user_states.registry(user_id) else {
            failures.push(format!(
                "previous Package restrictions for user {user_id} are unavailable"
            ));
            continue;
        };
        if let Err(error) = previous.write_resilient(system_dir, user_id) {
            failures.push(format!(
                "failed to restore previous user {user_id} restrictions: {error}"
            ));
        }
    }
    failures
}

fn collect_user_commit_warnings(
    outcomes: &[(u32, WriteOutcome<()>)],
    reserve_copy: bool,
) -> Option<String> {
    let warnings = outcomes
        .iter()
        .filter_map(|(user_id, outcome)| {
            let warning = if reserve_copy {
                outcome.reserve_copy_error.as_deref()
            } else {
                outcome.integrity_error.as_deref()
            };
            warning.map(|warning| format!("user {user_id}: {warning}"))
        })
        .collect::<Vec<_>>();
    (!warnings.is_empty()).then(|| warnings.join("; "))
}

fn commit_reconciled_filesystem_inner(
    batch: &ReconciledInstallBatch,
    targets: ReconciledFilesystemCommitTargets<'_>,
    domain_verification_fragments: Option<&PackageDomainVerificationSettingsFragments>,
) -> Result<InstallCommitOutcome, InstallError> {
    let ReconciledFilesystemCommitTargets {
        settings,
        user_state,
        shared_libraries,
        package_list,
        runtime_info,
        system_dir,
    } = targets;
    let installs = batch.installs.as_slice();
    let user_id = installs
        .first()
        .map(|install| install.prepared.request.user_id)
        .ok_or_else(|| failure(InstallErrorKind::InvalidSession, "install batch is empty"))?;
    if installs
        .iter()
        .any(|install| install.prepared.request.user_id != user_id)
    {
        return Err(failure(
            InstallErrorKind::InvalidSession,
            "multi-package commit spans more than one Android user",
        ));
    }

    prevalidate_stage_moves(installs)?;
    let previous_user_state = user_state.clone();
    let mut next_settings = settings.clone();
    let mut next_user_state = user_state.clone();
    apply_reconciled_state(batch, &mut next_settings, &mut next_user_state)?;
    let next_package_list = build_next_package_list(installs, package_list, runtime_info)?;

    // Force every fallible serializer path before moving session content.
    let mut serialized_settings = Vec::new();
    match domain_verification_fragments {
        Some(fragments) => {
            next_settings.write_abx_with_domain_verification(&mut serialized_settings, fragments)
        }
        None => next_settings.write_abx(&mut serialized_settings),
    }
    .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;
    let mut serialized_user_state = Vec::new();
    next_user_state
        .write_abx(&mut serialized_user_state)
        .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;
    let mut serialized_package_list = Vec::new();
    next_package_list
        .write(&mut serialized_package_list)
        .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;

    let moved = move_stages(installs)?;
    let user_outcome = match next_user_state.write_resilient(system_dir, user_id) {
        Ok(outcome) => outcome,
        Err(error) => {
            let rollback = rollback_stage_moves(&moved);
            return Err(failure(
                InstallErrorKind::Io,
                append_rollback(
                    format!("failed to write user restrictions: {error}"),
                    rollback,
                ),
            ));
        }
    };
    let settings_write = match domain_verification_fragments {
        Some(fragments) => {
            next_settings.write_resilient_with_domain_verification(system_dir, fragments)
        }
        None => next_settings.write_resilient(system_dir),
    };
    let settings_outcome = match settings_write {
        Ok(outcome) => outcome,
        Err(error) => {
            let mut rollback = Vec::new();
            if let Err(restore_error) = previous_user_state.write_resilient(system_dir, user_id) {
                rollback.push(format!(
                    "failed to restore previous user restrictions: {restore_error}"
                ));
            }
            rollback.extend(rollback_stage_moves(&moved));
            return Err(failure(
                InstallErrorKind::Io,
                append_rollback(
                    format!("failed to write global package settings: {error}"),
                    rollback,
                ),
            ));
        }
    };
    let final_paths = installs
        .iter()
        .map(|install| install.final_code_path.as_path())
        .collect::<BTreeSet<_>>();
    let mut obsolete_code_paths = installs
        .iter()
        .filter_map(|install| install.old_code_path.clone())
        .filter(|path| !final_paths.contains(path.as_path()))
        .collect::<Vec<_>>();
    obsolete_code_paths.sort();
    obsolete_code_paths.dedup();

    *settings = next_settings;
    *user_state = next_user_state;
    *shared_libraries = batch.shared_libraries.clone();
    *package_list = next_package_list;
    // packages.xml is authoritative already. Keep the matching same-owner
    // state even if the later packages.list operation throws unchecked.
    package_list.write_journaled(system_dir).map_err(InstallError::journal)?;
    Ok(InstallCommitOutcome {
        obsolete_code_paths,
        settings_reserve_copy_error: settings_outcome.reserve_copy_error,
        settings_integrity_error: settings_outcome.integrity_error,
        user_reserve_copy_error: user_outcome.reserve_copy_error,
        user_integrity_error: user_outcome.integrity_error,
    })
}

fn build_next_package_list(
    installs: &[ReconciledInstall],
    package_list: &PackageRegistry,
    runtime_info: &[InstallRuntimeInfo],
) -> Result<PackageRegistry, InstallError> {
    if runtime_info.len() != installs.len() {
        return Err(failure(
            InstallErrorKind::InvalidState,
            "runtime package-list facts do not cover the complete install batch",
        ));
    }
    let mut seen = BTreeSet::new();
    for info in runtime_info {
        if !seen.insert(info.package_name.as_str()) {
            return Err(failure(
                InstallErrorKind::InvalidState,
                format!("duplicate runtime facts for {:?}", info.package_name),
            ));
        }
    }

    let mut next = package_list.clone();
    for install in installs {
        let info = runtime_info
            .iter()
            .find(|info| info.package_name == install.package_name())
            .ok_or_else(|| {
                failure(
                    InstallErrorKind::InvalidState,
                    format!("missing runtime facts for {:?}", install.package_name()),
                )
            })?;
        let install_source = if install.package_setting.public_flags & FLAG_SYSTEM != 0 {
            InstallSource::System
        } else if install.package_setting.private_flags & PRIVATE_FLAG_PRODUCT != 0 {
            InstallSource::Product
        } else {
            install
                .prepared
                .request
                .installer_package
                .clone()
                .filter(|name| !name.is_empty())
                .map(InstallSource::Package)
                .unwrap_or(InstallSource::None)
        };
        next.upsert(PackageRecord {
            name: install.package_name().to_owned(),
            uid: install.app_id(),
            debuggable: install.prepared.manifest.debuggable,
            data_dir: info.data_dir.clone(),
            seinfo: info.seinfo.clone(),
            gids: info.gids.clone(),
            profileable_from_shell: install.prepared.manifest.profileable_from_shell,
            version_code: install.prepared.manifest.version_code,
            profileable: install.prepared.manifest.profileable,
            install_source,
        })
        .map_err(|error| failure(InstallErrorKind::InvalidState, error.to_string()))?;
        if let Some(shared_name) = install.prepared.effective_shared_user.as_deref() {
            next.set_shared_uid_name(install.app_id(), shared_name);
        }
    }
    Ok(next)
}

#[derive(Debug)]
struct MovedStage {
    original: PathBuf,
    final_path: PathBuf,
    final_parent: PathBuf,
}

fn prevalidate_stage_moves(installs: &[ReconciledInstall]) -> Result<(), InstallError> {
    let mut stages = BTreeSet::new();
    let mut destinations = BTreeSet::new();
    for install in installs {
        if !stages.insert(install.prepared.request.stage_code_path.clone()) {
            return Err(failure(
                InstallErrorKind::InvalidSession,
                "two install members use the same stage directory",
            ));
        }
        if !destinations.insert(install.final_code_path.clone()) {
            return Err(failure(
                InstallErrorKind::InvalidSession,
                "two install members use the same final code path",
            ));
        }
        let metadata = fs::symlink_metadata(&install.prepared.request.stage_code_path)
            .map_err(|error| failure(InstallErrorKind::Io, error.to_string()))?;
        if !metadata.file_type().is_dir() || metadata.file_type().is_symlink() {
            return Err(failure(
                InstallErrorKind::InvalidSession,
                format!(
                    "stage {} is not a real directory",
                    install.prepared.request.stage_code_path.display()
                ),
            ));
        }
        let final_parent = install.final_code_path.parent().ok_or_else(|| {
            failure(
                InstallErrorKind::InvalidState,
                "final code path has no parent",
            )
        })?;
        if install.final_code_path.exists() || final_parent.exists() {
            return Err(failure(
                InstallErrorKind::InvalidSession,
                format!(
                    "final Package path {} already exists",
                    install.final_code_path.display()
                ),
            ));
        }
    }
    Ok(())
}

fn move_stages(installs: &[ReconciledInstall]) -> Result<Vec<MovedStage>, InstallError> {
    let mut moved = Vec::new();
    for install in installs {
        let final_parent = install
            .final_code_path
            .parent()
            .expect("reconciled final path has a parent")
            .to_owned();
        if let Err(error) = fs::create_dir_all(&final_parent) {
            let rollback = rollback_stage_moves(&moved);
            return Err(failure(
                InstallErrorKind::Io,
                append_rollback(
                    format!("failed to create {}: {error}", final_parent.display()),
                    rollback,
                ),
            ));
        }
        if let Err(error) = fs::rename(
            &install.prepared.request.stage_code_path,
            &install.final_code_path,
        ) {
            let _ = fs::remove_dir(&final_parent);
            let rollback = rollback_stage_moves(&moved);
            return Err(failure(
                InstallErrorKind::Io,
                append_rollback(
                    format!(
                        "failed to rename {} to {}: {error}",
                        install.prepared.request.stage_code_path.display(),
                        install.final_code_path.display()
                    ),
                    rollback,
                ),
            ));
        }
        moved.push(MovedStage {
            original: install.prepared.request.stage_code_path.clone(),
            final_path: install.final_code_path.clone(),
            final_parent,
        });
        if let Err(error) = restorecon_recursive(&install.final_code_path)
            .and_then(|_| sync_move_directories(&moved[moved.len() - 1]))
        {
            let rollback = rollback_stage_moves(&moved);
            return Err(failure(
                InstallErrorKind::Io,
                append_rollback(
                    format!(
                        "failed to finalize label/durability for {}: {error}",
                        install.final_code_path.display()
                    ),
                    rollback,
                ),
            ));
        }
    }
    Ok(moved)
}

fn rollback_stage_moves(moved: &[MovedStage]) -> Vec<String> {
    let mut failures = Vec::new();
    for item in moved.iter().rev() {
        if let Err(error) = fs::rename(&item.final_path, &item.original) {
            failures.push(format!(
                "failed to roll {} back to {}: {error}",
                item.final_path.display(),
                item.original.display()
            ));
            continue;
        }
        if let Err(error) = restorecon_recursive(&item.original) {
            failures.push(format!(
                "failed to restore label on {}: {error}",
                item.original.display()
            ));
        }
        if let Err(error) = sync_move_directories(item) {
            failures.push(format!("failed to sync rollback directories: {error}"));
        }
        if let Err(error) = fs::remove_dir(&item.final_parent) {
            if error.kind() != io::ErrorKind::NotFound {
                failures.push(format!(
                    "failed to remove empty transaction directory {}: {error}",
                    item.final_parent.display()
                ));
            }
        }
    }
    failures
}

fn sync_move_directories(moved: &MovedStage) -> io::Result<()> {
    if let Some(original_parent) = moved.original.parent() {
        File::open(original_parent)?.sync_all()?;
    }
    File::open(&moved.final_parent)?.sync_all()?;
    if let Some(data_app_root) = moved.final_parent.parent() {
        File::open(data_app_root)?.sync_all()?;
    }
    Ok(())
}

fn append_rollback(mut message: String, rollback: Vec<String>) -> String {
    if !rollback.is_empty() {
        message.push_str("; rollback failures: ");
        message.push_str(&rollback.join("; "));
    }
    message
}

#[cfg(target_os = "android")]
fn restorecon_recursive(path: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    extern "C" {
        fn native_package_restorecon_recursive(path: *const std::ffi::c_char) -> i32;
    }
    let path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))?;
    // SAFETY: `path` is NUL-terminated and remains alive for this synchronous call.
    let error = unsafe { native_package_restorecon_recursive(path.as_ptr()) };
    if error == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(error))
    }
}

#[cfg(not(target_os = "android"))]
fn restorecon_recursive(_path: &Path) -> io::Result<()> {
    Ok(())
}

fn verify_shared_user_join(
    package_name: &str,
    package: &SigningState,
    shared_setting: &SharedUserSettingRecord,
    settings: &PackageSettingsRegistry,
    updating: bool,
) -> Result<(), InstallError> {
    let shared = SigningState::from_shared_user(shared_setting);
    let capability_granted = package.check_capability(&shared, CERT_CAPABILITY_SHARED_USER_ID)
        || shared.check_capability(package, CERT_CAPABILITY_SHARED_USER_ID);
    let can_join = if capability_granted && updating {
        true
    } else if !capability_granted && shared.has_ancestor(package) {
        false
    } else if !capability_granted && package.has_ancestor(&shared) {
        updating
    } else if !capability_granted {
        false
    } else {
        settings
            .packages()
            .filter(|(_, member)| member.app_id() == shared_setting.app_id())
            .all(|(_, member)| {
                let member = SigningState::from_package(member);
                !package.has_ancestor(&member)
                    || package.check_capability(&member, CERT_CAPABILITY_SHARED_USER_ID)
            })
    };
    if !can_join || !package.has_common_ancestor(&shared) {
        return Err(failure(
            InstallErrorKind::SharedUserIncompatible,
            format!(
                "package {package_name:?} cannot join shared user {:?}",
                shared_setting.name()
            ),
        ));
    }
    Ok(())
}

fn merge_shared_signing(
    shared: &SigningState,
    package: &SigningState,
    settings: &PackageSettingsRegistry,
    app_id: u32,
) -> SigningState {
    let mut merged = if package.has_ancestor_or_self(shared) {
        package.clone()
    } else {
        shared.clone()
    };
    if merged.past.is_empty() {
        return merged;
    }
    for index in 0..merged.past.len().saturating_sub(1) {
        let certificate = &merged.past[index];
        if let Some(flags) = lineage_flags(shared, certificate) {
            merged.past_flags[index] &= flags;
        }
        for (_, member) in settings
            .packages()
            .filter(|(_, member)| member.app_id() == app_id)
        {
            let member = SigningState::from_package(member);
            if let Some(flags) = lineage_flags(&member, certificate) {
                merged.past_flags[index] &= flags;
            }
        }
    }
    merged
}

fn lineage_flags(signing: &SigningState, certificate: &[u8]) -> Option<u32> {
    if signing.current.len() == 1 && signing.current[0].as_slice() == certificate {
        return Some(u32::MAX);
    }
    signing
        .past
        .iter()
        .zip(&signing.past_flags)
        .find_map(|(signer, flags)| (signer.as_slice() == certificate).then_some(*flags))
}

const fn signature_scheme_version(scheme: ApkSignatureScheme) -> i32 {
    match scheme {
        ApkSignatureScheme::V1 => 1,
        ApkSignatureScheme::V2 => 2,
        ApkSignatureScheme::V3 => 3,
    }
}

#[cfg(test)]
fn prepare_install_from_facts(
    request: InstallRequest,
    manifest: PackageManifest,
    signing: SigningState,
    settings: &PackageSettingsRegistry,
    installed_manifests: &PackageManifestRegistry,
    platform_debuggable: bool,
) -> Result<PreparedInstall, InstallError> {
    let disabled_system_manifests = PackageManifestRegistry::default();
    prepare_install_from_facts_with_user_state(
        request,
        manifest,
        signing,
        settings,
        InstalledManifestSnapshot::new(installed_manifests, &disabled_system_manifests),
        &PackageUserStateRegistry::default(),
        platform_debuggable,
    )
}

fn version_downgrade(before: &PackageManifest, after: &PackageManifest) -> Option<String> {
    if after.version_code < before.version_code {
        return Some(format!(
            "version {} is older than {}",
            after.version_code, before.version_code
        ));
    }
    if after.version_code != before.version_code {
        return None;
    }
    if after.base_revision_code < before.base_revision_code {
        return Some(format!(
            "base revision {} is older than {}",
            after.base_revision_code, before.base_revision_code
        ));
    }
    for (split_name, after_revision) in &after.split_revision_codes {
        if let Some(before_revision) = before.split_revision_codes.get(split_name) {
            if after_revision < before_revision {
                return Some(format!(
                    "split {split_name:?} revision {after_revision} is older than {before_revision}"
                ));
            }
        }
    }
    None
}

fn package_content_sha512(manifest: &PackageManifest) -> Result<Vec<u8>, InstallError> {
    if manifest.base_apk_path.as_os_str().is_empty() {
        return Err(failure(
            InstallErrorKind::InvalidPackage,
            "package has no selected base APK path",
        ));
    }
    let mut digest = Sha512::new();
    update_file_digest(&mut digest, &manifest.base_apk_path)?;
    for path in manifest.split_code_paths.values() {
        update_file_digest(&mut digest, path)?;
    }
    Ok(digest.finish().to_vec())
}

fn update_file_digest(digest: &mut Sha512, path: &Path) -> Result<(), InstallError> {
    let mut input = File::open(path).map_err(|error| {
        failure(
            InstallErrorKind::InvalidPackage,
            format!("cannot hash APK {}: {error}", path.display()),
        )
    })?;
    let mut buffer = [0_u8; 16 * 1024];
    loop {
        let count = input.read(&mut buffer).map_err(|error| {
            failure(
                InstallErrorKind::InvalidPackage,
                format!("cannot read APK {} for hashing: {error}", path.display()),
            )
        })?;
        if count == 0 {
            return Ok(());
        }
        digest.update(&buffer[..count]);
    }
}

fn pending_shared_user(
    name: &str,
    app_id: u32,
    signing: &SigningState,
) -> PendingSharedUserSetting {
    PendingSharedUserSetting {
        name: name.to_owned(),
        app_id,
        signing_scheme_version: signing.scheme_version,
        current_signers: signing.current.clone(),
        past_signers: signing.past.clone(),
        past_signer_flags: signing.past_flags.clone(),
    }
}

pub(crate) fn resolve_persistent_feature(
    manifest: &mut PackageManifest,
    available_features: &FeatureRegistry,
) {
    if manifest.persistent {
        if let Some(required_feature) = manifest.persistent_when_feature_available.as_deref() {
            manifest.persistent = available_features.has(required_feature, 0);
        }
    }
}

pub(crate) fn manifest_public_flags(manifest: &PackageManifest, external_storage: bool) -> u32 {
    let target = manifest.target_sdk_version;
    let backup_agent_enabled = manifest.allow_backup && manifest.has_backup_agent;
    flag(manifest.debuggable, FLAG_DEBUGGABLE)
        | flag(manifest.has_code, FLAG_HAS_CODE)
        | flag(manifest.persistent, FLAG_PERSISTENT)
        | flag(manifest.allow_task_reparenting, FLAG_ALLOW_TASK_REPARENTING)
        | flag(manifest.allow_clear_user_data, FLAG_ALLOW_CLEAR_USER_DATA)
        | flag(manifest.test_only, FLAG_TEST_ONLY)
        | flag(
            manifest.supports_small_screens.unwrap_or(target >= 4),
            FLAG_SUPPORTS_SMALL_SCREENS,
        )
        | flag(
            manifest.supports_normal_screens.unwrap_or(true),
            FLAG_SUPPORTS_NORMAL_SCREENS,
        )
        | flag(
            manifest.supports_large_screens.unwrap_or(target >= 4),
            FLAG_SUPPORTS_LARGE_SCREENS,
        )
        | flag(
            manifest.resizeable_for_screens.unwrap_or(target >= 4),
            FLAG_RESIZEABLE_FOR_SCREENS,
        )
        | flag(
            manifest.supports_screen_densities.unwrap_or(target >= 4),
            FLAG_SUPPORTS_SCREEN_DENSITIES,
        )
        | flag(manifest.vm_safe_mode, FLAG_VM_SAFE_MODE)
        | flag(manifest.allow_backup, FLAG_ALLOW_BACKUP)
        | flag(
            backup_agent_enabled && manifest.kill_after_restore,
            FLAG_KILL_AFTER_RESTORE,
        )
        | flag(
            backup_agent_enabled && manifest.restore_any_version,
            FLAG_RESTORE_ANY_VERSION,
        )
        | flag(external_storage, FLAG_EXTERNAL_STORAGE)
        | flag(
            manifest.supports_xlarge_screens.unwrap_or(target >= 9),
            FLAG_SUPPORTS_XLARGE_SCREENS,
        )
        | flag(manifest.large_heap, FLAG_LARGE_HEAP)
        | flag(manifest.supports_rtl, FLAG_SUPPORTS_RTL)
        | flag(manifest.game, FLAG_IS_GAME)
        | flag(
            backup_agent_enabled && manifest.full_backup_only,
            FLAG_FULL_BACKUP_ONLY,
        )
        | flag(
            manifest.uses_cleartext_traffic.unwrap_or(target < 28),
            FLAG_USES_CLEARTEXT_TRAFFIC,
        )
        | flag(manifest.extract_native_libs, FLAG_EXTRACT_NATIVE_LIBS)
        | flag(
            manifest.hardware_accelerated.unwrap_or(target >= 14),
            FLAG_HARDWARE_ACCELERATED,
        )
        | flag(manifest.multi_arch, FLAG_MULTIARCH)
}

pub(crate) fn manifest_private_flags(manifest: &PackageManifest) -> u32 {
    let target = manifest.target_sdk_version;
    let backup_agent_enabled = manifest.allow_backup && manifest.has_backup_agent;
    let resizeable_activity = match manifest.resizeable_activity {
        Some(true) => PRIVATE_FLAG_ACTIVITIES_RESIZE_MODE_RESIZEABLE,
        Some(false) => PRIVATE_FLAG_ACTIVITIES_RESIZE_MODE_UNRESIZEABLE,
        None if target >= 24 => PRIVATE_FLAG_ACTIVITIES_RESIZE_MODE_RESIZEABLE_VIA_SDK_VERSION,
        None => 0,
    };
    flag(manifest.cant_save_state, PRIVATE_FLAG_CANT_SAVE_STATE)
        | flag(manifest.has_domain_urls, PRIVATE_FLAG_HAS_DOMAIN_URLS)
        | flag(
            manifest.default_to_device_protected_storage,
            PRIVATE_FLAG_DEFAULT_TO_DEVICE_PROTECTED_STORAGE,
        )
        | flag(manifest.direct_boot_aware, PRIVATE_FLAG_DIRECT_BOOT_AWARE)
        | flag(
            manifest.partially_direct_boot_aware,
            PRIVATE_FLAG_PARTIALLY_DIRECT_BOOT_AWARE,
        )
        | resizeable_activity
        | flag(
            backup_agent_enabled && manifest.backup_in_foreground,
            PRIVATE_FLAG_BACKUP_IN_FOREGROUND,
        )
        | flag(
            manifest.static_shared_library,
            PRIVATE_FLAG_STATIC_SHARED_LIBRARY,
        )
        | flag(
            manifest.isolated_split_loading,
            PRIVATE_FLAG_ISOLATED_SPLIT_LOADING,
        )
        | flag(manifest.uses_non_sdk_api, PRIVATE_FLAG_USES_NON_SDK_API)
        | flag(
            manifest.profileable_from_shell,
            PRIVATE_FLAG_PROFILEABLE_BY_SHELL,
        )
        | flag(
            manifest.has_fragile_user_data,
            PRIVATE_FLAG_HAS_FRAGILE_USER_DATA,
        )
        | flag(manifest.use_embedded_dex, PRIVATE_FLAG_USE_EMBEDDED_DEX)
        | flag(
            manifest.allow_clear_user_data_on_failed_restore,
            PRIVATE_FLAG_ALLOW_CLEAR_USER_DATA_ON_FAILED_RESTORE,
        )
        | flag(
            manifest
                .allow_audio_playback_capture
                .unwrap_or(target >= 29),
            PRIVATE_FLAG_ALLOW_AUDIO_PLAYBACK_CAPTURE,
        )
        | flag(
            manifest.overlay_target.is_some(),
            PRIVATE_FLAG_IS_RESOURCE_OVERLAY,
        )
        | flag(
            manifest
                .request_legacy_external_storage
                .unwrap_or(target < 29),
            PRIVATE_FLAG_REQUEST_LEGACY_EXTERNAL_STORAGE,
        )
        | flag(
            manifest.allow_native_heap_pointer_tagging,
            PRIVATE_FLAG_ALLOW_NATIVE_HEAP_POINTER_TAGGING,
        )
}

pub(crate) fn boot_public_flags(
    manifest: &PackageManifest,
    persisted: u32,
    system: bool,
    updated_system: bool,
) -> u32 {
    (persisted & !MANAGED_PUBLIC_FLAGS)
        | manifest_public_flags(manifest, false)
        | flag(system, FLAG_SYSTEM)
        | flag(updated_system, FLAG_UPDATED_SYSTEM_APP)
}

pub(crate) fn boot_private_flags(
    manifest: &PackageManifest,
    persisted: u32,
    scan_location_flags: u32,
) -> u32 {
    // PRODUCT is a scan-location bit despite sharing the private-flags namespace.
    let manifest_mask = MANAGED_PRIVATE_FLAGS & !PRIVATE_FLAG_PRODUCT;
    (persisted & !manifest_mask) | manifest_private_flags(manifest) | scan_location_flags
}

const fn flag(enabled: bool, value: u32) -> u32 {
    if enabled {
        value
    } else {
        0
    }
}

fn allocate_code_path<F>(
    data_app_root: &Path,
    package_name: &str,
    reserved: &BTreeSet<PathBuf>,
    entropy: &mut F,
) -> Result<PathBuf, InstallError>
where
    F: FnMut() -> Result<[u8; 16], InstallError>,
{
    for _ in 0..32 {
        let parent = format!("~~{}", base64_url_no_padding(&entropy()?));
        let leaf = format!("{package_name}-{}", base64_url_no_padding(&entropy()?));
        let parent = data_app_root.join(parent);
        let candidate = parent.join(leaf);
        if !parent.exists() && !candidate.exists() && !reserved.contains(&candidate) {
            return Ok(candidate);
        }
    }
    Err(failure(
        InstallErrorKind::Io,
        "could not allocate a unique Package code path",
    ))
}

fn rebase_manifest_code_paths(
    manifest: &mut PackageManifest,
    stage_root: &Path,
    final_root: &Path,
) -> Result<(), InstallError> {
    if !manifest.base_apk_path.as_os_str().is_empty() {
        manifest.base_apk_path =
            rebase_manifest_code_path(&manifest.base_apk_path, stage_root, final_root)?;
    }
    for path in manifest.split_code_paths.values_mut() {
        *path = rebase_manifest_code_path(path, stage_root, final_root)?;
    }
    Ok(())
}

fn rebase_manifest_code_path(
    path: &Path,
    stage_root: &Path,
    final_root: &Path,
) -> Result<PathBuf, InstallError> {
    let relative = path.strip_prefix(stage_root).map_err(|_| {
        failure(
            InstallErrorKind::InvalidSession,
            format!(
                "selected APK {} escapes stage root {}",
                path.display(),
                stage_root.display()
            ),
        )
    })?;
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return Err(failure(
            InstallErrorKind::InvalidSession,
            format!(
                "selected APK {} is not below its stage root",
                path.display()
            ),
        ));
    }
    Ok(final_root.join(relative))
}

fn is_strict_normal_descendant(path: &Path, root: &Path) -> bool {
    path.strip_prefix(root).map_or(false, |relative| {
        !relative.as_os_str().is_empty()
            && relative
                .components()
                .all(|component| matches!(component, std::path::Component::Normal(_)))
    })
}

fn base64_url_no_padding(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut output = String::with_capacity((bytes.len() * 4 + 2) / 3);
    let mut index = 0;
    while index + 3 <= bytes.len() {
        let value = (u32::from(bytes[index]) << 16)
            | (u32::from(bytes[index + 1]) << 8)
            | u32::from(bytes[index + 2]);
        output.push(ALPHABET[((value >> 18) & 63) as usize] as char);
        output.push(ALPHABET[((value >> 12) & 63) as usize] as char);
        output.push(ALPHABET[((value >> 6) & 63) as usize] as char);
        output.push(ALPHABET[(value & 63) as usize] as char);
        index += 3;
    }
    match bytes.len() - index {
        1 => {
            let value = u32::from(bytes[index]) << 16;
            output.push(ALPHABET[((value >> 18) & 63) as usize] as char);
            output.push(ALPHABET[((value >> 12) & 63) as usize] as char);
        }
        2 => {
            let value = (u32::from(bytes[index]) << 16) | (u32::from(bytes[index + 1]) << 8);
            output.push(ALPHABET[((value >> 18) & 63) as usize] as char);
            output.push(ALPHABET[((value >> 12) & 63) as usize] as char);
            output.push(ALPHABET[((value >> 6) & 63) as usize] as char);
        }
        _ => {}
    }
    output
}

fn failure(kind: InstallErrorKind, message: impl Into<String>) -> InstallError {
    InstallError {
        kind,
        message: message.into(),
        original: None,
        durable: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(target_os = "android"))]
    use std::sync::atomic::{AtomicU64, Ordering};

    #[cfg(not(target_os = "android"))]
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    #[cfg(not(target_os = "android"))]
    fn domain_fragment(root: &str, child: &str) -> Vec<u8> {
        let mut writer = super::super::abx::Writer::new(Vec::new()).unwrap();
        writer.start_document().unwrap();
        writer.start_tag(root).unwrap();
        writer.start_tag(child).unwrap();
        writer.end_tag(child).unwrap();
        writer.end_tag(root).unwrap();
        writer.end_document().unwrap();
        writer.into_inner().unwrap()
    }

    #[test]
    fn native_heap_pointer_tagging_uses_the_persisted_application_private_flag() {
        assert!(!allows_native_heap_pointer_tagging(0));
        assert!(allows_native_heap_pointer_tagging(
            PRIVATE_FLAG_ALLOW_NATIVE_HEAP_POINTER_TAGGING
        ));
        assert!(allows_native_heap_pointer_tagging(
            PRIVATE_FLAG_ALLOW_NATIVE_HEAP_POINTER_TAGGING | PRIVATE_FLAG_PRODUCT
        ));
    }

    fn settings(xml: &str) -> PackageSettingsRegistry {
        PackageSettingsRegistry::parse(xml.as_bytes()).unwrap()
    }

    fn signing(current: &[u8]) -> SigningState {
        SigningState {
            scheme_version: 3,
            current: vec![current.to_vec()],
            past: Vec::new(),
            past_flags: Vec::new(),
        }
    }

    fn sha256_hex(value: &[u8]) -> String {
        openssl::sha::sha256(value)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn manifest(name: &str, version: i64) -> PackageManifest {
        PackageManifest {
            package_name: name.to_owned(),
            manifest_package_name: name.to_owned(),
            version_code: version,
            min_sdk_version: 23,
            target_sdk_version: 34,
            has_code: true,
            profileable: true,
            ..PackageManifest::default()
        }
    }

    #[test]
    fn static_shared_library_validation_matches_android_scan_policy() {
        let mut provider = manifest("com.example.provider", 10);
        provider.static_shared_library = true;
        provider.static_shared_library_name = Some("com.example.library".to_owned());
        provider.static_shared_library_version = 2;
        provider.target_sdk_version = 26;
        assert!(validate_static_shared_library(&provider, InstallFlags::default()).is_ok());

        let instant = InstallFlags {
            instant_app: true,
            ..InstallFlags::default()
        };
        assert_eq!(
            validate_static_shared_library(&provider, instant)
                .unwrap_err()
                .kind(),
            InstallErrorKind::InvalidSession
        );

        for invalid in [
            {
                let mut value = provider.clone();
                value.target_sdk_version = 25;
                value
            },
            {
                let mut value = provider.clone();
                value.has_original_package = true;
                value
            },
            {
                let mut value = provider.clone();
                value.library_names.insert("dynamic".to_owned());
                value
            },
            {
                let mut value = provider.clone();
                value.defines_permission_group = true;
                value
            },
            {
                let mut value = provider.clone();
                value.declares_attribution = true;
                value
            },
            {
                let mut value = provider.clone();
                value.defined_permissions.insert("permission".to_owned());
                value
            },
            {
                let mut value = provider.clone();
                value.protected_broadcasts.insert("broadcast".to_owned());
                value
            },
            {
                let mut value = provider;
                value.overlay_target = Some("overlay.target".to_owned());
                value
            },
        ] {
            assert_eq!(
                validate_static_shared_library(&invalid, InstallFlags::default())
                    .unwrap_err()
                    .kind(),
                InstallErrorKind::InvalidPackage
            );
        }
    }

    fn request(name: &str) -> InstallRequest {
        InstallRequest {
            stage_code_path: PathBuf::from(format!("/data/app/vmdl/{name}")),
            volume_uuid: None,
            user_id: 0,
            installer_package: Some("com.example.store".to_owned()),
            initiating_package: Some("com.android.shell".to_owned()),
            update_owner_package: None,
            required_installed_version_code: None,
            flags: InstallFlags::default(),
        }
    }

    #[cfg(not(target_os = "android"))]
    fn runtime_info(name: &str) -> InstallRuntimeInfo {
        InstallRuntimeInfo {
            package_name: name.to_owned(),
            data_dir: format!("/data/user/0/{name}"),
            seinfo: "default:targetSdkVersion=34".to_owned(),
            gids: vec![3002],
        }
    }

    fn empty_settings() -> PackageSettingsRegistry {
        settings("<packages/>")
    }

    fn empty_shared_libraries() -> SharedLibraryRegistry {
        SharedLibraryRegistry::from_config(&super::super::shared_libraries::SharedLibraryConfig::new(
            CURRENT_API_LEVEL,
        ))
    }

    fn entropy_counter() -> impl FnMut() -> Result<[u8; 16], InstallError> {
        let mut value = 0_u8;
        move || {
            value = value.wrapping_add(1);
            Ok([value; 16])
        }
    }

    struct TestDomainSetIdSource;

    impl PackageDomainSetIdSource for TestDomainSetIdSource {
        fn generate_new_id(&self) -> Result<String, String> {
            Ok("00000000-0000-4000-8000-000000000001".to_owned())
        }
    }

    struct FailingDomainSetIdSource;

    impl PackageDomainSetIdSource for FailingDomainSetIdSource {
        fn generate_new_id(&self) -> Result<String, String> {
            Err("DomainVerification package adapter unavailable".to_owned())
        }
    }

    fn reconcile_installs_with_entropy<F>(
        prepared: Vec<PreparedInstall>,
        settings: &PackageSettingsRegistry,
        shared_libraries: &SharedLibraryRegistry,
        data_app_root: &Path,
        now_millis: i64,
        entropy: &mut F,
    ) -> Result<ReconciledInstallBatch, InstallError>
    where
        F: FnMut() -> Result<[u8; 16], InstallError>,
    {
        super::reconcile_installs_with_entropy_and_domain_set_ids(
            prepared,
            settings,
            shared_libraries,
            data_app_root,
            now_millis,
            entropy,
            &TestDomainSetIdSource,
        )
    }

    #[cfg(not(target_os = "android"))]
    fn temporary_root(label: &str) -> PathBuf {
        let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "native-package-install-{label}-{}-{serial}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        root
    }

    #[test]
    fn install_volume_is_persisted_only_when_the_final_data_root_matches() {
        let settings = empty_settings();
        let manifests = PackageManifestRegistry::default();
        let mut install_request = request("com.example.adopted");
        install_request.volume_uuid = Some("private-uuid".to_owned());
        let prepared = prepare_install_from_facts(
            install_request,
            manifest("com.example.adopted", 1),
            signing(b"adopted"),
            &settings,
            &manifests,
            false,
        )
        .unwrap();

        let mut entropy = entropy_counter();
        assert_eq!(
            reconcile_installs_with_entropy(
                vec![prepared.clone()],
                &settings,
                &empty_shared_libraries(),
                Path::new("/data/app"),
                1234,
                &mut entropy,
            )
            .unwrap_err()
            .kind(),
            InstallErrorKind::InvalidSession
        );

        let mut entropy = entropy_counter();
        let reconciled = reconcile_installs_with_entropy(
            vec![prepared],
            &settings,
            &empty_shared_libraries(),
            Path::new("/mnt/expand/private-uuid/app"),
            1234,
            &mut entropy,
        )
        .unwrap();
        assert_eq!(reconciled[0].volume_uuid(), Some("private-uuid"));
        assert!(reconciled[0]
            .final_code_path()
            .starts_with("/mnt/expand/private-uuid/app"));
    }

    #[test]
    fn prepare_enforces_target_test_instant_and_shared_uid_migration() {
        let settings = empty_settings();
        let manifests = PackageManifestRegistry::default();
        let v1 = SigningState {
            scheme_version: 1,
            current: vec![b"cert".to_vec()],
            past: Vec::new(),
            past_flags: Vec::new(),
        };
        let error = prepare_install_from_facts(
            request("com.example.v1"),
            manifest("com.example.v1", 1),
            v1.clone(),
            &settings,
            &manifests,
            false,
        )
        .unwrap_err();
        assert_eq!(error.kind(), InstallErrorKind::InvalidPackage);

        let mut static_v1 = manifest("com.example.static", 1);
        static_v1.target_sdk_version = 28;
        static_v1.static_shared_library = true;
        let error = prepare_install_from_facts(
            request("com.example.static"),
            static_v1,
            v1,
            &settings,
            &manifests,
            false,
        )
        .unwrap_err();
        assert_eq!(error.kind(), InstallErrorKind::InvalidPackage);

        let mut newer = manifest("com.example.newer", 1);
        newer.min_sdk_version = 35;
        newer.target_sdk_version = 35;
        let error = prepare_install_from_facts(
            request("com.example.newer"),
            newer,
            signing(b"cert"),
            &settings,
            &manifests,
            false,
        )
        .unwrap_err();
        assert_eq!(error.kind(), InstallErrorKind::OlderSdk);

        let mut low = manifest("com.example.low", 1);
        low.target_sdk_version = 22;
        let error = prepare_install_from_facts(
            request(&low.package_name),
            low,
            signing(b"cert"),
            &settings,
            &manifests,
            false,
        )
        .unwrap_err();
        assert_eq!(error.kind(), InstallErrorKind::DeprecatedSdk);

        let mut test = manifest("com.example.test", 1);
        test.test_only = true;
        let error = prepare_install_from_facts(
            request(&test.package_name),
            test,
            signing(b"cert"),
            &settings,
            &manifests,
            false,
        )
        .unwrap_err();
        assert_eq!(error.kind(), InstallErrorKind::TestOnly);

        let mut instant = manifest("com.example.instant", 1);
        instant.shared_user_id = Some("com.example.shared".to_owned());
        let mut instant_request = request(&instant.package_name);
        instant_request.flags.instant_app = true;
        let error = prepare_install_from_facts(
            instant_request,
            instant,
            signing(b"cert"),
            &settings,
            &manifests,
            false,
        )
        .unwrap_err();
        assert_eq!(error.kind(), InstallErrorKind::InvalidSession);

        let mut leaving = manifest("com.example.leaving", 1);
        leaving.shared_user_id = Some("com.example.shared".to_owned());
        leaving.shared_user_max_sdk_version = 33;
        let prepared = prepare_install_from_facts(
            request(&leaving.package_name),
            leaving,
            signing(b"cert"),
            &settings,
            &manifests,
            false,
        )
        .unwrap();
        assert_eq!(prepared.shared_user_name(), None);
    }

    #[test]
    fn update_requires_version_permission_storage_and_signing_compatibility() {
        let old_xml = concat!(
            "<packages><package name=\"com.example.app\" codePath=\"/data/app/old\" ",
            "userId=\"10001\" publicFlags=\"0\" privateFlags=\"0\" version=\"8\" ",
            "ft=\"10\" ut=\"20\"><sigs count=\"1\" schemeVersion=\"3\">",
            "<cert index=\"0\" key=\"6f6c64\"/></sigs></package></packages>"
        );
        let settings = settings(old_xml);
        let mut manifests = PackageManifestRegistry::default();
        manifests.insert(manifest("com.example.app", 8)).unwrap();
        let disabled_manifests = PackageManifestRegistry::default();
        let mut update_request = request("com.example.app");
        update_request.flags.replace_existing = true;

        let mut full_user_state = PackageUserStateRegistry::default();
        full_user_state
            .set_state("com.example.app", PackageUserState::default())
            .unwrap();
        let mut instant_update = update_request.clone();
        instant_update.flags.instant_app = true;
        let full_to_instant = prepare_install_from_facts_with_user_state(
            instant_update,
            manifest("com.example.app", 9),
            signing(b"old"),
            &settings,
            InstalledManifestSnapshot::new(&manifests, &disabled_manifests),
            &full_user_state,
            false,
        )
        .unwrap_err();
        assert_eq!(full_to_instant.kind(), InstallErrorKind::InvalidSession);

        let wrong = prepare_install_from_facts(
            update_request.clone(),
            manifest("com.example.app", 9),
            signing(b"wrong"),
            &settings,
            &manifests,
            false,
        )
        .unwrap_err();
        assert_eq!(wrong.kind(), InstallErrorKind::UpdateIncompatible);

        let rotated = SigningState {
            scheme_version: 3,
            current: vec![b"new".to_vec()],
            past: vec![b"old".to_vec(), b"new".to_vec()],
            past_flags: vec![CERT_CAPABILITY_INSTALLED_DATA, 0],
        };
        let prepared = prepare_install_from_facts(
            update_request.clone(),
            manifest("com.example.app", 9),
            rotated,
            &settings,
            &manifests,
            false,
        )
        .unwrap();
        assert!(prepared.is_replacing());

        let downgrade = prepare_install_from_facts(
            update_request.clone(),
            manifest("com.example.app", 7),
            signing(b"old"),
            &settings,
            &manifests,
            false,
        )
        .unwrap_err();
        assert_eq!(downgrade.kind(), InstallErrorKind::VersionDowngrade);

        update_request.flags.request_downgrade = true;
        update_request.flags.allow_downgrade = true;
        prepare_install_from_facts(
            update_request,
            manifest("com.example.app", 7),
            signing(b"old"),
            &settings,
            &manifests,
            false,
        )
        .unwrap();
    }

    #[test]
    fn authorized_system_downgrade_stops_at_preloaded_version_floor() {
        let settings = settings(concat!(
            "<packages><package name=\"com.example.system\" codePath=\"/data/app/current\" ",
            "userId=\"10001\" publicFlags=\"129\" privateFlags=\"0\" version=\"10\">",
            "<sigs count=\"1\" schemeVersion=\"3\"><cert index=\"0\" key=\"737973\"/>",
            "</sigs></package><updated-package name=\"com.example.system\" ",
            "codePath=\"/system/app/BuiltIn\" userId=\"10001\" version=\"8\"/>",
            "</packages>"
        ));
        let mut active_manifests = PackageManifestRegistry::default();
        active_manifests
            .insert(manifest("com.example.system", 10))
            .unwrap();
        let mut preloaded_manifests = PackageManifestRegistry::default();
        preloaded_manifests
            .insert(manifest("com.example.system", 8))
            .unwrap();
        let manifests = InstalledManifestSnapshot::new(&active_manifests, &preloaded_manifests);
        let user_state = PackageUserStateRegistry::default();
        let mut install_request = request("com.example.system");
        install_request.flags.replace_existing = true;
        install_request.flags.request_downgrade = true;
        install_request.flags.allow_downgrade = true;

        let below_floor = prepare_install_from_facts_with_user_state(
            install_request.clone(),
            manifest("com.example.system", 7),
            signing(b"sys"),
            &settings,
            manifests,
            &user_state,
            false,
        )
        .unwrap_err();
        assert_eq!(below_floor.kind(), InstallErrorKind::VersionDowngrade);

        prepare_install_from_facts_with_user_state(
            install_request.clone(),
            manifest("com.example.system", 8),
            signing(b"sys"),
            &settings,
            manifests,
            &user_state,
            false,
        )
        .unwrap();
        prepare_install_from_facts_with_user_state(
            install_request,
            manifest("com.example.system", 7),
            signing(b"sys"),
            &settings,
            manifests,
            &user_state,
            true,
        )
        .unwrap();
    }

    #[test]
    fn first_system_update_persists_builtin_snapshot_and_never_retires_system_path() {
        let settings = settings(concat!(
            "<packages><package name=\"com.example.system\" ",
            "codePath=\"/system/app/BuiltIn\" userId=\"10001\" publicFlags=\"1\" ",
            "privateFlags=\"0\" version=\"8\" ft=\"10\" ut=\"20\">",
            "<sigs count=\"1\" schemeVersion=\"3\"><cert index=\"0\" key=\"737973\"/>",
            "</sigs></package></packages>"
        ));
        let mut active_manifests = PackageManifestRegistry::default();
        active_manifests
            .insert(manifest("com.example.system", 8))
            .unwrap();
        let mut install_request = request("com.example.system");
        install_request.flags.replace_existing = true;
        let prepared = prepare_install_from_facts(
            install_request,
            manifest("com.example.system", 9),
            signing(b"sys"),
            &settings,
            &active_manifests,
            false,
        )
        .unwrap();
        let mut entropy = entropy_counter();
        let mut shared_libraries = empty_shared_libraries();
        let reconciled = reconcile_installs_with_entropy(
            vec![prepared],
            &settings,
            &shared_libraries,
            Path::new("/data/app"),
            1234,
            &mut entropy,
        )
        .unwrap();
        assert!(reconciled[0].old_code_path().is_none());

        let mut committed = settings.clone();
        let mut user_state = PackageUserStateRegistry::default();
        commit_reconciled_state(
            &reconciled,
            &mut committed,
            &mut user_state,
            &mut shared_libraries,
        )
        .unwrap();
        let active = committed.package("com.example.system").unwrap();
        assert!(active.is_system());
        assert!(active.is_updated_system_app());
        assert!(active.code_path().starts_with("/data/app/~~"));
        let disabled = committed
            .disabled_system_package("com.example.system")
            .unwrap();
        assert_eq!(disabled.code_path(), "/system/app/BuiltIn");
        assert_eq!(disabled.version_code(), 8);

        let mut encoded = Vec::new();
        committed.write_abx(&mut encoded).unwrap();
        let restarted = PackageSettingsRegistry::parse(encoded.as_slice()).unwrap();
        assert!(restarted
            .package("com.example.system")
            .unwrap()
            .is_updated_system_app());
        assert_eq!(
            restarted
                .disabled_system_package("com.example.system")
                .unwrap()
                .code_path(),
            "/system/app/BuiltIn"
        );
    }

    #[test]
    fn application_info_flags_follow_target_defaults_and_backup_agent_gates() {
        let package = PackageManifest {
            target_sdk_version: 28,
            has_code: true,
            allow_backup: true,
            has_backup_agent: true,
            kill_after_restore: true,
            allow_clear_user_data: true,
            allow_clear_user_data_on_failed_restore: true,
            extract_native_libs: true,
            allow_native_heap_pointer_tagging: true,
            ..PackageManifest::default()
        };

        assert_eq!(
            manifest_public_flags(&package, true),
            FLAG_HAS_CODE
                | FLAG_ALLOW_CLEAR_USER_DATA
                | FLAG_SUPPORTS_SMALL_SCREENS
                | FLAG_SUPPORTS_NORMAL_SCREENS
                | FLAG_SUPPORTS_LARGE_SCREENS
                | FLAG_RESIZEABLE_FOR_SCREENS
                | FLAG_SUPPORTS_SCREEN_DENSITIES
                | FLAG_ALLOW_BACKUP
                | FLAG_KILL_AFTER_RESTORE
                | FLAG_EXTERNAL_STORAGE
                | FLAG_SUPPORTS_XLARGE_SCREENS
                | FLAG_EXTRACT_NATIVE_LIBS
                | FLAG_HARDWARE_ACCELERATED
        );
        assert_eq!(
            manifest_private_flags(&package),
            PRIVATE_FLAG_ACTIVITIES_RESIZE_MODE_RESIZEABLE_VIA_SDK_VERSION
                | PRIVATE_FLAG_ALLOW_CLEAR_USER_DATA_ON_FAILED_RESTORE
                | PRIVATE_FLAG_REQUEST_LEGACY_EXTERNAL_STORAGE
                | PRIVATE_FLAG_ALLOW_NATIVE_HEAP_POINTER_TAGGING
        );

        let mut no_backup = package;
        no_backup.allow_backup = false;
        no_backup.restore_any_version = true;
        no_backup.full_backup_only = true;
        no_backup.backup_in_foreground = true;
        assert_eq!(
            manifest_public_flags(&no_backup, false)
                & (FLAG_ALLOW_BACKUP
                    | FLAG_KILL_AFTER_RESTORE
                    | FLAG_RESTORE_ANY_VERSION
                    | FLAG_FULL_BACKUP_ONLY),
            0
        );
        assert_eq!(
            manifest_private_flags(&no_backup) & PRIVATE_FLAG_BACKUP_IN_FOREGROUND,
            0
        );

        let feature_gated = || PackageManifest {
            persistent: true,
            persistent_when_feature_available: Some("android.hardware.example".to_owned()),
            ..PackageManifest::default()
        };
        let mut unavailable = feature_gated();
        resolve_persistent_feature(&mut unavailable, &FeatureRegistry::default());
        assert!(!unavailable.persistent);
        let mut features = FeatureRegistry::default();
        features.add("android.hardware.example", 0);
        let mut available = feature_gated();
        resolve_persistent_feature(&mut available, &features);
        assert!(available.persistent);
    }

    #[test]
    fn equal_version_rejects_base_and_matching_split_revision_downgrades() {
        let settings = settings(concat!(
            "<packages><package name=\"com.example.revision\" codePath=\"/data/app/old\" ",
            "userId=\"10001\" publicFlags=\"0\" privateFlags=\"0\" version=\"8\">",
            "<sigs count=\"1\" schemeVersion=\"3\"><cert index=\"0\" key=\"6f6c64\"/>",
            "</sigs></package></packages>"
        ));
        let mut installed_manifests = PackageManifestRegistry::default();
        let mut installed = manifest("com.example.revision", 8);
        installed.base_revision_code = 5;
        installed.split_revision_codes =
            std::collections::BTreeMap::from([("feature".to_owned(), 9)]);
        installed_manifests.insert(installed).unwrap();
        let mut install_request = request("com.example.revision");
        install_request.flags.replace_existing = true;

        let mut lower_base = manifest("com.example.revision", 8);
        lower_base.base_revision_code = 4;
        assert_eq!(
            prepare_install_from_facts(
                install_request.clone(),
                lower_base,
                signing(b"old"),
                &settings,
                &installed_manifests,
                false,
            )
            .unwrap_err()
            .kind(),
            InstallErrorKind::VersionDowngrade
        );

        let mut lower_split = manifest("com.example.revision", 8);
        lower_split.base_revision_code = 5;
        lower_split.split_revision_codes =
            std::collections::BTreeMap::from([("feature".to_owned(), 8)]);
        assert_eq!(
            prepare_install_from_facts(
                install_request.clone(),
                lower_split.clone(),
                signing(b"old"),
                &settings,
                &installed_manifests,
                false,
            )
            .unwrap_err()
            .kind(),
            InstallErrorKind::VersionDowngrade
        );

        install_request.flags.request_downgrade = true;
        install_request.flags.allow_downgrade = true;
        prepare_install_from_facts(
            install_request,
            lower_split,
            signing(b"old"),
            &settings,
            &installed_manifests,
            false,
        )
        .unwrap();
    }

    #[cfg(target_os = "android")]
    #[test]
    fn calculated_manifest_flags_match_every_live_package_setting() {
        let settings = PackageSettingsRegistry::load("/data/system/packages.xml").unwrap();
        let manifests = PackageManifestRegistry::scan_settings(
            &settings,
            "/system/framework/framework-res.apk",
        )
        .unwrap();
        let features = super::super::features::FeatureLoad::read_android_device()
            .unwrap()
            .registry;
        for (name, setting) in settings.packages() {
            let mut manifest = manifests.package(name).unwrap().clone();
            resolve_persistent_feature(&mut manifest, &features);
            let external = setting.public_flags() & FLAG_EXTERNAL_STORAGE != 0;
            assert_eq!(
                manifest_public_flags(&manifest, external),
                setting.public_flags() & MANAGED_PUBLIC_FLAGS,
                "public ApplicationInfo flags differ for {name}"
            );
            assert_eq!(
                manifest_private_flags(&manifest),
                setting.private_flags() & MANAGED_PRIVATE_FLAGS,
                "private ApplicationInfo flags differ for {name}"
            );
        }
    }

    #[test]
    fn reconciles_one_shared_app_id_for_batch_and_commits_only_after_success() {
        let settings = empty_settings();
        let manifests = PackageManifestRegistry::default();
        let mut first_manifest = manifest("com.example.first", 1);
        first_manifest.shared_user_id = Some("com.example.shared".to_owned());
        let mut second_manifest = manifest("com.example.second", 1);
        second_manifest.shared_user_id = Some("com.example.shared".to_owned());
        let first = prepare_install_from_facts(
            request(&first_manifest.package_name),
            first_manifest,
            signing(b"shared"),
            &settings,
            &manifests,
            false,
        )
        .unwrap();
        let second = prepare_install_from_facts(
            request(&second_manifest.package_name),
            second_manifest,
            signing(b"shared"),
            &settings,
            &manifests,
            false,
        )
        .unwrap();

        let mut entropy = entropy_counter();
        let mut shared_libraries = empty_shared_libraries();
        let reconciled = reconcile_installs_with_entropy(
            vec![first.clone(), second],
            &settings,
            &shared_libraries,
            Path::new("/data/app"),
            1234,
            &mut entropy,
        )
        .unwrap();
        assert_eq!(reconciled.len(), 2);
        assert_eq!(reconciled[0].app_id(), reconciled[1].app_id());
        assert!(reconciled[0]
            .final_code_path()
            .to_string_lossy()
            .starts_with("/data/app/~~"));

        let mut committed_settings = settings.clone();
        let mut user_state = PackageUserStateRegistry::default();
        commit_reconciled_state(
            &reconciled,
            &mut committed_settings,
            &mut user_state,
            &mut shared_libraries,
        )
        .unwrap();
        assert_eq!(committed_settings.len(), 2);
        assert_eq!(
            committed_settings.shared_user_name(reconciled[0].app_id()),
            Some("com.example.shared")
        );
        assert!(user_state.state("com.example.first").installed);

        // The independently retained prepare result keeps stage paths; publication shares
        // the reconciled object without copying its components into another manifest graph.
        assert_ne!(first.manifest().base_apk_path, reconciled[0].manifest().base_apk_path);
        let working = prepare_reconciled_working_state(&reconciled, &settings,
            &PackageUserStateRegistry::default(), &empty_shared_libraries(), &manifests).unwrap();
        for install in &reconciled.installs {
            assert!(Arc::ptr_eq(working.manifests.shared_package(install.package_name()).unwrap(),
                &install.prepared.manifest));
        }

        let mut duplicate_entropy = entropy_counter();
        let error = reconcile_installs_with_entropy(
            vec![first.clone(), first],
            &settings,
            &shared_libraries,
            Path::new("/data/app"),
            1234,
            &mut duplicate_entropy,
        )
        .unwrap_err();
        assert_eq!(error.kind(), InstallErrorKind::DuplicatePackage);
        assert!(settings.is_empty());
    }

    #[test]
    fn reconciles_sdk_provider_before_consumer_independent_of_request_order() {
        let settings = empty_settings();
        let manifests = PackageManifestRegistry::default();
        let provider_name = "com.example.sdk.provider";
        let consumer_name = "com.example.sdk.consumer";
        let provider_certificate = b"sdk-provider";

        let mut provider = manifest(provider_name, 10);
        provider.sdk_library_name = Some("com.example.sdk".to_owned());
        provider.sdk_library_version_major = 2;
        provider.base_apk_path = request(provider_name).stage_code_path.join("base.apk");

        let mut consumer = manifest(consumer_name, 1);
        consumer.base_apk_path = request(consumer_name).stage_code_path.join("base.apk");
        consumer
            .uses_sdk_libraries
            .push(super::super::manifest::VersionedLibraryDependency {
                name: "com.example.sdk".to_owned(),
                version: 2,
                certificate_digests: vec![sha256_hex(provider_certificate)],
            });

        let provider = prepare_install_from_facts(
            request(provider_name),
            provider,
            signing(provider_certificate),
            &settings,
            &manifests,
            false,
        )
        .unwrap();
        let consumer = prepare_install_from_facts(
            request(consumer_name),
            consumer,
            signing(b"consumer"),
            &settings,
            &manifests,
            false,
        )
        .unwrap();

        let mut entropy = entropy_counter();
        let shared_libraries = empty_shared_libraries();
        let reconciled = reconcile_installs_with_entropy(
            // PackageInstaller does not guarantee that a multi-package child provider precedes
            // its consumer.
            vec![consumer, provider],
            &settings,
            &shared_libraries,
            Path::new("/data/app"),
            1234,
            &mut entropy,
        )
        .unwrap();

        let provider = reconciled
            .iter()
            .find(|install| install.package_name() == provider_name)
            .unwrap();
        let consumer = reconciled
            .iter()
            .find(|install| install.package_name() == consumer_name)
            .unwrap();
        assert_eq!(
            consumer.resolved_libraries().libraries()[0].package_name(),
            Some(provider_name)
        );
        assert_eq!(
            consumer.resolved_libraries().code_paths(),
            [provider.final_code_path().join("base.apk")]
        );
        assert!(!consumer.resolved_libraries().code_paths()[0]
            .to_string_lossy()
            .contains("/data/app/vmdl/"));
        assert!(reconciled
            .shared_libraries()
            .versioned("com.example.sdk", 2)
            .is_some());
        assert!(shared_libraries.versioned("com.example.sdk", 2).is_none());
    }

    #[test]
    fn rejects_missing_required_library_but_ignores_missing_optional_library() {
        let settings = empty_settings();
        let manifests = PackageManifestRegistry::default();
        let mut required = manifest("com.example.required", 1);
        required
            .uses_libraries
            .insert("missing.required".to_owned());
        required
            .uses_library_order
            .push("missing.required".to_owned());
        let required = prepare_install_from_facts(
            request("com.example.required"),
            required,
            signing(b"required"),
            &settings,
            &manifests,
            false,
        )
        .unwrap();
        let mut entropy = entropy_counter();
        assert_eq!(
            reconcile_installs_with_entropy(
                vec![required],
                &settings,
                &empty_shared_libraries(),
                Path::new("/data/app"),
                1234,
                &mut entropy,
            )
            .unwrap_err()
            .kind(),
            InstallErrorKind::MissingSharedLibrary
        );
        assert!(settings.is_empty());

        let mut optional = manifest("com.example.optional", 1);
        optional
            .uses_optional_libraries
            .insert("missing.optional".to_owned());
        optional
            .uses_optional_library_order
            .push("missing.optional".to_owned());
        let optional = prepare_install_from_facts(
            request("com.example.optional"),
            optional,
            signing(b"optional"),
            &settings,
            &manifests,
            false,
        )
        .unwrap();
        let mut entropy = entropy_counter();
        let reconciled = reconcile_installs_with_entropy(
            vec![optional],
            &settings,
            &empty_shared_libraries(),
            Path::new("/data/app"),
            1234,
            &mut entropy,
        )
        .unwrap();
        assert!(reconciled[0].resolved_libraries().libraries().is_empty());
    }

    #[test]
    fn rejects_differently_signed_versions_of_one_sdk_library_family() {
        let settings = empty_settings();
        let manifests = PackageManifestRegistry::default();
        let mut first = manifest("com.example.sdk.one", 1);
        first.sdk_library_name = Some("com.example.sdk".to_owned());
        first.sdk_library_version_major = 1;
        let mut second = manifest("com.example.sdk.two", 2);
        second.sdk_library_name = Some("com.example.sdk".to_owned());
        second.sdk_library_version_major = 2;
        let first = prepare_install_from_facts(
            request("com.example.sdk.one"),
            first,
            signing(b"one"),
            &settings,
            &manifests,
            false,
        )
        .unwrap();
        let second = prepare_install_from_facts(
            request("com.example.sdk.two"),
            second,
            signing(b"two"),
            &settings,
            &manifests,
            false,
        )
        .unwrap();
        let mut entropy = entropy_counter();
        assert_eq!(
            reconcile_installs_with_entropy(
                vec![first, second],
                &settings,
                &empty_shared_libraries(),
                Path::new("/data/app"),
                1234,
                &mut entropy,
            )
            .unwrap_err()
            .kind(),
            InstallErrorKind::UpdateIncompatible
        );
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn system_restrict_update_hash_covers_base_then_split_name_order() {
        let root = temporary_root("restrict-update");
        let base = root.join("base.apk");
        let alpha = root.join("split_alpha.apk");
        let zeta = root.join("split_zeta.apk");
        fs::write(&base, b"base").unwrap();
        fs::write(&alpha, b"alpha").unwrap();
        fs::write(&zeta, b"zeta").unwrap();
        let mut digest = Sha512::new();
        digest.update(b"base");
        digest.update(b"alpha");
        digest.update(b"zeta");
        let expected = digest.finish().to_vec();

        let settings = settings(concat!(
            "<packages><package name=\"com.example.restricted\" codePath=\"/system/app/old\" ",
            "userId=\"10001\" publicFlags=\"1\" privateFlags=\"0\" version=\"1\">",
            "<sigs count=\"1\" schemeVersion=\"3\"><cert index=\"0\" ",
            "key=\"7265737472696374\"/></sigs></package></packages>"
        ));
        let mut installed_manifests = PackageManifestRegistry::default();
        let mut installed = manifest("com.example.restricted", 1);
        installed.restrict_update_hash = Some(expected.clone());
        installed_manifests.insert(installed).unwrap();
        let mut candidate = manifest("com.example.restricted", 2);
        candidate.base_apk_path = base;
        candidate.split_code_paths = std::collections::BTreeMap::from([
            ("zeta".to_owned(), zeta.clone()),
            ("alpha".to_owned(), alpha),
        ]);
        let mut install_request = request("com.example.restricted");
        install_request.flags.replace_existing = true;
        let prepared = prepare_install_from_facts(
            install_request.clone(),
            candidate.clone(),
            signing(b"restrict"),
            &settings,
            &installed_manifests,
            false,
        )
        .unwrap();
        assert_eq!(
            prepared.manifest().restrict_update_hash.as_deref(),
            Some(expected.as_slice())
        );

        fs::write(&zeta, b"tampered").unwrap();
        assert_eq!(
            prepare_install_from_facts(
                install_request,
                candidate,
                signing(b"restrict"),
                &settings,
                &installed_manifests,
                false,
            )
            .unwrap_err()
            .kind(),
            InstallErrorKind::InvalidPackage
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn base64_and_path_validation_match_android_path_alphabets() {
        assert_eq!(base64_url_no_padding(&[0; 16]), "AAAAAAAAAAAAAAAAAAAAAA");
        assert!(is_strict_normal_descendant(
            Path::new("/data/app/~~token/package-token"),
            Path::new("/data/app")
        ));
        assert!(!is_strict_normal_descendant(
            Path::new("/data/app"),
            Path::new("/data/app")
        ));
        assert!(!is_strict_normal_descendant(
            Path::new("/data/app/../system/app"),
            Path::new("/data/app")
        ));
    }

    #[test]
    fn unavailable_domain_set_id_authority_aborts_install_reconciliation() {
        let settings = empty_settings();
        let manifests = PackageManifestRegistry::default();
        let prepared = prepare_install_from_facts(
            request("com.example.domain-id"),
            manifest("com.example.domain-id", 1),
            signing(b"domain-id"),
            &settings,
            &manifests,
            false,
        )
        .unwrap();
        let mut entropy = entropy_counter();
        let error = super::reconcile_installs_with_entropy_and_domain_set_ids(
            vec![prepared],
            &settings,
            &empty_shared_libraries(),
            Path::new("/data/app"),
            1234,
            &mut entropy,
            &FailingDomainSetIdSource,
        )
        .unwrap_err();

        assert_eq!(error.kind(), InstallErrorKind::InvalidState);
        assert!(error
            .to_string()
            .contains("DomainVerification package adapter unavailable"));
        assert!(settings.is_empty());
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn filesystem_commit_moves_stage_and_persists_both_owner_documents() {
        let root = temporary_root("commit");
        let stage = root.join("stage");
        let data_app = root.join("data-app");
        let system = root.join("system");
        fs::create_dir(&stage).unwrap();
        fs::create_dir(&data_app).unwrap();
        fs::write(stage.join("base.apk"), b"verified fixture").unwrap();

        let settings = empty_settings();
        let manifests = PackageManifestRegistry::default();
        let mut install_request = request("com.example.commit");
        install_request.stage_code_path = stage.clone();
        let prepared = prepare_install_from_facts(
            install_request,
            manifest("com.example.commit", 1),
            signing(b"commit"),
            &settings,
            &manifests,
            false,
        )
        .unwrap();
        let mut entropy = entropy_counter();
        let mut shared_libraries = empty_shared_libraries();
        let reconciled = reconcile_installs_with_entropy(
            vec![prepared],
            &settings,
            &shared_libraries,
            &data_app,
            1234,
            &mut entropy,
        )
        .unwrap();

        let final_path = reconciled[0].final_code_path().to_owned();
        let mut committed_settings = settings;
        let mut user_state = PackageUserStateRegistry::default();
        let mut package_list = PackageRegistry::default();
        let domain_fragments = PackageDomainVerificationSettingsFragments {
            modern: Some(domain_fragment("domain-verifications", "active")),
            legacy: Some(domain_fragment(
                "domain-verifications-legacy",
                "user-states",
            )),
        };
        let outcome = commit_reconciled_filesystem_with_domain_verification(
            &reconciled,
            ReconciledFilesystemCommitTargets::new(
                &mut committed_settings,
                &mut user_state,
                &mut shared_libraries,
                &mut package_list,
                &[runtime_info("com.example.commit")],
                &system,
            ),
            &domain_fragments,
        )
        .unwrap();
        assert!(outcome.obsolete_code_paths.is_empty());
        assert!(!stage.exists());
        assert_eq!(
            fs::read(final_path.join("base.apk")).unwrap(),
            b"verified fixture"
        );
        let mut disk_settings = PackageSettingsRegistry::load(system.join("packages.xml")).unwrap();
        assert_eq!(
            disk_settings
                .package("com.example.commit")
                .unwrap()
                .code_path(),
            final_path.to_str().unwrap()
        );
        assert_eq!(
            disk_settings
                .take_domain_verification_settings_fragments()
                .unwrap(),
            domain_fragments
        );
        let disk_user =
            PackageUserStateRegistry::load(system.join("users/0/package-restrictions.xml"))
                .unwrap();
        assert!(disk_user.state("com.example.commit").installed);
        let disk_package_list = PackageRegistry::load(system.join("packages.list")).unwrap();
        assert_eq!(
            disk_package_list
                .package("com.example.commit")
                .unwrap()
                .gids,
            [3002]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn filesystem_commit_restores_stage_when_owner_persistence_cannot_start() {
        let root = temporary_root("rollback");
        let stage = root.join("stage");
        let data_app = root.join("data-app");
        fs::create_dir(&stage).unwrap();
        fs::create_dir(&data_app).unwrap();
        fs::write(stage.join("base.apk"), b"verified fixture").unwrap();

        let settings = empty_settings();
        let manifests = PackageManifestRegistry::default();
        let mut install_request = request("com.example.rollback");
        install_request.stage_code_path = stage.clone();
        let mut provider = manifest("com.example.rollback", 1);
        provider.sdk_library_name = Some("com.example.rollback.sdk".to_owned());
        provider.sdk_library_version_major = 1;
        provider.base_apk_path = stage.join("base.apk");
        let prepared = prepare_install_from_facts(
            install_request,
            provider,
            signing(b"rollback"),
            &settings,
            &manifests,
            false,
        )
        .unwrap();
        let mut entropy = entropy_counter();
        let mut shared_libraries = empty_shared_libraries();
        let reconciled = reconcile_installs_with_entropy(
            vec![prepared],
            &settings,
            &shared_libraries,
            &data_app,
            1234,
            &mut entropy,
        )
        .unwrap();
        let final_path = reconciled[0].final_code_path().to_owned();
        assert!(reconciled
            .shared_libraries()
            .versioned("com.example.rollback.sdk", 1)
            .is_some());
        assert!(shared_libraries
            .versioned("com.example.rollback.sdk", 1)
            .is_none());

        let mut committed_settings = settings;
        let mut user_state = PackageUserStateRegistry::default();
        let mut package_list = PackageRegistry::default();
        let error = commit_reconciled_filesystem(
            &reconciled,
            ReconciledFilesystemCommitTargets::new(
                &mut committed_settings,
                &mut user_state,
                &mut shared_libraries,
                &mut package_list,
                &[runtime_info("com.example.rollback")],
                Path::new("/proc/native-package-install-unwritable"),
            ),
        )
        .unwrap_err();
        assert_eq!(error.kind(), InstallErrorKind::Io);
        assert!(stage.join("base.apk").exists());
        assert!(!final_path.exists());
        assert!(committed_settings.is_empty());
        assert!(shared_libraries
            .versioned("com.example.rollback.sdk", 1)
            .is_none());
        fs::remove_dir_all(root).unwrap();
    }
}
