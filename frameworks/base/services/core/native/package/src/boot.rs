// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageManager boot recovery, scan reconciliation, and durable publication.
//!
//! The transaction follows Android 14's constructor ordering: recover global Settings, recover
//! per-user restrictions, scan system before data, reconcile identities/signing without mutating
//! live state, serialize every next snapshot, then durably publish global Settings before the
//! derived/per-user files, preserving API-34 `Settings.writeLPr()` crash-recovery direction.

use super::settings::CertificateBytes;
use super::install::{boot_private_flags, boot_public_flags};
use super::manifest::{PackageManifest, PackageManifestRegistry};
use super::resilient::ReadOutcome;
use super::scanner::{
    BootScanReport, PartitionKind, ScanFailure, ScanSource, ScannedPackage,
};
use super::settings::{
    platform_shared_user_app_id, PackageDomainSetIdSource,
    PackageDomainVerificationSettingsFragments, PackageSettingRecord, PackageSettingsRegistry,
    PackageVersionInfo, PendingPackageSetting, PendingSharedUserSetting, VersionedLibrarySetting,
};
use super::signing::{
    cached_package_signing, collect_system_package_signing, verify_package_signing, ApkSignatureScheme,
    VerifiedPackageSigning,
};
use super::user_state::{PackageUserStateRegistry, PackageUserStates};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

const CURRENT_API_LEVEL: u32 = 34;
const FIRST_APPLICATION_UID: u32 = 10_000;
const CURRENT_DATABASE_VERSION: i32 = 3;
const FLAG_SYSTEM: u32 = 1;
const FLAG_UPDATED_SYSTEM_APP: u32 = 1 << 7;
const PRIVATE_FLAG_PRIVILEGED: u32 = 1 << 3;
const PRIVATE_FLAG_OEM: u32 = 1 << 17;
const PRIVATE_FLAG_VENDOR: u32 = 1 << 18;
const PRIVATE_FLAG_PRODUCT: u32 = 1 << 19;
const PRIVATE_FLAG_SYSTEM_EXT: u32 = 1 << 21;
const PRIVATE_FLAG_ODM: u32 = 1 << 30;
const CERT_CAPABILITY_INSTALLED_DATA: u32 = 1;
const CERT_CAPABILITY_SHARED_USER_ID: u32 = 2;
const CERT_CAPABILITY_ROLLBACK: u32 = 8;

/// Boot class derived only from recovered Package-owned state and the partition fingerprint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageBootMode {
    /// Original Settings.readLPw returned false (no file or no start tag).
    FirstBoot,
    /// Valid Settings were recovered and the partition fingerprint is unchanged or unavailable.
    Existing,
    /// Valid Settings were recovered and the partition fingerprint changed.
    Ota,
}

/// Immutable host facts needed for PackageManager's boot transaction.
#[derive(Clone, Debug)]
pub struct PackageBootConfig {
    /// `/data/system`, which owns the Package resilient files.
    pub system_dir: PathBuf,
    /// Complete non-partial Android user list supplied by the User owner.
    pub user_ids: Vec<u32>,
    /// Current platform SDK.
    pub sdk_version: i32,
    /// Current Package settings schema version.
    pub database_version: i32,
    /// Current full build fingerprint.
    pub build_fingerprint: String,
    /// Current combined system-partition fingerprint.
    pub partition_fingerprint: String,
    /// Wall-clock timestamp applied to newly observed or upgraded packages.
    pub now_millis: i64,
}

impl PackageBootConfig {
    /// Creates Android 14 defaults while keeping product/user facts explicit.
    pub fn android(
        system_dir: impl Into<PathBuf>,
        user_ids: Vec<u32>,
        build_fingerprint: impl Into<String>,
        partition_fingerprint: impl Into<String>,
        now_millis: i64,
    ) -> Self {
        Self {
            system_dir: system_dir.into(),
            user_ids,
            sdk_version: CURRENT_API_LEVEL as i32,
            database_version: CURRENT_DATABASE_VERSION,
            build_fingerprint: build_fingerprint.into(),
            partition_fingerprint: partition_fingerprint.into(),
            now_millis,
        }
    }
}

/// A fully reconciled, not-yet-published Package boot transaction.
pub struct PreparedPackageBoot {
    config: PackageBootConfig,
    mode: PackageBootMode,
    permission_upgrade_from_pre_r: bool,
    settings: PackageSettingsRegistry,
    users: BTreeMap<u32, PackageUserStateRegistry>,
    manifests: PackageManifestRegistry,
    diagnostics: Vec<String>,
    removed_packages: Vec<String>,
    pending_system_package_removals: Vec<String>,
    rejected_data_paths: Vec<PathBuf>,
    scan_report: BootScanReport,
}

/// Reconciled live Settings, including the original non-fatal global IOException branch.
pub struct PackageBootState {
    /// First/existing/OTA classification used by reconciliation.
    pub mode: PackageBootMode,
    /// Whether the recovered Package database predates Android R for runtime-permission restore.
    permission_upgrade_from_pre_r: bool,
    /// Reconciled global Package settings; a caught write failure does not roll back live state.
    pub settings: PackageSettingsRegistry,
    /// Reconciled restrictions for every supplied user; any non-fatal write failure is reported
    /// in `user_persistence_warnings`, matching Settings' post-global best-effort writes.
    pub user_states: PackageUserStates,
    /// Active parsed manifests bound to the committed settings.
    pub manifests: PackageManifestRegistry,
    /// Non-fatal recovery and reconciliation details.
    pub diagnostics: Vec<String>,
    /// Settings removed because their authoritative code paths no longer exist.
    pub removed_packages: Vec<String>,
    /// Old ordinary system settings retained for the original asynchronous PMS cleanup task.
    /// These rows remain in `settings` and per-user restrictions until that task removes them.
    pub pending_system_package_removals: Vec<String>,
    /// Unknown `/data/app` candidates rejected by `SCAN_REQUIRE_KNOWN` semantics.
    pub rejected_data_paths: Vec<PathBuf>,
    /// This writeLPr's global file committed. Its deferred packages.list tail must use this
    /// exact result, not the success of later independent Settings or Permission operations.
    pub global_settings_written: bool,
    /// Non-fatal reserve-copy failure after the global main file became durable.
    pub settings_reserve_copy_error: Option<String>,
    /// Non-fatal fs-verity failure after the global main file became durable.
    pub settings_integrity_error: Option<String>,
    /// Non-fatal reserve/integrity warnings for per-user restrictions.
    pub user_persistence_warnings: Vec<String>,
    /// Exact boot scan encounter/provenance facts that produced this committed snapshot.
    pub scan_report: BootScanReport,
}

impl PackageBootState {
    /// Returns the pre-R upgrade fact captured before this boot committed the current SDK.
    pub fn permission_upgrade_from_pre_r(&self) -> bool {
        self.permission_upgrade_from_pre_r
    }
}

/// Stable boot failure category. No failed prepare result contains publishable authority state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageBootErrorKind {
    /// Resilient-file open or global-authority write failure.
    Persistence,
    /// Files existed but every recoverable copy failed structural validation.
    CorruptState,
    /// Candidate discovery or manifest parsing was incomplete.
    Scan,
    /// Scan results could not form one unambiguous Package snapshot.
    Reconcile,
    /// APK signature or lineage validation failed.
    Signing,
    /// appId, shared-user, or persisted ownership validation failed.
    Identity,
}

/// Package boot failure with the AOSP phase preserved.
#[derive(Debug)]
pub struct PackageBootError {
    kind: PackageBootErrorKind,
    message: String,
}

impl PackageBootError {
    /// Stable failure category for PackageManager boot policy.
    pub fn kind(&self) -> PackageBootErrorKind {
        self.kind
    }
}

impl fmt::Display for PackageBootError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "package boot {:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for PackageBootError {}

#[derive(Clone, Copy)]
enum Selection<'a> {
    Active {
        package: &'a ScannedPackage,
        preloaded: Option<&'a ScannedPackage>,
        promote_to_updated_system: bool,
    },
    RestoreSystem {
        package: &'a ScannedPackage,
    },
    NewSystem {
        package: &'a ScannedPackage,
    },
}

/// Immutable facts established before scan reconciliation begins.
///
/// The pre-R upgrade bit belongs to this same boot transaction as its recovered Settings version:
/// reconciliation advances that version to the current platform level before returning, so the
/// bit must travel with the original boot facts rather than be recomputed from the next snapshot.
struct PackageBootReconciliationContext {
    config: PackageBootConfig,
    mode: PackageBootMode,
    permission_upgrade_from_pre_r: bool,
}

impl<'a> Selection<'a> {
    fn package(self) -> &'a ScannedPackage {
        match self {
            Self::Active { package, .. }
            | Self::RestoreSystem { package }
            | Self::NewSystem { package } => package,
        }
    }
}

/// Reconciles PMS's completed scan with its recovered Settings, without publishing it.
///
/// Global Settings recovery and its Domain callbacks run exactly once at the PMS readLPw edge.
/// Retain that result (including discarded candidates); derived-file repair must not reread it.
/// `domain_set_ids` is the live DomainVerification allocator used only for a recovered setting
/// without a persisted `domainSetId`; an allocation error aborts the uncommitted boot transaction.
pub fn prepare_package_boot(
    config: PackageBootConfig,
    report: BootScanReport,
    domain_set_ids: &dyn PackageDomainSetIdSource,
    recovered: ReadOutcome<PackageSettingsRegistry>,
    read_succeeded: bool,
    users: BTreeMap<u32, PackageUserStateRegistry>,
    is_incremental_path: &dyn Fn(&str) -> bool,
) -> Result<PreparedPackageBoot, PackageBootError> {
    validate_config(&config)?;
    let mut diagnostics = recovered
        .discarded
        .iter()
        .map(|candidate| {
            format!(
                "discarded {:?} Package settings: {}",
                candidate.source, candidate.error
            )
        })
        .collect::<Vec<_>>();
    let (settings, mode, permission_upgrade_from_pre_r) = match recovered.value {
        Some(settings) => {
            let permission_upgrade_from_pre_r = settings
                .permission_upgrade_from_pre_r()
                .map_err(|error| boot_error(PackageBootErrorKind::CorruptState, error))?;
            let ota = settings
                .internal_version()
                .and_then(|version| version.partition_fingerprint)
                .filter(|fingerprint| !fingerprint.is_empty())
                .map_or(false, |fingerprint| fingerprint != config.partition_fingerprint);
            (
                settings,
                if !read_succeeded {
                    PackageBootMode::FirstBoot
                } else if ota {
                    PackageBootMode::Ota
                } else {
                    PackageBootMode::Existing
                },
                permission_upgrade_from_pre_r,
            )
        }
        None => {
            return Err(boot_error(
                PackageBootErrorKind::CorruptState,
                "Package readLPw omitted its retained Settings object",
            ))
        }
    };

    let unrecoverable_failures = report
        .failures()
        .iter()
        .filter(|failure| !is_recoverable_boot_scan_failure(&settings, failure))
        .collect::<Vec<_>>();
    for failure in report
        .failures()
        .iter()
        .filter(|failure| is_recoverable_boot_scan_failure(&settings, failure))
    {
        if let Some(module_name) = failure.apk_in_apex_module_name() {
            // API 34 does not turn a failed APK-in-APEX parse/add into a generic incomplete
            // system scan.  ApexManager retains the error so StagingManager can abort the
            // activated session and restore the previous APEX generation.
            diagnostics.push(format!(
                "APK-in-APEX candidate in active module {module_name:?} failed to scan; retaining the Package recovery error: {}",
                failure.message()
            ));
        } else if failure.source() != ScanSource::DataApp {
            diagnostics.push(format!(
                "Failed to scan {}: {}",
                failure.path().display(),
                failure.message()
            ));
        } else {
            diagnostics.push(format!(
                "updated-system data path {} failed to scan; restoring its verified preloaded half: {}",
                failure.path().display(),
                failure.message()
            ));
        }
    }
    if !unrecoverable_failures.is_empty() {
        let details = unrecoverable_failures
            .iter()
            .map(|failure| {
                format!(
                    "{} ({:?}): {}",
                    failure.path().display(),
                    failure.source(),
                    failure.message()
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        return Err(boot_error(
            PackageBootErrorKind::Scan,
            format!("boot scan was incomplete; refusing a destructive reconciliation: {details}"),
        ));
    }
    reconcile(
        PackageBootReconciliationContext {
            config,
            mode,
            permission_upgrade_from_pre_r,
        },
        settings,
        users,
        diagnostics,
        report,
        domain_set_ids,
        is_incremental_path,
    )
}

/// Settings.readLPw's user-restrictions loop, before any Package scan. A missing global
/// Settings file returns from readLPw before reading restrictions; only that case starts with
/// the original empty per-user package state. Existing Settings always take the real file path.
pub fn read_package_user_states(
    system_dir: &Path,
    user_ids: &[u32],
    settings: Option<&PackageSettingsRegistry>,
) -> Result<BTreeMap<u32, PackageUserStateRegistry>, PackageBootError> {
    let legacy_first_install_times = settings.into_iter()
        .flat_map(|settings| settings.packages())
        .filter_map(|(name, setting)| {
            (setting.legacy_first_install_time_millis() != 0)
                .then(|| (name.to_owned(), setting.legacy_first_install_time_millis()))
        }).collect::<BTreeMap<_, _>>();
    let mut users = BTreeMap::new();
    for &user_id in user_ids {
        if users.contains_key(&user_id) {
            return Err(boot_error(PackageBootErrorKind::Identity,
                format!("duplicate Android user {user_id}")));
        }
        let mut state = if settings.is_some() {
            let recovered = PackageUserStateRegistry::load_resilient(system_dir, user_id)
                .map_err(|error| boot_error(PackageBootErrorKind::Persistence, error.to_string()))?;
            #[cfg(target_os = "android")]
            for discarded in &recovered.discarded {
                log::warn!("discarded {:?} user {user_id} restrictions: {}",
                    discarded.source, discarded.error);
            }
            match recovered.value {
                Some(state) => state,
                None if recovered.discarded.is_empty() => PackageUserStateRegistry::default(),
                None => return Err(boot_error(PackageBootErrorKind::CorruptState,
                    format!("every resilient restrictions candidate for user {user_id} was corrupt"))),
            }
        } else {
            PackageUserStateRegistry::default()
        };
        // Apply the pre-OTA global first-install time to this user's existing zero-valued
        // entries before reading the next user, as readPackageRestrictionsLPr does.
        state.inherit_legacy_first_install_times(&legacy_first_install_times)
            .map_err(|error| boot_error(PackageBootErrorKind::Persistence,
                format!("migrate user {user_id} first-install-time: {error}")))?;
        users.insert(user_id, state);
    }
    Ok(users)
}

fn is_recoverable_updated_system_failure(
    settings: &PackageSettingsRegistry,
    failure: &ScanFailure,
) -> bool {
    failure.source() == ScanSource::DataApp
        && settings.packages().any(|(_, package)| {
            package.is_updated_system_app() && Path::new(package.code_path()) == failure.path()
        })
}

/// API-34 `InstallPackageHelper.installPackagesFromDir` records a failed APK-in-APEX parse/add
/// through `ApexManager.reportErrorWithApkInApex` and continues system boot.  This narrow case
/// is a complete scan result with an activation-recovery error, not an incomplete Package scan.
/// Ordinary system candidates fail independently; the framework package is checked after its
/// directory scan, exactly as InitAppsHelper does. Unknown data candidates remain outside this
/// system-partition batch and cannot silently enter a partial Settings reconciliation.
fn is_recoverable_boot_scan_failure(
    settings: &PackageSettingsRegistry,
    failure: &ScanFailure,
) -> bool {
    failure.apk_in_apex_module_name().is_some()
        || failure.source() != ScanSource::DataApp
        || is_recoverable_updated_system_failure(settings, failure)
}

fn reconcile(
    context: PackageBootReconciliationContext,
    settings: PackageSettingsRegistry,
    mut users: BTreeMap<u32, PackageUserStateRegistry>,
    mut diagnostics: Vec<String>,
    mut report: BootScanReport,
    domain_set_ids: &dyn PackageDomainSetIdSource,
    is_incremental_path: &dyn Fn(&str) -> bool,
) -> Result<PreparedPackageBoot, PackageBootError> {
    let PackageBootReconciliationContext {
        config,
        mode,
        permission_upgrade_from_pre_r,
    } = context;
    let mut grouped: BTreeMap<&str, Vec<&ScannedPackage>> = BTreeMap::new();
    for package in report.packages() {
        grouped
            .entry(&package.manifest().package_name)
            .or_default()
            .push(package);
    }
    if grouped.get("android").map_or(true, |packages| {
        packages.iter().all(|package| !is_system(package))
    }) {
        return Err(boot_error(
            PackageBootErrorKind::Scan,
            "framework package android was not scanned from a system partition",
        ));
    }

    let mut selections = BTreeMap::<String, Selection<'_>>::new();
    let mut later_system_selections = Vec::new();
    let mut rejected_data_paths = Vec::new();
    for (name, packages) in &grouped {
        let system = packages
            .iter()
            .copied()
            .filter(|package| is_system(package))
            .collect::<Vec<_>>();
        let data = packages
            .iter()
            .copied()
            .filter(|package| !is_system(package))
            .collect::<Vec<_>>();
        let existing = settings.package(name);
        if let Some(existing) = existing {
            let exact = packages
                .iter()
                .copied()
                .filter(|package| {
                    package.candidate().code_path() == Path::new(existing.code_path())
                })
                .collect::<Vec<_>>();
            if exact.len() > 1 {
                return Err(ambiguous(
                    name,
                    "more than one candidate matches the persisted path",
                ));
            }
            if existing.is_system()
                && !existing.is_updated_system_app()
                && !system.is_empty()
                && system.iter().all(|package| package.candidate().apex_module_name().is_none())
            {
                // An old Settings row is not an installed mPackages entry. Try each ordinary
                // system candidate at its scan slot; only a successful add makes later copies
                // duplicates, even when the old path was missing or failed verification.
                for (index, package) in system.iter().copied().enumerate() {
                    let selection = Selection::Active {
                        package,
                        preloaded: None,
                        promote_to_updated_system: false,
                    };
                    if index == 0 {
                        selections.insert((*name).to_owned(), selection);
                    } else {
                        later_system_selections.push(((*name).to_owned(), selection));
                    }
                }
            } else if existing.is_updated_system_app() {
                let preloaded = only_or_none(name, "preloaded system", &system)?;
                let active = exact.first().copied();
                match (active, preloaded) {
                    (Some(active), Some(preloaded))
                        if preloaded.manifest().version_code > active.manifest().version_code =>
                    {
                        selections.insert(
                            (*name).to_owned(),
                            Selection::RestoreSystem { package: preloaded },
                        );
                    }
                    (Some(active), Some(preloaded)) => {
                        selections.insert(
                            (*name).to_owned(),
                            Selection::Active {
                                package: active,
                                preloaded: Some(preloaded),
                                promote_to_updated_system: false,
                            },
                        );
                    }
                    (None, Some(preloaded)) => {
                        selections.insert(
                            (*name).to_owned(),
                            Selection::RestoreSystem { package: preloaded },
                        );
                    }
                    _ => {
                        return Err(boot_error(
                            PackageBootErrorKind::Reconcile,
                            format!(
                                "updated system package {name:?} lost its active or preloaded half"
                            ),
                        ))
                    }
                }
            } else if let Some(active) = exact.first().copied() {
                let new_preloaded = if !existing.is_system() && mode == PackageBootMode::Ota {
                    only_or_none(name, "new OTA system", &system)?
                } else {
                    None
                };
                selections.insert(
                    (*name).to_owned(),
                    Selection::Active {
                        package: active,
                        preloaded: new_preloaded,
                        promote_to_updated_system: new_preloaded.is_some(),
                    },
                );
            } else if mode == PackageBootMode::Ota && existing.is_system() {
                if let Some(system) = only_or_none(name, "relocated OTA system", &system)? {
                    selections.insert(
                        (*name).to_owned(),
                        Selection::Active {
                            package: system,
                            preloaded: None,
                            promote_to_updated_system: false,
                        },
                    );
                }
            }
            for package in data {
                if package.candidate().code_path() != Path::new(existing.code_path()) {
                    rejected_data_paths.push(package.candidate().code_path().to_owned());
                }
            }
        } else {
            // installPackagesFromDir/addForInitLI keeps the first accepted system package;
            // assertPackageIsValid rejects later names without deleting read-only code or
            // aborting boot. Preserve the scanner's phase/encounter order, not version order.
            // APK-in-APEX rejection additionally needs ApexManager's activation-error route;
            // retain its existing reconciliation boundary here rather than losing that signal.
            let first_system = if system
                .iter()
                .any(|package| package.candidate().apex_module_name().is_some())
            {
                only_or_none(name, "new system", &system)?
            } else {
                for package in system.iter().copied().skip(1) {
                    later_system_selections.push((
                        (*name).to_owned(),
                        Selection::NewSystem { package },
                    ));
                }
                system.first().copied()
            };
            if let Some(system) = first_system {
                selections.insert((*name).to_owned(), Selection::NewSystem { package: system });
            }
            rejected_data_paths.extend(
                data.into_iter()
                    .map(|package| package.candidate().code_path().to_owned()),
            );
        }
    }

    let mut next_settings = settings.clone();
    let mut ordered = selections.into_iter().collect::<Vec<_>>();
    ordered.extend(later_system_selections);
    ordered.sort_by_key(|(name, selection)| {
        (
            name != "android",
            report
                .packages()
                .iter()
                .position(|package| std::ptr::eq(package, selection.package()))
                .unwrap_or(usize::MAX),
        )
    });
    let mut manifests = PackageManifestRegistry::default();
    let mut rejected_system_paths = Vec::new();
    for (name, selection) in ordered {
        if manifests.package(&name).is_some() {
            diagnostics.push(format!(
                "Failed to scan {}: Application package {name} already installed. Skipping duplicate.",
                selection.package().candidate().code_path().display()
            ));
            continue;
        }
        let original = settings.package(&name);
        // AOSP catches PackageManagerException for one system candidate and continues the
        // directory. Keep that candidate's Settings/manifests mutations out of the next
        // snapshot if its scan fails after a partial update.
        let before_settings = next_settings.clone();
        let mut inserted_manifest = false;
        let candidate_result: Result<(), PackageBootError> = (|| {
        let restored_from_data = match selection {
            Selection::Active {
                package,
                preloaded,
                promote_to_updated_system,
            } => {
                let verified = collect_or_reuse_signing(package, original, &settings, mode,
                    config.sdk_version)?;
                let existing = original.ok_or_else(|| {
                    boot_error(
                        PackageBootErrorKind::Identity,
                        "active selection has no setting",
                    )
                })?;
                verify_existing_identity(&settings, existing, package.manifest(), &verified)?;
                let shared_name = effective_shared_name(&settings, existing)?;
                let mut pending = pending_setting(
                    package,
                    existing,
                    PendingSettingContext {
                        app_id: existing.app_id(),
                        shared_user_name: shared_name,
                        verified: &verified,
                        config: &config,
                        domain_set_ids,
                        system: is_system(package) || existing.is_system(),
                        updated_system: existing.is_updated_system_app()
                            || promote_to_updated_system,
                    },
                )?;
                if promote_to_updated_system {
                    pending.public_flags |= FLAG_SYSTEM | FLAG_UPDATED_SYSTEM_APP;
                    if let Some(preloaded) = preloaded {
                        pending.private_flags |= scan_private_flags(preloaded);
                    }
                }
                refresh_shared_user(
                    &mut next_settings,
                    shared_name,
                    existing.app_id(),
                    &verified,
                )?;
                next_settings.upsert_package(pending).map_err(|error| {
                    boot_error(PackageBootErrorKind::Identity, error.to_string())
                })?;
                if let Some(preloaded) = preloaded {
                    let preloaded_signing = verify(preloaded, config.sdk_version)?;
                    verify_signing_compatibility(
                        existing.current_signing_certificates(),
                        existing.past_signing_certificates(),
                        existing.past_signing_certificate_flags(),
                        &preloaded_signing,
                        CERT_CAPABILITY_INSTALLED_DATA,
                        &name,
                    )?;
                    let disabled = pending_setting(
                        preloaded,
                        existing,
                        PendingSettingContext {
                            app_id: existing.app_id(),
                            shared_user_name: shared_name,
                            verified: &preloaded_signing,
                            config: &config,
                            domain_set_ids,
                            system: true,
                            updated_system: false,
                        },
                    )?;
                    next_settings
                        .upsert_disabled_system_package(disabled)
                        .map_err(|error| {
                            boot_error(PackageBootErrorKind::Identity, error.to_string())
                        })?;
                }
                None
            }
            Selection::RestoreSystem { package } => {
                let active = original.ok_or_else(|| {
                    boot_error(
                        PackageBootErrorKind::Identity,
                        "restore selection has no setting",
                    )
                })?;
                let disabled = settings.disabled_system_package(&name).ok_or_else(|| {
                    boot_error(
                        PackageBootErrorKind::Identity,
                        format!("updated package {name:?} has no disabled setting"),
                    )
                })?;
                let verified = collect_or_reuse_signing(package, Some(disabled), &settings, mode,
                    config.sdk_version)?;
                verify_signing_compatibility(
                    active.current_signing_certificates(),
                    active.past_signing_certificates(),
                    active.past_signing_certificate_flags(),
                    &verified,
                    CERT_CAPABILITY_INSTALLED_DATA,
                    &name,
                )?;
                let shared_name = effective_shared_name(&settings, active)?;
                verify_manifest_shared_user(package.manifest(), shared_name, &name)?;
                verify_shared_user_signing(&settings, shared_name, &verified, active.name())?;
                refresh_shared_user(
                    &mut next_settings,
                    shared_name,
                    disabled.app_id(),
                    &verified,
                )?;
                let pending = pending_setting(
                    package,
                    disabled,
                    PendingSettingContext {
                        app_id: disabled.app_id(),
                        shared_user_name: shared_name,
                        verified: &verified,
                        config: &config,
                        domain_set_ids,
                        system: true,
                        updated_system: false,
                    },
                )?;
                next_settings
                    .restore_disabled_system_package(pending)
                    .map_err(|error| {
                        boot_error(PackageBootErrorKind::Identity, error.to_string())
                    })?;
                Some(active.code_path())
            }
            Selection::NewSystem { package } => {
                let verified = verify(package, config.sdk_version)?;
                let shared_name = effective_manifest_shared_name(package.manifest());
                let app_id = if let Some(shared_name) = shared_name {
                    if let Some(shared) = next_settings.shared_user(shared_name) {
                        verify_signing_compatibility(
                            shared.current_signing_certificates(),
                            shared.past_signing_certificates(),
                            shared.past_signing_certificate_flags(),
                            &verified,
                            CERT_CAPABILITY_SHARED_USER_ID,
                            &name,
                        )?;
                        shared.app_id()
                    } else {
                        match platform_shared_user_app_id(shared_name) {
                            Some(app_id) => app_id,
                            None => next_settings
                                .first_available_app_id(FIRST_APPLICATION_UID)
                                .ok_or_else(|| {
                                    boot_error(
                                        PackageBootErrorKind::Identity,
                                        "application appId space is full",
                                    )
                                })?,
                        }
                    }
                } else {
                    next_settings
                        .first_available_app_id(FIRST_APPLICATION_UID)
                        .ok_or_else(|| {
                            boot_error(
                                PackageBootErrorKind::Identity,
                                "application appId space is full",
                            )
                        })?
                };
                refresh_shared_user(&mut next_settings, shared_name, app_id, &verified)?;
                let pending = pending_setting(
                    package,
                    &empty_setting_basis(&name, package.candidate().code_path(), app_id),
                    PendingSettingContext {
                        app_id,
                        shared_user_name: shared_name,
                        verified: &verified,
                        config: &config,
                        domain_set_ids,
                        system: true,
                        updated_system: false,
                    },
                )?;
                next_settings.upsert_package(pending).map_err(|error| {
                    boot_error(PackageBootErrorKind::Identity, error.to_string())
                })?;
                None
            }
        };
        manifests.insert(selection.package().shared_manifest()).map_err(|error| {
            boot_error(PackageBootErrorKind::Reconcile, error.to_string())
        })?;
        inserted_manifest = true;
        if let Some(path) = restored_from_data {
            diagnostics.push(format!("restored preloaded package {name:?}; obsolete data path {path}"));
        }
        // InstallPackageHelper.commitReconciledScanResultLocked sets progress only after the
        // accepted setting has been committed. Reuse IncrementalManager's path predicate;
        // parsed-package presence or the absence of a callback is not a non-incremental fact.
        if !is_incremental_path(next_settings.package(&name).ok_or_else(||
            boot_error(PackageBootErrorKind::Identity, "accepted scan lost its setting"))?.code_path()) {
            next_settings.set_package_loading_progress(&name, 1.0).map_err(|error|
                boot_error(PackageBootErrorKind::Identity, error))?;
        }
        Ok(())
        })();
        if let Err(error) = candidate_result {
            if name != "android"
                && is_system(selection.package())
                && matches!(error.kind(), PackageBootErrorKind::Signing | PackageBootErrorKind::Identity)
            {
                next_settings = before_settings;
                // This candidate added only its own entry to the private boot index.
                // Retire that entry without cloning all previously scanned manifests.
                if inserted_manifest {
                    drop(manifests.remove(&selection.package().manifest().package_name));
                }
                let path = selection.package().candidate().code_path().to_owned();
                diagnostics.push(format!("Failed to scan {}: {error}", path.display()));
                rejected_system_paths.push((path, error.to_string()));
                continue;
            }
            return Err(error);
        }
    }
    // Prune only after every scanned selection has joined the next snapshot. This preserves a
    // persisted shared-user's signer/appId authority when its last old member is replaced by a
    // differently named member in the same OTA reconciliation. `remove_package` then drops only
    // shared users that truly have no active or disabled-system members in the final snapshot.
    let mut removed_packages = settings
        .packages()
        .filter(|(name, _)| manifests.package(name).is_none())
        .map(|(name, _)| name.to_owned())
        .collect::<Vec<_>>();
    removed_packages.sort();
    let mut pending_system_package_removals = settings
        .packages_in_array_map_order()
        .filter(|(name, setting)| {
            manifests.package(name).is_none()
                && setting.is_system()
                && !setting.is_updated_system_app()
                && settings.disabled_system_package(name).is_none()
        })
        .map(|(name, _)| name.to_owned())
        .collect::<Vec<_>>();
    // prepareSystemPackageCleanUp walks the Settings ArrayMap backwards, not name order.
    pending_system_package_removals.reverse();
    removed_packages.retain(|name| !pending_system_package_removals.contains(name));
    for name in &removed_packages {
        next_settings.remove_disabled_system_package(name);
        next_settings.remove_package(name);
        for user in users.values_mut() {
            user.remove_state(name);
        }
    }
    let orphaned_disabled = next_settings.disabled_system_packages()
        .filter_map(|(name, _)| next_settings.package(name)
            .map_or(true, |active| !active.is_updated_system_app())
            .then(|| name.to_owned()))
        .collect::<Vec<_>>();
    for name in orphaned_disabled {
        next_settings.remove_disabled_system_package(&name);
    }
    if manifests.package("android").is_none() {
        return Err(boot_error(
            PackageBootErrorKind::Reconcile,
            "reconciliation did not publish the framework package",
        ));
    }
    next_settings.set_internal_version(&PackageVersionInfo {
        sdk_version: config.sdk_version,
        database_version: config.database_version,
        build_fingerprint: Some(config.build_fingerprint.clone()),
        partition_fingerprint: Some(config.partition_fingerprint.clone()),
    });

    let mut encoded = Vec::new();
    next_settings
        .write_abx(&mut encoded)
        .map_err(|error| boot_error(PackageBootErrorKind::Reconcile, error.to_string()))?;
    for (&user_id, state) in &users {
        encoded.clear();
        state.write_abx(&mut encoded).map_err(|error| {
            boot_error(
                PackageBootErrorKind::Reconcile,
                format!("serialize user {user_id} restrictions: {error}"),
            )
        })?;
    }
    for (path, message) in rejected_system_paths {
        report.reject_scanned_package(&path, message);
    }
    rejected_data_paths.sort();
    rejected_data_paths.dedup();
    Ok(PreparedPackageBoot {
        config,
        mode,
        permission_upgrade_from_pre_r,
        settings: next_settings,
        users,
        manifests,
        diagnostics,
        removed_packages,
        pending_system_package_removals,
        rejected_data_paths,
        scan_report: report,
    })
}

impl PreparedPackageBoot {
    /// First/existing/OTA classification established before any durable write.
    pub fn mode(&self) -> PackageBootMode {
        self.mode
    }

    /// Validated next Settings snapshot, before the durable Package write.
    pub fn settings(&self) -> &PackageSettingsRegistry {
        &self.settings
    }

    /// Same reconciled per-user settings consumed by boot AppData before durable publication.
    pub fn user_states(&self) -> &BTreeMap<u32, PackageUserStateRegistry> {
        &self.users
    }

    /// Captured system-package cleanup order; the corresponding old Settings rows still exist.
    pub fn pending_system_package_removals(&self) -> &[String] {
        &self.pending_system_package_removals
    }

    /// Checks the completed scan without treating unscanned rows awaiting Handler cleanup as
    /// active packages. No alternate Settings authority or recovery read is created.
    pub fn is_scan_reconciled(&self) -> bool {
        let scan = self.scan_report.reconcile(&self.settings);
        scan.active_manifests().len() + self.pending_system_package_removals.len()
            == self.settings.len()
            && scan.disabled_system_manifests().len()
                == self.settings.disabled_system_package_count()
            && scan.active_manifests().package("android").is_some()
            && scan.missing_settings_paths().len() == self.pending_system_package_removals.len()
            && scan.missing_settings_paths().iter().all(|path|
                self.pending_system_package_removals.iter().any(|name| name == path.package_name()))
            && scan.missing_disabled_system_paths().is_empty()
            && scan.inconsistent_updated_system_packages().is_empty()
            && scan.new_system_packages().is_empty()
            && scan.unexpected_system_paths().is_empty()
            && scan.rejected_data_packages().is_empty()
            && scan.duplicate_active_packages().is_empty()
            && scan.active_manifests().packages().all(|(name, manifest)|
                self.settings.package(name).map_or(false, |setting|
                    setting.version_code() == manifest.version_code))
            && scan.disabled_system_manifests().packages().all(|(name, manifest)|
                self.settings.disabled_system_package(name).map_or(false, |setting|
                    setting.version_code() == manifest.version_code))
    }

    /// Apply shared-library runtime files and user effects to the same uncommitted Settings.
    pub fn update_shared_libraries(
        &mut self,
        libraries: &mut super::shared_libraries::SharedLibraryRegistry,
        scan_order: &[String],
    ) -> Result<(), super::shared_libraries::SharedLibraryError> {
        libraries.update_boot_shared_libraries(
            scan_order, &mut self.settings, &self.config.user_ids, &mut self.users,
        )
    }

    /// Original completed scan, available before AppData effects and Settings publication.
    pub fn scan_report(&self) -> &BootScanReport {
        &self.scan_report
    }

    /// Active manifests selected by the same uncommitted reconciliation.
    pub fn manifests(&self) -> &PackageManifestRegistry {
        &self.manifests
    }

    /// Durably writes the already validated transaction and returns publishable state.
    pub fn commit(self) -> Result<PackageBootState, PackageBootError> {
        self.commit_inner(None, |error| {
            #[cfg(target_os = "android")]
            log::error!("Unable to write package manager settings, current changes will be lost at reboot: {error}");
            #[cfg(not(target_os = "android"))]
            eprintln!("Unable to write package manager settings, current changes will be lost at reboot: {error}");
            Ok(())
        })
    }

    /// Durably writes first-boot/OTA Package settings with DomainVerification's immutable
    /// participant snapshot in the same outer transaction.
    pub fn commit_with_domain_verification(
        self,
        fragments: &PackageDomainVerificationSettingsFragments,
    ) -> Result<PackageBootState, PackageBootError> {
        self.commit_inner(Some(fragments), |error| {
            #[cfg(target_os = "android")]
            log::error!("Unable to write package manager settings, current changes will be lost at reboot: {error}");
            #[cfg(not(target_os = "android"))]
            eprintln!("Unable to write package manager settings, current changes will be lost at reboot: {error}");
            Ok(())
        })
    }

    /// Original system-server report, including a same-owner unchecked report completion.
    pub fn commit_reported_with_domain_verification<E>(
        self, fragments: &PackageDomainVerificationSettingsFragments,
        report: impl Fn(&std::io::Error) -> Result<(), E>,
    ) -> Result<PackageBootState, E> {
        self.commit_inner(Some(fragments), report)
    }

    fn commit_inner<E>(
        self,
        domain_verification: Option<&PackageDomainVerificationSettingsFragments>,
        report: impl Fn(&std::io::Error) -> Result<(), E>,
    ) -> Result<PackageBootState, E> {
        // API-34 Settings.writeLPr() makes packages.xml durable first. Derived packages.list and
        // per-user restrictions follow it, so a power loss can always recover from the global
        // authority instead of leaving user files that falsely resemble an earlier first boot.
        let settings_outcome = match self.settings.write_fallibly_reported_with_domain_verification(
            &self.config.system_dir, domain_verification, report) {
            Ok(outcome) => Some(outcome),
            Err(super::resilient::ReportedWriteError::Io(_)) => None,
            Err(super::resilient::ReportedWriteError::Report(error)) => return Err(error),
        };
        let mut user_warnings = Vec::new();
        // Settings.writeLPr catches IOException and returns without any derived write tail.
        for (&user_id, state) in self.users.iter().filter(|_| settings_outcome.is_some()) {
            match state.write_resilient(&self.config.system_dir, user_id) {
                Ok(outcome) => {
                    if let Some(error) = outcome.reserve_copy_error {
                        user_warnings.push(format!("user {user_id} reserve copy: {error}"));
                    }
                    if let Some(error) = outcome.integrity_error {
                        user_warnings.push(format!("user {user_id} integrity: {error}"));
                    }
                }
                Err(error) => {
                    // Settings.writePackageRestrictions catches/logs I/O failures after the
                    // global file is committed. The old/missing user file remains recoverable.
                    user_warnings.push(format!("write user {user_id} restrictions: {error}"));
                }
            }
        }
        let mut user_states = PackageUserStates::default();
        for (user_id, state) in self.users {
            user_states.insert(user_id, state);
        }
        Ok(PackageBootState {
            mode: self.mode,
            permission_upgrade_from_pre_r: self.permission_upgrade_from_pre_r,
            settings: self.settings,
            user_states,
            manifests: self.manifests,
            diagnostics: self.diagnostics,
            removed_packages: self.removed_packages,
            pending_system_package_removals: self.pending_system_package_removals,
            rejected_data_paths: self.rejected_data_paths,
            global_settings_written: settings_outcome.is_some(),
            settings_reserve_copy_error: settings_outcome.as_ref().and_then(|outcome| outcome.reserve_copy_error.clone()),
            settings_integrity_error: settings_outcome.and_then(|outcome| outcome.integrity_error),
            user_persistence_warnings: user_warnings,
            scan_report: self.scan_report,
        })
    }
}

fn verify(
    package: &ScannedPackage,
    sdk_version: i32,
) -> Result<VerifiedPackageSigning, PackageBootError> {
    let sdk = u32::try_from(sdk_version).map_err(|_| {
        boot_error(
            PackageBootErrorKind::Identity,
            "negative platform SDK version",
        )
    })?;
    // InstallPackageHelper scans PARSE_IS_SYSTEM_DIR APKs from verified partitions with
    // skipVerify=true: authenticate the signing block/certificates while partition integrity
    // covers the APK contents. Data APKs still require full protected-content verification.
    let verified = if package.candidate().source() == ScanSource::DataApp {
        verify_package_signing(package.candidate().code_path(), sdk)
    } else {
        collect_system_package_signing(package.candidate().code_path(), sdk)
    }
    .map_err(|error| boot_error(PackageBootErrorKind::Signing, error.to_string()))?;
    enforce_min_signing_scheme(package, &verified)?;
    Ok(verified)
}

fn enforce_min_signing_scheme(
    package: &ScannedPackage,
    verified: &VerifiedPackageSigning,
) -> Result<(), PackageBootError> {
    let minimum = if package.manifest().target_sdk_version >= 30
        || package.manifest().static_shared_library
    {
        2
    } else {
        1
    };
    if verified.schemes().iter().any(|scheme| {
        let version = match scheme {
            ApkSignatureScheme::V1 => 1,
            ApkSignatureScheme::V2 => 2,
            ApkSignatureScheme::V3 => 3,
        };
        version < minimum
    }) {
        return Err(boot_error(
            PackageBootErrorKind::Signing,
            format!(
                "package {:?} uses an APK signing scheme below v{minimum}",
                package.manifest().package_name
            ),
        ));
    }
    Ok(())
}

/// AOSP ScanPackageUtils.collectCertificatesLI only reuses a persisted SigningDetails when
/// the same path and APK timestamp were scanned, signatures and scheme are present, and neither
/// legacy signature repair is pending. System OTA scan forces collection even for a cache hit.
pub(crate) fn can_reuse_cached_signing(
    package: &ScannedPackage,
    setting: &PackageSettingRecord,
    settings: &PackageSettingsRegistry,
    system_upgrade: bool,
) -> bool {
    let Some(version) = settings.internal_version() else {
        return false;
    };
    let pre_nmr1_upgrade = system_upgrade && version.sdk_version < 25;
    !system_upgrade
        && version.database_version >= 3
        && Path::new(setting.code_path()) == package.candidate().code_path()
        && setting.modified_time_millis() == package.modified_time_millis(pre_nmr1_upgrade)
        && !setting.current_signing_certificates().is_empty()
        && (1..=3).contains(&setting.signing_scheme_version())
}

/// Fast publication must also preserve the PackageSetting/shared-user identity that AOSP
/// validates while scanning, even if the APK's certificate cache itself is reusable.
#[cfg(target_os = "android")]
pub fn can_reuse_cached_scan_identity(
    package: &ScannedPackage,
    setting: &PackageSettingRecord,
    settings: &PackageSettingsRegistry,
) -> bool {
    if !can_reuse_cached_signing(package, setting, settings, false) {
        return false;
    }
    cached_package_signing(setting, package.manifest())
        .ok()
        .and_then(|signing| {
            enforce_min_signing_scheme(package, &signing).ok()?;
            verify_existing_identity(settings, setting, package.manifest(), &signing).ok()
        })
        .is_some()
}

fn collect_or_reuse_signing(
    package: &ScannedPackage,
    setting: Option<&PackageSettingRecord>,
    settings: &PackageSettingsRegistry,
    mode: PackageBootMode,
    sdk_version: i32,
) -> Result<VerifiedPackageSigning, PackageBootError> {
    if let Some(setting) = setting.filter(|setting| can_reuse_cached_signing(
        package, setting, settings, mode == PackageBootMode::Ota && is_system(package),
    )) {
        let cached = cached_package_signing(setting, package.manifest())
            .map_err(|error| boot_error(PackageBootErrorKind::Signing, error.to_string()))?;
        enforce_min_signing_scheme(package, &cached)?;
        return Ok(cached);
    }
    verify(package, sdk_version)
}

fn verify_existing_identity(
    settings: &PackageSettingsRegistry,
    existing: &PackageSettingRecord,
    manifest: &PackageManifest,
    verified: &VerifiedPackageSigning,
) -> Result<(), PackageBootError> {
    let shared_name = effective_shared_name(settings, existing)?;
    verify_manifest_shared_user(manifest, shared_name, existing.name())?;
    verify_signing_compatibility(
        existing.current_signing_certificates(),
        existing.past_signing_certificates(),
        existing.past_signing_certificate_flags(),
        verified,
        CERT_CAPABILITY_INSTALLED_DATA,
        existing.name(),
    )?;
    verify_shared_user_signing(settings, shared_name, verified, existing.name())
}

fn verify_shared_user_signing(
    settings: &PackageSettingsRegistry,
    shared_name: Option<&str>,
    verified: &VerifiedPackageSigning,
    package_name: &str,
) -> Result<(), PackageBootError> {
    if let Some(shared_name) = shared_name {
        let shared = settings.shared_user(shared_name).ok_or_else(|| {
            boot_error(
                PackageBootErrorKind::Identity,
                format!("package {package_name:?} references missing shared-user {shared_name:?}"),
            )
        })?;
        verify_signing_compatibility(
            shared.current_signing_certificates(),
            shared.past_signing_certificates(),
            shared.past_signing_certificate_flags(),
            verified,
            CERT_CAPABILITY_SHARED_USER_ID,
            package_name,
        )?;
    }
    Ok(())
}

fn verify_signing_compatibility(
    current: &[CertificateBytes],
    past: &[CertificateBytes],
    past_flags: &[u32],
    incoming: &VerifiedPackageSigning,
    capability: u32,
    package_name: &str,
) -> Result<(), PackageBootError> {
    let incoming_current = incoming.current_signing_certificates();
    if signer_sets_match(current, incoming_current) {
        return Ok(());
    }
    if current.len() == 1 && incoming_current.len() == 1 {
        if incoming.proof_of_rotation().map_or(false, |lineage| {
            current.iter().all(|signer| {
                lineage.iter().any(|item| {
                    item.certificate_der() == signer.as_slice() && item.flags() & capability != 0
                })
            })
        }) {
            return Ok(());
        }
        if past.len() == past_flags.len()
            && incoming_current.iter().all(|signer| {
                past.iter()
                    .zip(past_flags)
                    .any(|(old, flags)| old == signer && flags & CERT_CAPABILITY_ROLLBACK != 0)
            })
        {
            return Ok(());
        }
    }
    Err(boot_error(
        PackageBootErrorKind::Signing,
        format!("package {package_name:?} signing identity is incompatible with persisted state"),
    ))
}

fn refresh_shared_user(
    settings: &mut PackageSettingsRegistry,
    shared_name: Option<&str>,
    app_id: u32,
    verified: &VerifiedPackageSigning,
) -> Result<(), PackageBootError> {
    let Some(shared_name) = shared_name else {
        return Ok(());
    };
    if let Some(existing) = settings.shared_user(shared_name) {
        let incoming_current = verified.current_signing_certificates();
        let incoming_descends_from_existing =
            verified.proof_of_rotation().map_or(false, |lineage| {
                existing
                    .current_signing_certificates()
                    .iter()
                    .all(|signer| {
                        lineage
                            .iter()
                            .any(|item| item.certificate_der() == signer.as_slice())
                    })
            });
        if !signer_sets_match(existing.current_signing_certificates(), incoming_current)
            && !incoming_descends_from_existing
        {
            // A rollback/member still signed by an older shared key must not roll the shared-user
            // authority backward and invalidate already-rotated members.
            return Ok(());
        }
    }
    let signing = match settings.shared_user(shared_name) {
        Some(existing)
            if verified.proof_of_rotation().is_none()
                && signer_sets_match(
                    existing.current_signing_certificates(),
                    verified.current_signing_certificates(),
                ) =>
        {
            (
                existing.signing_scheme_version(),
                existing.current_signing_certificates().to_vec(),
                existing.past_signing_certificates().to_vec(),
                existing.past_signing_certificate_flags().to_vec(),
            )
        }
        _ => signing_fields(verified),
    };
    settings
        .upsert_shared_user(PendingSharedUserSetting {
            name: shared_name.to_owned(),
            app_id,
            signing_scheme_version: signing.0,
            current_signers: signing.1,
            past_signers: signing.2,
            past_signer_flags: signing.3,
        })
        .map_err(|error| boot_error(PackageBootErrorKind::Identity, error.to_string()))
}

struct PendingSettingContext<'a> {
    app_id: u32,
    shared_user_name: Option<&'a str>,
    verified: &'a VerifiedPackageSigning,
    config: &'a PackageBootConfig,
    domain_set_ids: &'a dyn PackageDomainSetIdSource,
    system: bool,
    updated_system: bool,
}

fn pending_setting(
    package: &ScannedPackage,
    basis: &PackageSettingRecord,
    context: PendingSettingContext<'_>,
) -> Result<PendingPackageSetting, PackageBootError> {
    let signing = if context.verified.proof_of_rotation().is_none()
        && signer_sets_match(
            basis.current_signing_certificates(),
            context.verified.current_signing_certificates(),
        ) {
        (
            basis.signing_scheme_version(),
            basis.current_signing_certificates().to_vec(),
            basis.past_signing_certificates().to_vec(),
            basis.past_signing_certificate_flags().to_vec(),
        )
    } else {
        signing_fields(context.verified)
    };
    Ok(PendingPackageSetting {
        name: package.manifest().package_name.clone(),
        code_path: package
            .candidate()
            .code_path()
            .to_string_lossy()
            .into_owned(),
        // `ScanPackageUtils` replaces the persisted PackageSetting value with the parsed
        // package's volume UUID on every successful boot scan.
        volume_uuid: package.candidate().volume_uuid().map(str::to_owned),
        app_id: context.app_id,
        shared_user_name: context.shared_user_name.map(str::to_owned),
        public_flags: boot_public_flags(
            package.manifest(),
            basis.public_flags(),
            context.system,
            context.updated_system,
        ),
        private_flags: boot_private_flags(
            package.manifest(),
            basis.private_flags(),
            scan_private_flags(package),
        ),
        version_code: package.manifest().version_code,
        installer_package: basis.installer_package().map(str::to_owned),
        initiating_package: basis.initiating_package().map(str::to_owned),
        update_owner_package: basis.update_owner_package().map(str::to_owned),
        force_queryable_override: package.manifest().force_queryable,
        uses_sdk_libraries: package
            .manifest()
            .uses_sdk_libraries
            .iter()
            .map(|library| VersionedLibrarySetting::new(&library.name, library.version))
            .collect(),
        uses_static_libraries: package
            .manifest()
            .uses_static_libraries
            .iter()
            .map(|library| VersionedLibrarySetting::new(&library.name, library.version))
            .collect(),
        signing_scheme_version: signing.0,
        current_signers: signing.1,
        past_signers: signing.2,
        past_signer_flags: signing.3,
        modified_time_millis: package.modified_time_millis(false),
        legacy_first_install_time_millis: basis.legacy_first_install_time_millis(),
        update_time_millis: if basis.version_code() == package.manifest().version_code {
            basis.last_update_time_millis()
        } else {
            context.config.now_millis
        },
        domain_set_id: match basis.domain_set_id() {
            Some(value) if !value.is_empty() => value.to_owned(),
            None | Some(_) => context.domain_set_ids.generate_new_id().map_err(|error| {
                boot_error(
                    PackageBootErrorKind::Reconcile,
                    format!("allocate DomainVerification domainSetId: {error}"),
                )
            })?,
        },
    })
}

fn empty_setting_basis(name: &str, path: &Path, app_id: u32) -> PackageSettingRecord {
    // This private constructor surrogate is only used to feed defaults into `pending_setting`.
    // The record never enters Package authority or persistence.
    PackageSettingRecord::boot_basis(name, path.to_string_lossy(), app_id)
}

fn effective_shared_name<'a>(
    settings: &'a PackageSettingsRegistry,
    package: &PackageSettingRecord,
) -> Result<Option<&'a str>, PackageBootError> {
    if !package.has_shared_user() {
        return Ok(None);
    }
    settings
        .shared_user_name(package.app_id())
        .map(Some)
        .ok_or_else(|| {
            boot_error(
                PackageBootErrorKind::Identity,
                format!(
                    "package {:?} has shared appId {} without a shared-user owner",
                    package.name(),
                    package.app_id()
                ),
            )
        })
}

fn effective_manifest_shared_name(manifest: &PackageManifest) -> Option<&str> {
    if manifest.shared_user_max_sdk_version != 0
        && manifest.shared_user_max_sdk_version < CURRENT_API_LEVEL as i32
    {
        None
    } else {
        manifest.shared_user_id.as_deref()
    }
}

fn verify_manifest_shared_user(
    manifest: &PackageManifest,
    persisted: Option<&str>,
    package_name: &str,
) -> Result<(), PackageBootError> {
    if effective_manifest_shared_name(manifest) == persisted {
        Ok(())
    } else {
        Err(boot_error(
            PackageBootErrorKind::Identity,
            format!("package {package_name:?} attempted to change shared-user ownership at boot"),
        ))
    }
}

fn signing_fields(
    verified: &VerifiedPackageSigning,
) -> (i32, Vec<CertificateBytes>, Vec<CertificateBytes>, Vec<u32>) {
    let scheme = verified
        .schemes()
        .iter()
        .copied()
        .map(|scheme| match scheme {
            ApkSignatureScheme::V1 => 1,
            ApkSignatureScheme::V2 => 2,
            ApkSignatureScheme::V3 => 3,
        })
        .max()
        .unwrap_or(0);
    let (past, flags) = verified.proof_of_rotation().map_or_else(
        || (Vec::new(), Vec::new()),
        |lineage| {
            (
                lineage
                    .iter()
                    .map(|item| item.shared_certificate_der())
                    .collect(),
                lineage.iter().map(|item| item.flags()).collect(),
            )
        },
    );
    (
        scheme,
        verified.current_signing_certificates().to_vec(),
        past,
        flags,
    )
}

fn signer_sets_match(left: &[CertificateBytes], right: &[CertificateBytes]) -> bool {
    !left.is_empty()
        && left.len() == right.len()
        && left.iter().all(|signer| right.contains(signer))
        && right.iter().all(|signer| left.contains(signer))
}

fn scan_private_flags(package: &ScannedPackage) -> u32 {
    let privileged = matches!(
        package.candidate().source(),
        ScanSource::Framework | ScanSource::PrivilegedApp
    );
    let partition = match package.candidate().partition() {
        Some(PartitionKind::Vendor) => PRIVATE_FLAG_VENDOR,
        Some(PartitionKind::Odm) => PRIVATE_FLAG_ODM,
        Some(PartitionKind::Oem) => PRIVATE_FLAG_OEM,
        Some(PartitionKind::Product) => PRIVATE_FLAG_PRODUCT,
        Some(PartitionKind::SystemExt) => PRIVATE_FLAG_SYSTEM_EXT,
        Some(PartitionKind::System) | None => 0,
    };
    partition
        | if privileged {
            PRIVATE_FLAG_PRIVILEGED
        } else {
            0
        }
}

fn is_system(package: &ScannedPackage) -> bool {
    package.candidate().source() != ScanSource::DataApp
}

fn only_or_none<'a>(
    package_name: &str,
    role: &str,
    values: &[&'a ScannedPackage],
) -> Result<Option<&'a ScannedPackage>, PackageBootError> {
    match values {
        [] => Ok(None),
        [value] => Ok(Some(*value)),
        _ => Err(ambiguous(
            package_name,
            &format!("more than one {role} candidate"),
        )),
    }
}

fn ambiguous(package_name: &str, detail: &str) -> PackageBootError {
    boot_error(
        PackageBootErrorKind::Reconcile,
        format!("ambiguous boot package {package_name:?}: {detail}"),
    )
}

fn validate_config(config: &PackageBootConfig) -> Result<(), PackageBootError> {
    if !config.system_dir.is_absolute() {
        return Err(boot_error(
            PackageBootErrorKind::Identity,
            "Package boot paths must be absolute",
        ));
    }
    if config.sdk_version <= 0
        || config.database_version <= 0
        || config.build_fingerprint.is_empty()
        || config.partition_fingerprint.is_empty()
        || config.now_millis < 0
    {
        return Err(boot_error(
            PackageBootErrorKind::Identity,
            "Package boot version/fingerprint/time facts are invalid",
        ));
    }
    Ok(())
}

fn boot_error(kind: PackageBootErrorKind, message: impl Into<String>) -> PackageBootError {
    PackageBootError {
        kind,
        message: message.into(),
    }
}
