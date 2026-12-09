// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Boot-time APK discovery and read-only reconciliation for the Package owner.
//!
//! Directory ordering follows Android 14 `InitAppsHelper`: overlays are visited in reverse
//! partition order, then the framework directory, then each partition's `priv-app` and `app`
//! directories, followed by `/data/app`.  This module deliberately stops before install commit;
//! signature, version, permission, shared-library, and data ownership checks remain prerequisites
//! for a mutating package transaction.

use super::manifest::{ManifestError, PackageManifest, PackageManifestRegistry};
use super::settings::PackageSettingsRegistry;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;
use std::fs;
use std::path::{Path, PathBuf};
use std::os::unix::ffi::OsStrExt;

pub use native_framework::native_package_partitions::PartitionKind;

/// Active APEX mount facts supplied by the existing apexd authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActiveApex {
    module_name: String,
    mount_path: PathBuf,
    preinstalled_path: PathBuf,
    is_factory: bool,
    active_changed: bool,
}

impl ActiveApex {
    /// Creates one active APEX scan input. All paths must be absolute.
    pub fn new(
        module_name: impl Into<String>,
        mount_path: impl Into<PathBuf>,
        preinstalled_path: impl Into<PathBuf>,
        is_factory: bool,
        active_changed: bool,
    ) -> Self {
        Self {
            module_name: module_name.into(),
            mount_path: mount_path.into(),
            preinstalled_path: preinstalled_path.into(),
            is_factory,
            active_changed,
        }
    }

    /// apexd module name used for `/apex/<module-name>`.
    pub fn module_name(&self) -> &str {
        &self.module_name
    }

    /// Active APEX mount directory.
    pub fn mount_path(&self) -> &Path {
        &self.mount_path
    }

    /// Original APEX file used to inherit its system partition policy.
    pub fn preinstalled_path(&self) -> &Path {
        &self.preinstalled_path
    }

    /// Whether this is the factory APEX rather than a data update.
    pub fn is_factory(&self) -> bool {
        self.is_factory
    }

    /// Whether apexd activated a different APEX during this boot.
    pub fn active_changed(&self) -> bool {
        self.active_changed
    }
}

/// AOSP scan phase associated with one candidate path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScanSource {
    /// Runtime resource overlay directory, visited before normal applications.
    Overlay,
    /// `/system/framework`, including the mandatory `android` package.
    Framework,
    /// A partition's `priv-app` directory.
    PrivilegedApp,
    /// A partition's `app` directory.
    App,
    /// `/data/app`, subject to `SCAN_REQUIRE_KNOWN` reconciliation.
    DataApp,
}

/// One first-level file or directory submitted by Android's boot package scanner.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScanCandidate {
    code_path: PathBuf,
    volume_uuid: Option<String>,
    source: ScanSource,
    partition: Option<PartitionKind>,
    apex_module_name: Option<String>,
    apex_is_factory: bool,
    drop_cache: bool,
}

impl ScanCandidate {
    /// File or cluster directory passed to package parsing.
    pub fn code_path(&self) -> &Path {
        &self.code_path
    }

    /// Exact nullable Package volume selected from the raw parsed APK path.
    ///
    /// API-34's `ParsingPackageUtils` derives this only from `/mnt/expand/<fsUuid>/...`; all
    /// other paths carry the internal-private-volume `null` value.
    pub fn volume_uuid(&self) -> Option<&str> {
        self.volume_uuid.as_deref()
    }

    /// Boot scan phase that discovered this candidate.
    pub fn source(&self) -> ScanSource {
        self.source
    }

    /// Inherited physical partition, or no partition for `/data/app`.
    pub fn partition(&self) -> Option<PartitionKind> {
        self.partition
    }

    /// Containing active APEX module, when this is an APK-in-APEX.
    pub fn apex_module_name(&self) -> Option<&str> {
        self.apex_module_name.as_deref()
    }

    /// Whether an APK-in-APEX comes from the factory APEX.
    pub fn apex_is_factory(&self) -> bool {
        self.apex_is_factory
    }

    /// Whether apexd reports that the containing active APEX changed for this boot.
    pub fn apex_active_changed(&self) -> bool {
        self.drop_cache
    }

    /// Whether AOSP would invalidate the parse cache after an APEX activation change.
    pub fn drop_cache(&self) -> bool {
        self.drop_cache
    }

    fn is_system(&self) -> bool {
        self.source != ScanSource::DataApp
    }
}

/// Non-fatal directory or manifest failure observed during a boot scan.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScanFailure {
    path: PathBuf,
    source: ScanSource,
    message: String,
    // Set only for a package candidate which reached the APK-in-APEX parse path.  Directory and
    // enumeration failures are deliberately not converted into ApexManager's
    // reportErrorWithApkInApex result: API 34 reports only a failed package parse/add operation.
    apk_in_apex_module_name: Option<String>,
}

impl ScanFailure {
    /// Path that could not be enumerated or parsed.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Scan phase containing the failed path.
    pub fn source(&self) -> ScanSource {
        self.source
    }

    /// Stable diagnostic text.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Active APEX module whose APK candidate failed to parse, if this was the exact
    /// `reportErrorWithApkInApex`-equivalent failure path.
    pub fn apk_in_apex_module_name(&self) -> Option<&str> {
        self.apk_in_apex_module_name.as_deref()
    }
}

/// One successfully decoded package and its boot location.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScannedPackage {
    candidate: ScanCandidate,
    manifest: Arc<PackageManifest>,
}

impl ScannedPackage {
    /// Candidate location and scan flags.
    pub fn candidate(&self) -> &ScanCandidate {
        &self.candidate
    }

    /// Parsed Android package manifest facts.
    pub fn manifest(&self) -> &PackageManifest {
        &self.manifest
    }

    /// The same frozen parsed package, shared with PMS's existing mPackages index.
    pub(crate) fn shared_manifest(&self) -> Arc<PackageManifest> { self.manifest.clone() }

    /// `PackageManagerServiceUtils.getLastModifiedTime`: for a cluster the base and all
    /// split APKs, rather than the containing directory, define the persisted `ft`.
    pub fn modified_time_millis(&self, pre_nmr1_upgrade: bool) -> i64 {
        if pre_nmr1_upgrade {
            return file_modified_time_millis(self.candidate.code_path());
        }
        std::iter::once(self.manifest.base_apk_path.as_path())
            .chain(self.manifest.split_code_paths.values().map(PathBuf::as_path))
            .map(file_modified_time_millis)
            .max()
            .unwrap_or(0)
    }
}

// PMSUtils.getCompressedFiles/compressedFileExists, for the scanner's same absolute
// candidate path. File.listFiles returns null on a missing/unreadable sibling directory.
// The original filter admits names, not only regular files, with a case-insensitive .gz
// suffix; its default-locale lowercasing cannot change this ASCII suffix comparison.
fn compressed_file_exists(code_path: &Path) -> bool {
    let Some(name) = code_path.file_name() else { return false; };
    let Some(stem) = name.as_bytes().strip_suffix(b"-Stub") else { return false; };
    let Some(parent) = code_path.parent().filter(|parent| !parent.as_os_str().is_empty())
        else { return false; };
    let compressed = parent.join(std::ffi::OsStr::from_bytes(stem));
    let Ok(entries) = fs::read_dir(compressed) else { return false; };
    entries.filter_map(Result::ok).any(|entry|
        entry.file_name().as_bytes().to_ascii_lowercase().ends_with(b".gz"))
}

fn file_modified_time_millis(path: &Path) -> i64 {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(0)
}

/// Complete read-only result of parsing every boot scan candidate.
#[derive(Clone, Debug, Default)]
pub struct BootScanReport {
    packages: Vec<ScannedPackage>,
    failures: Vec<ScanFailure>,
}

impl BootScanReport {
    /// Successfully decoded candidates in AOSP scan-phase order.
    pub fn packages(&self) -> &[ScannedPackage] {
        &self.packages
    }

    /// Non-fatal directory and parse failures in encounter order.
    pub fn failures(&self) -> &[ScanFailure] {
        &self.failures
    }

    /// A parsed system candidate can still fail Package's signing/identity scan. Remove it
    /// from the accepted set before deriving active manifests and durable Settings facts.
    pub(crate) fn reject_scanned_package(&mut self, path: &Path, message: String) {
        if let Some(index) = self.packages.iter().position(|package| package.candidate.code_path() == path) {
            let package = self.packages.remove(index);
            self.failures.push(ScanFailure {
                path: path.to_owned(),
                source: package.candidate.source(),
                message,
                apk_in_apex_module_name: package.candidate.apex_module_name().map(str::to_owned),
            });
        }
    }

    /// Applies existing-boot path rules without modifying Package settings.
    pub fn reconcile(&self, settings: &PackageSettingsRegistry) -> BootReconciliation {
        reconcile_packages(&self.packages, settings)
    }

    /// Whether `/data/app` contained a candidate that could not be parsed.
    pub fn has_data_parse_failure(&self) -> bool {
        self.failures
            .iter()
            .any(|failure| failure.source == ScanSource::DataApp)
    }
}

/// Package name and code path used in a reconciliation diagnostic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackagePath {
    package_name: String,
    code_path: PathBuf,
}

impl PackagePath {
    fn new(package_name: impl Into<String>, code_path: impl Into<PathBuf>) -> Self {
        Self {
            package_name: package_name.into(),
            code_path: code_path.into(),
        }
    }

    /// Manifest package name.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Candidate code path.
    pub fn code_path(&self) -> &Path {
        &self.code_path
    }
}

/// Read-only comparison between boot-discovered packages and `packages.xml`.
#[derive(Clone, Debug, Default)]
pub struct BootReconciliation {
    active_manifests: PackageManifestRegistry,
    disabled_system_manifests: PackageManifestRegistry,
    missing_settings_paths: Vec<PackagePath>,
    missing_disabled_system_paths: Vec<PackagePath>,
    inconsistent_updated_system_packages: Vec<PackagePath>,
    new_system_packages: Vec<PackagePath>,
    shadowed_system_packages: Vec<PackagePath>,
    ignored_system_duplicates: Vec<PackagePath>,
    unexpected_system_paths: Vec<PackagePath>,
    rejected_data_packages: Vec<PackagePath>,
    duplicate_active_packages: Vec<PackagePath>,
}

impl BootReconciliation {
    /// Manifest snapshot selected by exact Package settings code paths.
    pub fn active_manifests(&self) -> &PackageManifestRegistry {
        &self.active_manifests
    }

    /// System-image manifests hidden by active `/data/app` updates and selected by the exact
    /// `<updated-package codePath>` persisted in Package settings.
    pub fn disabled_system_manifests(&self) -> &PackageManifestRegistry {
        &self.disabled_system_manifests
    }

    /// Settings entries whose exact active code path was not discovered.
    pub fn missing_settings_paths(&self) -> &[PackagePath] {
        &self.missing_settings_paths
    }

    /// Disabled-system settings whose exact preloaded code path was not reconstructed.
    pub fn missing_disabled_system_paths(&self) -> &[PackagePath] {
        &self.missing_disabled_system_paths
    }

    /// Active/disabled system pairs whose flags, appId ownership, or lifecycle state disagree.
    pub fn inconsistent_updated_system_packages(&self) -> &[PackagePath] {
        &self.inconsistent_updated_system_packages
    }

    /// System-image packages absent from settings; install commit must process these separately.
    pub fn new_system_packages(&self) -> &[PackagePath] {
        &self.new_system_packages
    }

    /// Inactive system copies shadowed by an exact active `/data/app` package.
    pub fn shadowed_system_packages(&self) -> &[PackagePath] {
        &self.shadowed_system_packages
    }

    /// Non-authoritative system candidates rejected after the settings path was selected from
    /// another system location, matching AOSP's duplicate-package boot behavior.
    pub fn ignored_system_duplicates(&self) -> &[PackagePath] {
        &self.ignored_system_duplicates
    }

    /// Known system packages found at a non-authoritative path.
    pub fn unexpected_system_paths(&self) -> &[PackagePath] {
        &self.unexpected_system_paths
    }

    /// Unknown or path-changed data packages rejected by `SCAN_REQUIRE_KNOWN`.
    pub fn rejected_data_packages(&self) -> &[PackagePath] {
        &self.rejected_data_packages
    }

    /// More than one candidate matching the same authoritative settings path.
    pub fn duplicate_active_packages(&self) -> &[PackagePath] {
        &self.duplicate_active_packages
    }

    /// Whether all existing settings paths were reconstructed without a mutation requirement.
    /// Legitimate inactive system copies of data-updated packages do not make this false.
    pub fn is_existing_boot_complete(&self, settings: &PackageSettingsRegistry) -> bool {
        self.active_manifests.len() == settings.len()
            && self.disabled_system_manifests.len() == settings.disabled_system_package_count()
            && self.active_manifests.package("android").is_some()
            && self.missing_settings_paths.is_empty()
            && self.missing_disabled_system_paths.is_empty()
            && self.inconsistent_updated_system_packages.is_empty()
            && self.new_system_packages.is_empty()
            && self.unexpected_system_paths.is_empty()
            && self.rejected_data_packages.is_empty()
            && self.duplicate_active_packages.is_empty()
            && self.active_manifests.packages().all(|(name, manifest)| {
                settings.package(name).map_or(false, |setting| {
                    setting.version_code() == manifest.version_code
                })
            })
            && self
                .disabled_system_manifests
                .packages()
                .all(|(name, manifest)| {
                    settings
                        .disabled_system_package(name)
                        .map_or(false, |setting| {
                            setting.version_code() == manifest.version_code
                        })
                })
    }
}

/// Invalid active-APEX facts that make the boot scan topology ambiguous.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScanPlanError(String);

impl fmt::Display for ScanPlanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ScanPlanError {}

#[derive(Clone, Debug)]
struct ScanPartition {
    kind: PartitionKind,
    root: PathBuf,
    contains_priv_app: bool,
    contains_overlay: bool,
    apex: Option<ActiveApex>,
}

impl ScanPartition {
    fn base(
        kind: PartitionKind,
        root: impl Into<PathBuf>,
        contains_priv_app: bool,
        contains_overlay: bool,
    ) -> Self {
        Self {
            kind,
            root: root.into(),
            contains_priv_app,
            contains_overlay,
            apex: None,
        }
    }

    fn apex(root: PathBuf, base: &Self, apex: ActiveApex) -> Self {
        Self {
            kind: base.kind,
            root,
            contains_priv_app: base.contains_priv_app,
            contains_overlay: base.contains_overlay,
            apex: Some(apex),
        }
    }
}

#[derive(Clone, Debug)]
struct ScanLocation {
    directory: PathBuf,
    source: ScanSource,
    partition: Option<PartitionKind>,
    apex: Option<ActiveApex>,
}

/// Immutable Android 14 boot directory plan.
#[derive(Clone, Debug)]
pub struct BootScanner {
    partitions: Vec<ScanPartition>,
    framework_directory: PathBuf,
    data_app_directory: PathBuf,
}

impl BootScanner {
    /// Creates the standard Android scan plan and appends active APEX roots after physical
    /// partitions, as `InitAppsHelper.getSystemScanPartitions` does.
    pub fn android(active_apexes: &[ActiveApex]) -> Result<Self, ScanPlanError> {
        Self::from_layout(
            android_partitions(),
            active_apexes,
            PathBuf::from("/system/framework"),
            PathBuf::from("/data/app"),
        )
    }

    fn from_layout(
        base_partitions: Vec<ScanPartition>,
        active_apexes: &[ActiveApex],
        framework_directory: PathBuf,
        data_app_directory: PathBuf,
    ) -> Result<Self, ScanPlanError> {
        let mut module_names = BTreeSet::new();
        let mut mount_paths = BTreeSet::new();
        let mut partitions = base_partitions.clone();
        for apex in active_apexes {
            if apex.module_name.is_empty() {
                return Err(ScanPlanError(
                    "active APEX has an empty module name".to_owned(),
                ));
            }
            if !apex.mount_path.is_absolute() || !apex.preinstalled_path.is_absolute() {
                return Err(ScanPlanError(format!(
                    "active APEX {:?} has a non-absolute path",
                    apex.module_name
                )));
            }
            if !module_names.insert(apex.module_name.clone()) {
                return Err(ScanPlanError(format!(
                    "duplicate active APEX module {:?}",
                    apex.module_name
                )));
            }
            if !mount_paths.insert(apex.mount_path.clone()) {
                return Err(ScanPlanError(format!(
                    "duplicate active APEX mount {}",
                    apex.mount_path.display()
                )));
            }
            // AOSP ignores an APEX whose preinstalled path cannot be assigned to one of the
            // package partitions. Component-aware `Path::starts_with` avoids `/system2` matches.
            if let Some(base) = base_partitions
                .iter()
                .find(|base| apex.preinstalled_path.starts_with(&base.root))
            {
                partitions.push(ScanPartition::apex(
                    apex.mount_path.clone(),
                    base,
                    apex.clone(),
                ));
            }
        }
        Ok(Self {
            partitions,
            framework_directory,
            data_app_directory,
        })
    }

    /// Discovers and parses every candidate. Like AOSP system scanning, malformed system entries
    /// are reported and skipped; malformed data entries are additionally visible through
    /// `BootScanReport::has_data_parse_failure` and must not be committed.
    pub fn scan(&self, framework_res_apk: impl AsRef<Path>) -> BootScanReport {
        self.scan_with(
            framework_res_apk.as_ref(),
            |code_path, framework_res_apk| PackageManifest::scan(code_path, framework_res_apk),
        )
    }

    fn scan_with<F>(&self, framework_res_apk: &Path, mut parse: F) -> BootScanReport
    where
        F: FnMut(&Path, &Path) -> Result<PackageManifest, ManifestError>,
    {
        let mut report = BootScanReport::default();
        for location in self.locations() {
            let entries = match fs::read_dir(&location.directory) {
                Ok(entries) => entries,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    report.failures.push(ScanFailure {
                        path: location.directory,
                        source: location.source,
                        message: format!("cannot enumerate scan directory: {error}"),
                        apk_in_apex_module_name: None,
                    });
                    continue;
                }
            };
            let mut candidates = Vec::new();
            for entry in entries {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        report.failures.push(ScanFailure {
                            path: location.directory.clone(),
                            source: location.source,
                            message: format!("cannot enumerate directory entry: {error}"),
                            apk_in_apex_module_name: None,
                        });
                        continue;
                    }
                };
                let path = entry.path();
                let name = entry.file_name();
                if is_stage_name(name.to_string_lossy().as_ref()) {
                    continue;
                }
                let metadata = match fs::metadata(&path) {
                    Ok(metadata) => metadata,
                    Err(error) => {
                        report.failures.push(ScanFailure {
                            path,
                            source: location.source,
                            message: format!("cannot inspect candidate: {error}"),
                            apk_in_apex_module_name: None,
                        });
                        continue;
                    }
                };
                let is_apk = metadata.is_file()
                    && path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .map(|name| name.ends_with(".apk"))
                        .unwrap_or(false);
                if metadata.is_dir() || is_apk {
                    candidates.push(path);
                }
            }
            // AOSP parses a directory in parallel and does not define a completion order. Stable
            // path order ensures Native state and diagnostics never depend on filesystem order.
            candidates.sort();
            for code_path in candidates {
                let volume_uuid = match volume_uuid_from_code_path(&code_path) {
                    Ok(volume_uuid) => volume_uuid,
                    Err(error) => {
                        report.failures.push(ScanFailure {
                            path: code_path,
                            source: location.source,
                            message: format!("Failed to derive Package volume UUID: {error}"),
                            apk_in_apex_module_name: location
                                .apex
                                .as_ref()
                                .map(|apex| apex.module_name.clone()),
                        });
                        continue;
                    }
                };
                let candidate = ScanCandidate {
                    code_path: code_path.clone(),
                    volume_uuid,
                    source: location.source,
                    partition: location.partition,
                    apex_module_name: location.apex.as_ref().map(|apex| apex.module_name.clone()),
                    apex_is_factory: location
                        .apex
                        .as_ref()
                        .map(|apex| apex.is_factory)
                        .unwrap_or(false),
                    drop_cache: location
                        .apex
                        .as_ref()
                        .map(|apex| apex.active_changed)
                        .unwrap_or(false),
                };
                match parse(&code_path, framework_res_apk) {
                    Ok(mut manifest) => {
                        // ScanPackageUtils applies this only with SCAN_AS_SYSTEM. The parsed
                        // package retains the fact into Settings/Computer; a later enable
                        // transaction must not reread the directory and select a new fact.
                        if candidate.is_system() && compressed_file_exists(candidate.code_path()) {
                            manifest.is_stub = true;
                        }
                        report.packages.push(ScannedPackage { candidate, manifest: Arc::new(manifest) });
                    }
                    Err(error) => report.failures.push(ScanFailure {
                        path: code_path.clone(),
                        source: location.source,
                        // API 34's ParallelPackageParser result follows this exact
                        // `InstallPackageHelper` diagnostic shape before forwarding it to
                        // ApexManager.reportErrorWithApkInApex.
                        message: format!("Failed to parse {}: {error}", code_path.display()),
                        apk_in_apex_module_name: location
                            .apex
                            .as_ref()
                            .map(|apex| apex.module_name.clone()),
                    }),
                }
            }
        }
        report
    }

    fn locations(&self) -> Vec<ScanLocation> {
        let mut locations = Vec::new();
        for partition in self.partitions.iter().rev() {
            if partition.contains_overlay {
                locations.push(location(partition, "overlay", ScanSource::Overlay));
            }
        }
        locations.push(ScanLocation {
            directory: self.framework_directory.clone(),
            source: ScanSource::Framework,
            partition: Some(PartitionKind::System),
            apex: None,
        });
        for partition in &self.partitions {
            if partition.contains_priv_app {
                locations.push(location(partition, "priv-app", ScanSource::PrivilegedApp));
            }
            locations.push(location(partition, "app", ScanSource::App));
        }
        locations.push(ScanLocation {
            directory: self.data_app_directory.clone(),
            source: ScanSource::DataApp,
            partition: None,
            apex: None,
        });
        locations
    }
}

fn android_partitions() -> Vec<ScanPartition> {
    vec![
        ScanPartition::base(PartitionKind::System, "/system", true, false),
        ScanPartition::base(PartitionKind::Vendor, "/vendor", true, true),
        ScanPartition::base(PartitionKind::Odm, "/odm", true, true),
        ScanPartition::base(PartitionKind::Oem, "/oem", false, true),
        ScanPartition::base(PartitionKind::Product, "/product", true, true),
        ScanPartition::base(PartitionKind::SystemExt, "/system_ext", true, true),
    ]
}

fn location(partition: &ScanPartition, child: &str, source: ScanSource) -> ScanLocation {
    ScanLocation {
        directory: partition.root.join(child),
        source,
        partition: Some(partition.kind),
        apex: partition.apex.clone(),
    }
}

fn is_stage_name(name: &str) -> bool {
    (name.starts_with("vmdl") && name.ends_with(".tmp"))
        || (name.starts_with("smdl") && name.ends_with(".tmp"))
        || name.starts_with("smdl2tmp")
}

/// Mirrors API-34 `ParsingPackageUtils`: only the first path component below `/mnt/expand/` is
/// a private-volume fsUuid. This intentionally preserves `None` for the internal volume instead
/// of converting it to an empty string; a raw empty component remains present so an execution
/// consumer can reject it without silently selecting internal storage.
pub(crate) fn volume_uuid_from_code_path(code_path: &Path) -> Result<Option<String>, String> {
    const EXPAND_ROOT: &str = "/mnt/expand/";

    let code_path = code_path
        .to_str()
        .ok_or_else(|| format!("Package code path {} is not UTF-8", code_path.display()))?;
    let Some(expand_relative) = code_path.strip_prefix(EXPAND_ROOT) else {
        return Ok(None);
    };
    let Some((volume_uuid, _)) = expand_relative.split_once('/') else {
        return Err(format!(
            "expanded Package code path {code_path:?} has no path below its volume UUID"
        ));
    };
    Ok(Some(volume_uuid.to_owned()))
}

fn same_path(left: &Path, right: &Path) -> bool {
    left == right
}

fn reconcile_packages(
    packages: &[ScannedPackage],
    settings: &PackageSettingsRegistry,
) -> BootReconciliation {
    let mut result = BootReconciliation::default();
    let mut active_sources = BTreeMap::<String, ScanSource>::new();
    let mut mismatched_system = Vec::<(PackagePath, Arc<PackageManifest>)>::new();

    for scanned in packages {
        let name = scanned.manifest.package_name.as_str();
        let candidate_path = scanned.candidate.code_path();
        match settings.package(name) {
            Some(setting) if same_path(candidate_path, Path::new(setting.code_path())) => {
                if active_sources
                    .insert(name.to_owned(), scanned.candidate.source)
                    .is_some()
                {
                    result
                        .duplicate_active_packages
                        .push(PackagePath::new(name, candidate_path));
                    continue;
                }
                if result
                    .active_manifests
                    .insert(scanned.manifest.clone())
                    .is_err()
                {
                    result
                        .duplicate_active_packages
                        .push(PackagePath::new(name, candidate_path));
                }
            }
            Some(_) if scanned.candidate.is_system() => {
                mismatched_system.push((
                    PackagePath::new(name, candidate_path),
                    scanned.manifest.clone(),
                ));
            }
            None if scanned.candidate.is_system() => {
                result
                    .new_system_packages
                    .push(PackagePath::new(name, candidate_path));
            }
            _ => result
                .rejected_data_packages
                .push(PackagePath::new(name, candidate_path)),
        }
    }

    for (package, manifest) in mismatched_system {
        match active_sources.get(package.package_name()) {
            Some(ScanSource::DataApp)
                if settings
                    .disabled_system_package(package.package_name())
                    .map_or(false, |disabled| {
                        same_path(package.code_path(), Path::new(disabled.code_path()))
                    }) =>
            {
                if result.disabled_system_manifests.insert(manifest).is_ok() {
                    result.shadowed_system_packages.push(package);
                } else {
                    result.duplicate_active_packages.push(package);
                }
            }
            Some(ScanSource::DataApp) => result.unexpected_system_paths.push(package),
            Some(_) => result.ignored_system_duplicates.push(package),
            None => result.unexpected_system_paths.push(package),
        }
    }
    for (name, setting) in settings.packages() {
        if !active_sources.contains_key(name) {
            result
                .missing_settings_paths
                .push(PackagePath::new(name, setting.code_path()));
        }
        if setting.is_updated_system_app() && settings.disabled_system_package(name).is_none() {
            result
                .inconsistent_updated_system_packages
                .push(PackagePath::new(name, setting.code_path()));
        }
    }
    for (name, setting) in settings.disabled_system_packages() {
        let coherent_active = settings.package(name).map_or(false, |active| {
            active.is_system()
                && active.is_updated_system_app()
                && active.app_id() == setting.app_id()
                && active.has_shared_user() == setting.has_shared_user()
        });
        if !coherent_active {
            result
                .inconsistent_updated_system_packages
                .push(PackagePath::new(name, setting.code_path()));
            continue;
        }
        if result.disabled_system_manifests.package(name).is_none() {
            result
                .missing_disabled_system_paths
                .push(PackagePath::new(name, setting.code_path()));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn manifest(name: &str) -> PackageManifest {
        PackageManifest {
            package_name: name.to_owned(),
            ..PackageManifest::default()
        }
    }

    fn settings(xml: &str) -> PackageSettingsRegistry {
        PackageSettingsRegistry::parse(xml.as_bytes()).unwrap()
    }

    fn temporary_directory(label: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "native-package-scanner-{label}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn active_apex_inherits_partition_and_aosp_scan_order() {
        let roots = temporary_directory("order");
        let system = ScanPartition::base(PartitionKind::System, roots.join("system"), true, false);
        let product =
            ScanPartition::base(PartitionKind::Product, roots.join("product"), true, true);
        let apex = ActiveApex::new(
            "com.example.apex",
            roots.join("apex/com.example.apex"),
            roots.join("product/apex/com.example.apex.apex"),
            true,
            true,
        );
        let scanner = BootScanner::from_layout(
            vec![system, product],
            &[apex],
            roots.join("system/framework"),
            roots.join("data/app"),
        )
        .unwrap();
        let locations = scanner.locations();
        let observed = locations
            .iter()
            .map(|location| (location.source, location.directory.clone()))
            .collect::<Vec<_>>();
        assert_eq!(
            observed,
            vec![
                (
                    ScanSource::Overlay,
                    roots.join("apex/com.example.apex/overlay")
                ),
                (ScanSource::Overlay, roots.join("product/overlay")),
                (ScanSource::Framework, roots.join("system/framework")),
                (ScanSource::PrivilegedApp, roots.join("system/priv-app")),
                (ScanSource::App, roots.join("system/app")),
                (ScanSource::PrivilegedApp, roots.join("product/priv-app")),
                (ScanSource::App, roots.join("product/app")),
                (
                    ScanSource::PrivilegedApp,
                    roots.join("apex/com.example.apex/priv-app")
                ),
                (ScanSource::App, roots.join("apex/com.example.apex/app")),
                (ScanSource::DataApp, roots.join("data/app")),
            ]
        );
        fs::remove_dir_all(roots).unwrap();
    }

    #[test]
    fn discovery_matches_apk_directory_and_stage_name_rules() {
        let roots = temporary_directory("discovery");
        let app = roots.join("system/app");
        fs::create_dir_all(app.join("Cluster")).unwrap();
        fs::write(app.join("Direct.apk"), b"not-an-apk").unwrap();
        fs::write(app.join("Upper.APK"), b"ignored").unwrap();
        fs::write(app.join("ordinary.txt"), b"ignored").unwrap();
        fs::create_dir_all(app.join("vmdl42.tmp")).unwrap();
        let scanner = BootScanner::from_layout(
            vec![ScanPartition::base(
                PartitionKind::System,
                roots.join("system"),
                false,
                false,
            )],
            &[],
            roots.join("system/framework"),
            roots.join("data/app"),
        )
        .unwrap();
        let report = scanner.scan_with(Path::new("framework-res.apk"), |path, _| {
            let name = path.file_stem().and_then(|name| name.to_str()).unwrap();
            Ok(manifest(name))
        });
        assert_eq!(report.packages.len(), 2);
        assert_eq!(
            report
                .packages
                .iter()
                .map(|package| package.candidate.code_path.file_name().unwrap())
                .collect::<Vec<_>>(),
            ["Cluster", "Direct.apk"]
        );
        fs::remove_dir_all(roots).unwrap();
    }

    #[test]
    fn reconciliation_enforces_known_data_paths_and_keeps_shadowed_system_copy() {
        let registry = settings(
            r#"<packages>
                <package name="android" codePath="/system/framework/framework-res.apk"
                    userId="1000" publicFlags="1" privateFlags="0"/>
                <package name="com.example.updated" codePath="/data/app/updated"
                    userId="10001" publicFlags="129" privateFlags="0"/>
                <updated-package name="com.example.updated" codePath="/system/app/Updated"
                    userId="10001" version="4"/>
                <package name="com.example.missing" codePath="/product/app/Missing"
                    userId="10002" publicFlags="1" privateFlags="0"/>
                <package name="com.example.duplicate" codePath="/system/app/Stable"
                    userId="10003" publicFlags="1" privateFlags="0"/>
            </packages>"#,
        );
        let candidates = vec![
            scanned(
                "/system/framework/framework-res.apk",
                ScanSource::Framework,
                "android",
            ),
            scanned(
                "/system/app/Updated",
                ScanSource::App,
                "com.example.updated",
            ),
            scanned(
                "/data/app/updated",
                ScanSource::DataApp,
                "com.example.updated",
            ),
            scanned(
                "/data/app/unknown",
                ScanSource::DataApp,
                "com.example.unknown",
            ),
            scanned("/product/app/New", ScanSource::App, "com.example.new"),
            scanned(
                "/system/app/Stable",
                ScanSource::App,
                "com.example.duplicate",
            ),
            scanned("/system/app/Next", ScanSource::App, "com.example.duplicate"),
        ];
        let result = reconcile_packages(&candidates, &registry);
        assert_eq!(result.active_manifests.len(), 3);
        assert_eq!(result.disabled_system_manifests.len(), 1);
        assert!(result
            .disabled_system_manifests
            .package("com.example.updated")
            .is_some());
        assert_eq!(result.shadowed_system_packages.len(), 1);
        assert!(result.missing_disabled_system_paths.is_empty());
        assert!(result.inconsistent_updated_system_packages.is_empty());
        assert_eq!(result.ignored_system_duplicates.len(), 1);
        assert_eq!(result.rejected_data_packages.len(), 1);
        assert_eq!(result.new_system_packages.len(), 1);
        assert_eq!(
            result.missing_settings_paths[0].package_name(),
            "com.example.missing"
        );
        assert!(!result.is_existing_boot_complete(&registry));

        let corrupt_settings = settings(
            r#"<packages>
                <package name="android" codePath="/system/framework/framework-res.apk"
                    userId="1000" publicFlags="1" privateFlags="0"/>
                <package name="com.example.updated" codePath="/data/app/updated"
                    userId="10001" publicFlags="129" privateFlags="0"/>
            </packages>"#,
        );
        let corrupt = reconcile_packages(
            &[
                scanned(
                    "/system/framework/framework-res.apk",
                    ScanSource::Framework,
                    "android",
                ),
                scanned(
                    "/system/app/Updated",
                    ScanSource::App,
                    "com.example.updated",
                ),
                scanned(
                    "/data/app/updated",
                    ScanSource::DataApp,
                    "com.example.updated",
                ),
            ],
            &corrupt_settings,
        );
        assert_eq!(corrupt.inconsistent_updated_system_packages.len(), 1);
        assert_eq!(corrupt.unexpected_system_paths.len(), 1);
        assert!(!corrupt.is_existing_boot_complete(&corrupt_settings));
    }

    #[test]
    fn data_parse_failures_are_distinct_from_ignored_system_failures() {
        let roots = temporary_directory("failure");
        fs::create_dir_all(roots.join("system/app/Broken")).unwrap();
        fs::create_dir_all(roots.join("data/app/Broken")).unwrap();
        let scanner = BootScanner::from_layout(
            vec![ScanPartition::base(
                PartitionKind::System,
                roots.join("system"),
                false,
                false,
            )],
            &[],
            roots.join("system/framework"),
            roots.join("data/app"),
        )
        .unwrap();
        let report = scanner.scan_with(Path::new("framework-res.apk"), |path, _| {
            Err(ManifestError::Io(io::Error::new(
                io::ErrorKind::InvalidData,
                path.display().to_string(),
            )))
        });
        assert_eq!(report.failures.len(), 2);
        assert!(report.has_data_parse_failure());
        assert!(report
            .failures
            .iter()
            .all(|failure| failure.apk_in_apex_module_name().is_none()));
        fs::remove_dir_all(roots).unwrap();
    }

    #[test]
    fn apk_in_apex_parse_failures_retain_active_module_and_scan_order_for_recovery() {
        let roots = temporary_directory("apk-in-apex-failure");
        let apex_mount = roots.join("apex/com.example.module");
        let first_broken = apex_mount.join("app/First.apk");
        let last_broken = apex_mount.join("app/Last.apk");
        fs::create_dir_all(first_broken.parent().unwrap()).unwrap();
        fs::write(&first_broken, b"not-an-apk").unwrap();
        fs::write(last_broken, b"not-an-apk").unwrap();
        let apex = ActiveApex::new(
            "com.example.module",
            &apex_mount,
            roots.join("system/apex/com.example.module.apex"),
            true,
            true,
        );
        let scanner = BootScanner::from_layout(
            vec![ScanPartition::base(
                PartitionKind::System,
                roots.join("system"),
                false,
                false,
            )],
            &[apex],
            roots.join("system/framework"),
            roots.join("data/app"),
        )
        .unwrap();

        let report = scanner.scan_with(Path::new("framework-res.apk"), |path, _| {
            Err(ManifestError::Io(io::Error::new(
                io::ErrorKind::InvalidData,
                path.display().to_string(),
            )))
        });

        assert_eq!(report.failures.len(), 2);
        assert!(report
            .failures
            .iter()
            .all(|failure| failure.apk_in_apex_module_name() == Some("com.example.module")));
        assert!(report.failures[0].message().contains("First.apk"));
        assert!(report.failures[1].message().contains("Last.apk"));
        fs::remove_dir_all(roots).unwrap();
    }

    #[test]
    fn derives_private_volume_uuid_from_the_same_raw_scan_path() {
        assert_eq!(
            volume_uuid_from_code_path(Path::new("/data/app/example/base.apk")).unwrap(),
            None
        );
        assert_eq!(
            volume_uuid_from_code_path(Path::new("/mnt/expand/private-uuid/app/example/base.apk"))
                .unwrap(),
            Some("private-uuid".to_owned())
        );
        // Preserve a raw empty component as present rather than relabeling it as internal.
        assert_eq!(
            volume_uuid_from_code_path(Path::new("/mnt/expand//app/example/base.apk")).unwrap(),
            Some(String::new())
        );
        assert!(volume_uuid_from_code_path(Path::new("/mnt/expand/private-uuid")).is_err());
    }

    fn scanned(path: &str, source: ScanSource, package_name: &str) -> ScannedPackage {
        ScannedPackage {
            candidate: ScanCandidate {
                code_path: PathBuf::from(path),
                volume_uuid: volume_uuid_from_code_path(Path::new(path)).unwrap(),
                source,
                partition: (source != ScanSource::DataApp).then_some(PartitionKind::System),
                apex_module_name: None,
                apex_is_factory: false,
                drop_cache: false,
            },
            manifest: Arc::new(manifest(package_name)),
        }
    }
}
