// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/content/om/OverlayConfig.java
// Copyright (C) 2020 The Android Open Source Project

//! Immutable framework RRO discovery and idmap construction.
//!
//! Original core OverlayConfig owner. AssetManager uses its Zygote scanner branch; Package
//! supplies accepted package facts to the distinct system-process constructor branch.

#[cfg(not(native_framework_libcore))]
extern crate self as native_overlay_config;
#[cfg(not(native_framework_libcore))]
extern crate native_package_parsing;
#[cfg(not(native_framework_libcore))]
extern crate native_package_partitions;

#[cfg(native_framework_libcore)]
use crate::native_apex_info;
use crate::native_package_parsing::{
    matches_required_system_properties, parse_apk_lite_path_without_certificates,
    PARSE_IGNORE_OVERLAY_REQUIRED_SYSTEM_PROPERTY,
};
use crate::native_package_partitions::PartitionKind;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, c_void, CStr, CString};
use std::fmt;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use xml::attribute::OwnedAttribute;
use xml::reader::{EventReader, XmlEvent};

// OverlayConfig is also called from Native Zygote, before a Rust host logger exists. Keep its
// original Log.w owner/tag on liblog directly, without a DSO-local logging registry.
macro_rules! overlay_warning {
    ($($argument:tt)*) => {{
        let text = format!($($argument)*);
        let message = CString::new(text.split('\0').next().unwrap_or("")).expect("NUL-free log text");
        // SAFETY: Both C strings outlive liblog's synchronous copy.
        unsafe { __android_log_write(5, b"OverlayConfig\0".as_ptr().cast(), message.as_ptr()); }
    }};
}

const FRAMEWORK_RES_APK: &str = "/system/framework/framework-res.apk";
const OVERLAY_CONFIG_FILE: &str = "config/config.xml";
const OVERLAY_CONFIG_DIRECTORY: &str = "config";
const MAXIMUM_MERGE_DEPTH: usize = 5;
const OVERLAYABLE_INTRODUCED_SDK: i32 = 29;

type NativeCallback = unsafe extern "C" fn(*mut c_void, *const c_char) -> bool;

extern "C" {
    fn __android_log_write(priority: i32, tag: *const c_char, text: *const c_char) -> i32;
    fn native_overlay_config_create_framework_idmaps(
        target_apk_path: *const c_char,
        overlay_apk_paths: *const *const c_char,
        overlay_apk_path_count: usize,
        policies: *const *const c_char,
        policy_count: usize,
        enforce_overlayable: bool,
        callback: NativeCallback,
        context: *mut c_void,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;

    fn access(path: *const c_char, mode: i32) -> i32;
}

// OverlayConfig's XML projection is distinct from PackageManager's Binder-supplied scan facts.
struct OverlayActiveApex {
    module_name: String,
    mount_path: PathBuf,
    preinstalled_path: PathBuf,
}

impl OverlayActiveApex {
    fn module_name(&self) -> &str {
        &self.module_name
    }
    fn mount_path(&self) -> &Path {
        &self.mount_path
    }
    fn preinstalled_path(&self) -> &Path {
        &self.preinstalled_path
    }
}

fn overlay_active_apexes() -> Vec<OverlayActiveApex> {
    let mut result = Vec::new();
    const PATH: &str = "/apex/apex-info-list.xml";
    // Original exists/canRead guard: an absent or unreadable list is an empty projection.
    if unsafe { access(b"/apex/apex-info-list.xml\0".as_ptr().cast(), 4) } != 0 {
        return result;
    }
    let infos = fs::File::open(PATH)
        .map_err(|e| e.to_string())
        .and_then(native_apex_info::read_apex_info_list);
    let infos = match infos {
        Ok(infos) => infos,
        Err(error) => {
            overlay_warning!("Error reading apex-info-list: {error}");
            return result;
        }
    };
    for info in infos {
        if !info.is_active {
            continue;
        }
        let preinstalled = match info.preinstalled_module_path {
            Some(path) => PathBuf::from(path),
            None => {
                // Original containsPath(null) is caught outside the loop, retaining its prefix.
                overlay_warning!("Error reading apex-info-list: missing preinstalledModulePath");
                break;
            }
        };
        let preinstalled = fs::canonicalize(&preinstalled).unwrap_or(preinstalled);
        if !overlay_partitions().iter().any(|p| {
            preinstalled
                .starts_with(fs::canonicalize(p.root).unwrap_or_else(|_| PathBuf::from(p.root)))
        }) {
            continue;
        }
        // Java string concatenation uses "null" for an absent moduleName.
        let module_name = info.module_name.unwrap_or_else(|| "null".to_owned());
        let mount_path = PathBuf::from(format!("/apex/{module_name}"));
        result.push(OverlayActiveApex {
            module_name,
            mount_path,
            preinstalled_path: preinstalled,
        });
    }
    result
}

/// Immutable framework overlays and idmaps selected by the Android zygote-equivalent bootstrap.
///
/// An empty `idmap_paths` list is valid only when no immutable, enabled framework overlay was
/// configured. A failed `idmap2` invocation never becomes an empty-list fallback.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FrameworkOverlayBootstrap {
    idmap_paths: Vec<PathBuf>,
    immutable_overlay_paths: Vec<PathBuf>,
}

impl FrameworkOverlayBootstrap {
    /// Ordered idmap paths in the exact AssetManager precedence order.
    pub fn idmap_paths(&self) -> &[PathBuf] {
        &self.idmap_paths
    }

    /// Ordered source overlay APK paths used to produce `idmap_paths`.
    pub fn immutable_overlay_paths(&self) -> &[PathBuf] {
        &self.immutable_overlay_paths
    }
}

/// Failure to derive or create the immutable framework overlay bootstrap snapshot.
#[derive(Debug)]
pub struct FrameworkOverlayBootstrapError(String);

impl fmt::Display for FrameworkOverlayBootstrapError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for FrameworkOverlayBootstrapError {}

/// Recreates `OverlayConfig.getZygoteInstance().createImmutableFrameworkIdmapsInZygote()` for
/// the current product, reading apexd's XML publication without an ApexManager Binder dependency.
pub fn create_android_immutable_framework_idmaps(
) -> Result<FrameworkOverlayBootstrap, FrameworkOverlayBootstrapError> {
    create_immutable_framework_idmaps(Path::new(FRAMEWORK_RES_APK), &overlay_active_apexes())
}

fn create_immutable_framework_idmaps(
    framework_res_apk: &Path,
    active_apexes: &[OverlayActiveApex],
) -> Result<FrameworkOverlayBootstrap, FrameworkOverlayBootstrapError> {
    if !framework_res_apk.is_absolute() {
        return Err(error(format!(
            "framework resource APK is not absolute: {}",
            framework_res_apk.display()
        )));
    }
    if !framework_res_apk.is_file() {
        return Err(error(format!(
            "framework resource APK is unavailable: {}",
            framework_res_apk.display()
        )));
    }
    for apex in active_apexes {
        if !apex.mount_path().is_absolute() || !apex.preinstalled_path().is_absolute() {
            return Err(error(format!(
                "apexd supplied non-absolute immutable-overlay scan facts for {}",
                apex.module_name()
            )));
        }
    }

    let mut configurations = BTreeMap::<String, OrderedOverlay>::new();
    let mut next_index = 0usize;
    for partition in overlay_partitions() {
        let scanner = scan_partition_overlays(partition, active_apexes)?;
        let (partition_configs, _) =
            configured_partition_overlays(partition, ConfigurationSource::Zygote(&scanner))?;
        for configuration in partition_configs {
            configurations.insert(
                configuration.package_name.clone(),
                OrderedOverlay {
                    config_index: next_index,
                    configuration,
                },
            );
            next_index = next_index
                .checked_add(1)
                .ok_or_else(|| error("OverlayConfig configuration index overflow".to_owned()))?;
        }
    }

    let mut ordered = configurations.into_values().collect::<Vec<_>>();
    ordered.sort_by_key(|overlay| overlay.config_index);

    let mut invocations = Vec::<IdmapInvocation>::new();
    let mut immutable_overlay_paths = Vec::new();
    for ordered_overlay in ordered {
        let overlay = ordered_overlay.configuration;
        if overlay.mutable || !overlay.enabled || overlay.candidate.target_package_name != "android"
        {
            continue;
        }
        let enforce_overlayable =
            overlay.candidate.target_sdk_version >= OVERLAYABLE_INTRODUCED_SDK;
        immutable_overlay_paths.push(overlay.candidate.path.clone());
        if let Some(last) = invocations.last_mut() {
            if last.enforce_overlayable == enforce_overlayable && last.policy == overlay.policy {
                last.overlays.push(overlay);
                continue;
            }
        }
        invocations.push(IdmapInvocation {
            enforce_overlayable,
            policy: overlay.policy.clone(),
            overlays: vec![overlay],
        });
    }

    let mut idmap_paths = Vec::new();
    for invocation in invocations {
        let overlay_paths = invocation
            .overlays
            .iter()
            .map(|overlay| overlay.candidate.path.clone())
            .collect::<Vec<_>>();
        let created = create_idmaps(
            framework_res_apk,
            &overlay_paths,
            &invocation.policy,
            invocation.enforce_overlayable,
        )?;
        if created.len() != overlay_paths.len() {
            return Err(error(format!(
                "idmap2 returned {} paths for {} immutable framework overlays (policy {}, enforceOverlayable={}); refusing an incomplete bootstrap",
                created.len(),
                overlay_paths.len(),
                invocation.policy,
                invocation.enforce_overlayable,
            )));
        }
        for path in &created {
            if !path.is_absolute() || !path.is_file() {
                return Err(error(format!(
                    "idmap2 returned unavailable framework idmap {}",
                    path.display()
                )));
            }
        }
        idmap_paths.extend(created);
    }

    Ok(FrameworkOverlayBootstrap {
        idmap_paths,
        immutable_overlay_paths,
    })
}

#[derive(Clone, Copy)]
struct OverlayPartition {
    kind: PartitionKind,
    root: &'static str,
    overlay_root: Option<&'static str>,
    policy: &'static str,
}

fn overlay_partitions() -> [OverlayPartition; 6] {
    [
        OverlayPartition {
            kind: PartitionKind::System,
            root: "/system",
            overlay_root: None,
            policy: "system",
        },
        OverlayPartition {
            kind: PartitionKind::Vendor,
            root: "/vendor",
            overlay_root: Some("/vendor/overlay"),
            policy: "vendor",
        },
        OverlayPartition {
            kind: PartitionKind::Odm,
            root: "/odm",
            overlay_root: Some("/odm/overlay"),
            policy: "odm",
        },
        OverlayPartition {
            kind: PartitionKind::Oem,
            root: "/oem",
            overlay_root: Some("/oem/overlay"),
            policy: "oem",
        },
        OverlayPartition {
            kind: PartitionKind::Product,
            root: "/product",
            overlay_root: Some("/product/overlay"),
            policy: "product",
        },
        OverlayPartition {
            kind: PartitionKind::SystemExt,
            root: "/system_ext",
            overlay_root: Some("/system_ext/overlay"),
            policy: "system",
        },
    ]
}

#[derive(Clone)]
struct OverlayCandidate {
    // Original OverlayScanner.ParsedOverlayInfo projection, not retained Package scan state.
    package_name: String,
    target_package_name: String,
    target_sdk_version: i32,
    is_static: bool,
    priority: i32,
    path: PathBuf,
    preinstalled_apex_path: Option<PathBuf>,
}

#[derive(Default)]
struct PartitionOverlayScanner {
    present: BTreeMap<String, OverlayCandidate>,
    excluded: BTreeSet<String>,
}

fn scan_partition_overlays(
    partition: OverlayPartition,
    active_apexes: &[OverlayActiveApex],
) -> Result<PartitionOverlayScanner, FrameworkOverlayBootstrapError> {
    let mut scanner = PartitionOverlayScanner::default();
    if let Some(overlay_root) = partition.overlay_root {
        scanner.scan_directory(Path::new(overlay_root))?;
    }
    for apex in active_apexes {
        if active_apex_partition(apex) == Some(partition.kind) {
            scanner.scan_directory(&apex.mount_path().join("overlay"))?;
        }
    }
    Ok(scanner)
}

fn active_apex_partition(apex: &OverlayActiveApex) -> Option<PartitionKind> {
    overlay_partitions()
        .into_iter()
        .find(|partition| {
            apex.preinstalled_path().starts_with(
                fs::canonicalize(partition.root).unwrap_or_else(|_| PathBuf::from(partition.root)),
            )
        })
        .map(|partition| partition.kind)
}

impl PartitionOverlayScanner {
    fn scan_directory(&mut self, directory: &Path) -> Result<(), FrameworkOverlayBootstrapError> {
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                // `OverlayScanner.scanDir` logs unreadable optional overlay directories and
                // continues. They are not evidence that an enabled immutable overlay exists.
                overlay_warning!(
                    "cannot enumerate optional framework overlay directory {}: {}",
                    directory.display(),
                    error
                );
                return Ok(());
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    overlay_warning!(
                        "cannot enumerate optional framework overlay directory {}: {}",
                        directory.display(),
                        error
                    );
                    continue;
                }
            };
            let path = entry.path();
            let metadata = match fs::metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) => {
                    overlay_warning!(
                        "cannot inspect framework overlay candidate {}: {}",
                        path.display(),
                        error
                    );
                    continue;
                }
            };
            if metadata.is_dir() {
                self.scan_directory(&path)?;
                continue;
            }
            if !metadata.is_file()
                || !path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .map(|extension| extension == "apk")
                    .unwrap_or(false)
            {
                continue;
            }
            let parsed = parse_apk_lite_path_without_certificates(
                &path,
                PARSE_IGNORE_OVERLAY_REQUIRED_SYSTEM_PROPERTY,
            );
            let manifest = match parsed {
                Ok(manifest) => manifest,
                // OverlayScanner logs individual malformed APKs and continues. If config.xml
                // requires one of them, `parse_overlay` below turns that absence into a hard
                // bootstrap failure rather than silently changing framework resources.
                Err(error) => {
                    overlay_warning!(
                        "cannot parse framework overlay candidate {}: {}",
                        path.display(),
                        error
                    );
                    continue;
                }
            };
            let Some(target_package_name) = manifest.target_package_name else { continue };
            let package_name = manifest.package_name.clone();
            if matches_required_system_properties(
                manifest.required_system_property_name.as_deref(),
                manifest.required_system_property_value.as_deref(),
            )
            .map_err(|cause| error(cause.to_string()))?
            {
                self.present.insert(
                    package_name,
                    OverlayCandidate {
                        package_name: manifest.package_name,
                        target_package_name,
                        target_sdk_version: manifest.target_sdk_version,
                        is_static: manifest.overlay_is_static,
                        priority: manifest.overlay_priority,
                        path,
                        preinstalled_apex_path: None,
                    },
                );
            } else {
                self.excluded.insert(package_name);
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
struct OverlayConfiguration {
    package_name: String,
    candidate: OverlayCandidate,
    enabled: bool,
    mutable: bool,
    policy: String,
}

struct OrderedOverlay {
    config_index: usize,
    configuration: OverlayConfiguration,
}

struct IdmapInvocation {
    enforce_overlayable: bool,
    policy: String,
    overlays: Vec<OverlayConfiguration>,
}

#[derive(Clone, Copy)]
enum ConfigurationSource<'a> {
    Zygote(&'a PartitionOverlayScanner),
    PackageManager(&'a BTreeMap<String, OverlayCandidate>),
}

impl ConfigurationSource<'_> {
    fn present(&self) -> &BTreeMap<String, OverlayCandidate> {
        match self {
            Self::Zygote(scanner) => &scanner.present,
            Self::PackageManager(packages) => packages,
        }
    }

    fn ignores_missing(&self, name: &str) -> bool {
        match self {
            Self::Zygote(scanner) => scanner.excluded.contains(name),
            Self::PackageManager(_) => true,
        }
    }
}

/// PackageProvider's system-overlay projection; no Package state or APK scanner is retained.
pub struct SystemOverlayPackage {
    /// Original parsed package name.
    pub package_name: String,
    /// Original parsed overlay target.
    pub target_package_name: String,
    /// Parsed target SDK.
    pub target_sdk_version: i32,
    /// Manifest static flag.
    pub is_static: bool,
    /// Manifest priority.
    pub priority: i32,
    /// Actual parsed base APK path, not a path synthesized from Package flags.
    pub path: PathBuf,
    /// Original preinstalled APEX path supplied by InitAppsHelper, when applicable.
    pub preinstalled_apex_path: Option<PathBuf>,
}

/// Core OverlayConfig's system-process configuration, consumed without reinterpreting policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SystemOverlayConfiguration {
    /// Default enabled state.
    pub enabled: bool,
    /// Whether OverlayManager may change enabled state and priority.
    pub mutable: bool,
    /// Original global configuration index.
    pub priority: i32,
}

/// Constructs the PackageProvider branch independently of the Zygote scanner/idmap result.
///
/// The caller supplies only parsed system overlays from its real scan. This construction function
/// does not yet publish OverlayConfig.sInstance or change the caller's scan-phase placement.
pub fn read_system_configurations(
    packages: impl IntoIterator<Item = SystemOverlayPackage>,
) -> Result<BTreeMap<String, SystemOverlayConfiguration>, FrameworkOverlayBootstrapError> {
    // The original constructor reads APEX metadata in both modes, even though only the scanner
    // uses its per-partition overlay directory list. Preserve that read and its diagnostics.
    let _active_apexes = overlay_active_apexes();
    let packages = packages
        .into_iter()
        .map(|package| {
            let candidate = OverlayCandidate {
                package_name: package.package_name,
                target_package_name: package.target_package_name,
                target_sdk_version: package.target_sdk_version,
                is_static: package.is_static,
                priority: package.priority,
                path: package.path,
                preinstalled_apex_path: package.preinstalled_apex_path,
            };
            (candidate.package_name.clone(), candidate)
        })
        .collect::<BTreeMap<_, _>>();
    let mut result = BTreeMap::new();
    let mut index = 0_i32;
    for partition in overlay_partitions() {
        let (configurations, _) = configured_partition_overlays(
            partition,
            ConfigurationSource::PackageManager(&packages),
        )?;
        for configuration in configurations {
            result.insert(
                configuration.package_name,
                SystemOverlayConfiguration {
                    enabled: configuration.enabled,
                    mutable: configuration.mutable,
                    priority: index,
                },
            );
            index = index
                .checked_add(1)
                .ok_or_else(|| error("OverlayConfig index overflow"))?;
        }
    }
    Ok(result)
}

fn configured_partition_overlays(
    partition: OverlayPartition,
    source: ConfigurationSource<'_>,
) -> Result<(Vec<OverlayConfiguration>, bool), FrameworkOverlayBootstrapError> {
    let Some(overlay_root) = partition.overlay_root else {
        return static_partition_overlays(partition, source).map(|overlays| (overlays, false));
    };
    let config_file = Path::new(overlay_root).join(OVERLAY_CONFIG_FILE);
    let exists = match config_file.try_exists() {
        Ok(exists) => exists,
        Err(error) => {
            // `File.exists()` simply returns false when this optional configuration cannot be
            // inspected, so use the static-manifest path after retaining the diagnostic.
            overlay_warning!(
                "cannot inspect optional OverlayConfig file {}: {}",
                config_file.display(),
                error
            );
            false
        }
    };
    if !exists {
        return static_partition_overlays(partition, source).map(|overlays| (overlays, false));
    }

    // `OverlayConfigParser` resolves this directory only when a `<merge>` is encountered. A
    // product with a valid top-level config but no `config/` include directory must therefore not
    // fail this phase merely because that unused directory is absent.
    let config_directory = Path::new(overlay_root).join(OVERLAY_CONFIG_DIRECTORY);
    let mut state = ConfigParseState::default();
    parse_config_file(
        &config_file,
        &config_directory,
        partition,
        source,
        &mut state,
        0,
    )?;
    Ok((state.configurations, true))
}

fn static_partition_overlays(
    partition: OverlayPartition,
    source: ConfigurationSource<'_>,
) -> Result<Vec<OverlayConfiguration>, FrameworkOverlayBootstrapError> {
    let partition_root =
        fs::canonicalize(partition.root).unwrap_or_else(|_| PathBuf::from(partition.root));
    let mut configurations = source
        .present()
        .values()
        .filter(|candidate| candidate.is_static)
        .filter(|candidate| match source {
            ConfigurationSource::Zygote(_) => true,
            ConfigurationSource::PackageManager(_) => {
                let path = candidate
                    .preinstalled_apex_path
                    .as_ref()
                    .unwrap_or(&candidate.path);
                fs::canonicalize(path)
                    .unwrap_or_else(|_| path.clone())
                    .starts_with(&partition_root)
            }
        })
        .cloned()
        .map(|candidate| OverlayConfiguration {
            package_name: candidate.package_name.clone(),
            candidate,
            enabled: true,
            mutable: false,
            policy: partition.policy.to_owned(),
        })
        .collect::<Vec<_>>();
    configurations.sort_by(|left, right| {
        left.candidate
            .target_package_name
            .encode_utf16()
            .cmp(right.candidate.target_package_name.encode_utf16())
            .then(
                left.candidate
                    .priority
                    .wrapping_sub(right.candidate.priority)
                    .cmp(&0),
            )
            .then_with(|| {
                left.candidate
                    .path
                    .to_string_lossy()
                    .encode_utf16()
                    .cmp(right.candidate.path.to_string_lossy().encode_utf16())
            })
    });
    Ok(configurations)
}

#[derive(Default)]
struct ConfigParseState {
    configurations: Vec<OverlayConfiguration>,
    configured_packages: BTreeSet<String>,
    found_mutable_overlay: bool,
}

fn parse_config_file(
    config_file: &Path,
    config_directory: &Path,
    partition: OverlayPartition,
    source: ConfigurationSource<'_>,
    state: &mut ConfigParseState,
    merge_depth: usize,
) -> Result<(), FrameworkOverlayBootstrapError> {
    let input = match fs::File::open(config_file) {
        Ok(input) => input,
        Err(error) => {
            // AOSP logs `FileReader` failures and retains whatever configuration was parsed from
            // earlier merged files; it does not turn an optional configuration read into a
            // synthetic immutable-overlay failure.
            overlay_warning!(
                "cannot open optional OverlayConfig file {}: {}",
                config_file.display(),
                error
            );
            return Ok(());
        }
    };
    let mut stack = Vec::<String>::new();
    let mut saw_root = false;
    let mut closed_root = false;
    for event in EventReader::new(input) {
        let event = match event {
            Ok(event) => event,
            Err(error) => {
                overlay_warning!(
                    "cannot parse optional OverlayConfig file {}: {}",
                    config_file.display(),
                    error
                );
                return Ok(());
            }
        };
        match event {
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                let element = name.local_name;
                if stack.is_empty() {
                    if saw_root || element != "config" {
                        overlay_warning!(
                            "expected one <config> root in {}, found <{}>",
                            config_file.display(),
                            element
                        );
                        return Ok(());
                    }
                    saw_root = true;
                } else if stack.len() == 1 && stack[0] == "config" {
                    match element.as_str() {
                        "merge" => parse_merge(
                            config_file,
                            config_directory,
                            partition,
                            source,
                            state,
                            merge_depth,
                            &attributes,
                        )?,
                        "overlay" => {
                            parse_overlay(config_file, partition, source, state, &attributes)?
                        }
                        _ => {}
                    }
                }
                stack.push(element);
            }
            XmlEvent::EndElement { name } => {
                let Some(start) = stack.pop() else {
                    overlay_warning!(
                        "unexpected </{}> in OverlayConfig file {}",
                        name.local_name,
                        config_file.display()
                    );
                    return Ok(());
                };
                if start != name.local_name {
                    overlay_warning!(
                        "mismatched </{}> for <{}> in OverlayConfig file {}",
                        name.local_name,
                        start,
                        config_file.display()
                    );
                    return Ok(());
                }
                if stack.is_empty() {
                    closed_root = true;
                }
            }
            XmlEvent::EndDocument => break,
            _ => {}
        }
    }
    if !saw_root || !closed_root || !stack.is_empty() {
        overlay_warning!(
            "OverlayConfig file {} has no complete <config> document",
            config_file.display()
        );
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn parse_merge(
    config_file: &Path,
    config_directory: &Path,
    partition: OverlayPartition,
    source: ConfigurationSource<'_>,
    state: &mut ConfigParseState,
    merge_depth: usize,
    attributes: &[OwnedAttribute],
) -> Result<(), FrameworkOverlayBootstrapError> {
    let path = attribute(attributes, "path").ok_or_else(|| {
        error(format!(
            "<merge> without path in OverlayConfig file {}",
            config_file.display()
        ))
    })?;
    if path.starts_with('/') {
        return Err(error(format!(
            "absolute OverlayConfig <merge> path {path:?} in {}",
            config_file.display()
        )));
    }
    if merge_depth == MAXIMUM_MERGE_DEPTH {
        return Err(error(format!(
            "maximum OverlayConfig <merge> depth exceeded in {}",
            config_file.display()
        )));
    }
    let config_directory = config_directory.canonicalize().map_err(|io_error| {
        error(format!(
            "cannot canonicalize OverlayConfig directory {}: {io_error}",
            config_directory.display()
        ))
    })?;
    let included = config_directory
        .join(path)
        .canonicalize()
        .map_err(|io_error| {
            error(format!(
                "cannot resolve OverlayConfig <merge> path {path:?} in {}: {io_error}",
                config_file.display()
            ))
        })?;
    if !included.starts_with(&config_directory) {
        return Err(error(format!(
            "OverlayConfig <merge> path {} escapes {}",
            included.display(),
            config_directory.display()
        )));
    }
    if !included.is_file() {
        return Err(error(format!(
            "OverlayConfig <merge> path {} is not a file",
            included.display()
        )));
    }
    parse_config_file(
        &included,
        &config_directory,
        partition,
        source,
        state,
        merge_depth + 1,
    )
}

fn parse_overlay(
    config_file: &Path,
    partition: OverlayPartition,
    source: ConfigurationSource<'_>,
    state: &mut ConfigParseState,
    attributes: &[OwnedAttribute],
) -> Result<(), FrameworkOverlayBootstrapError> {
    let package_name = attribute(attributes, "package").ok_or_else(|| {
        error(format!(
            "<overlay> without package in OverlayConfig file {}",
            config_file.display()
        ))
    })?;
    let Some(candidate) = source.present().get(package_name).cloned() else {
        if source.ignores_missing(package_name) {
            return Ok(());
        }
        return Err(error(format!(
            "OverlayConfig package {package_name:?} is not present in partition {}",
            partition.root
        )));
    };
    if matches!(source, ConfigurationSource::Zygote(_)) {
        let present_in_overlay_directory = partition
            .overlay_root
            .map(|root| {
                let root = fs::canonicalize(root).unwrap_or_else(|_| PathBuf::from(root));
                let path =
                    fs::canonicalize(&candidate.path).unwrap_or_else(|_| candidate.path.clone());
                path.starts_with(root)
            })
            .unwrap_or(false);
        if !present_in_overlay_directory {
            return Err(error(format!(
                "OverlayConfig package {package_name:?} is outside partition overlay directory"
            )));
        }
    }
    if !state.configured_packages.insert(package_name.to_owned()) {
        return Err(error(format!(
            "OverlayConfig package {package_name:?} is configured multiple times in partition {}",
            partition.root
        )));
    }
    let enabled = attribute(attributes, "enabled")
        .map(|value| value != "false")
        .unwrap_or(false);
    let mutable = attribute(attributes, "mutable") != Some("false");
    if !mutable && state.found_mutable_overlay {
        return Err(error(format!(
            "immutable OverlayConfig package {package_name:?} follows a mutable overlay in partition {}",
            partition.root
        )));
    }
    if mutable {
        state.found_mutable_overlay = true;
    } else if !enabled {
        overlay_warning!("found default-disabled immutable overlay {}", package_name);
    }
    state.configurations.push(OverlayConfiguration {
        package_name: package_name.to_owned(),
        candidate,
        enabled,
        mutable,
        policy: partition.policy.to_owned(),
    });
    Ok(())
}

fn attribute<'a>(attributes: &'a [OwnedAttribute], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .rev()
        .find(|attribute| attribute.name.local_name == name)
        .map(|attribute| attribute.value.as_str())
}

fn create_idmaps(
    framework_res_apk: &Path,
    overlays: &[PathBuf],
    policy: &str,
    enforce_overlayable: bool,
) -> Result<Vec<PathBuf>, FrameworkOverlayBootstrapError> {
    let framework = path_c_string(framework_res_apk)?;
    let overlays = overlays
        .iter()
        .map(|path| path_c_string(path))
        .collect::<Result<Vec<_>, _>>()?;
    let overlay_pointers = overlays
        .iter()
        .map(|path| path.as_ptr())
        .collect::<Vec<_>>();
    let public_policy = CString::new("public").expect("static idmap policy has no NUL");
    let partition_policy = CString::new(policy)
        .map_err(|_| error("OverlayConfig partition policy contains an embedded NUL".to_owned()))?;
    let policy_pointers = [public_policy.as_ptr(), partition_policy.as_ptr()];
    let mut callback = IdmapCallbackState::default();
    let mut error_buffer = [0 as c_char; 512];
    // SAFETY: all C strings and the callback state remain live for this synchronous call. The
    // callback copies idmap paths and catches panics before they can cross the C ABI.
    let result = unsafe {
        native_overlay_config_create_framework_idmaps(
            framework.as_ptr(),
            overlay_pointers.as_ptr(),
            overlay_pointers.len(),
            policy_pointers.as_ptr(),
            policy_pointers.len(),
            enforce_overlayable,
            collect_idmap_path,
            (&mut callback as *mut IdmapCallbackState).cast(),
            error_buffer.as_mut_ptr(),
            error_buffer.len(),
        )
    };
    if let Some(callback_error) = callback.error {
        return Err(error(callback_error));
    }
    if result != 0 {
        let detail = c_string(error_buffer.as_ptr(), "idmap bridge error")
            .unwrap_or_else(|_| "idmap bridge failed without a diagnostic".to_owned());
        return Err(error(detail));
    }
    Ok(callback.paths)
}

#[derive(Default)]
struct IdmapCallbackState {
    paths: Vec<PathBuf>,
    error: Option<String>,
}

unsafe extern "C" fn collect_idmap_path(context: *mut c_void, path: *const c_char) -> bool {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let state = context
            .cast::<IdmapCallbackState>()
            .as_mut()
            .ok_or_else(|| "idmap bridge returned a null callback context".to_owned())?;
        if state.error.is_some() {
            return Ok(());
        }
        let path = c_string(path, "idmap path")?;
        if path.is_empty() || !Path::new(&path).is_absolute() {
            return Err("idmap bridge returned a non-absolute idmap path".to_owned());
        }
        state.paths.push(PathBuf::from(path));
        Ok(())
    }));
    match result {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            if let Some(state) = context.cast::<IdmapCallbackState>().as_mut() {
                state.error = Some(error);
            }
            false
        }
        Err(_) => {
            if let Some(state) = context.cast::<IdmapCallbackState>().as_mut() {
                state.error = Some("idmap path callback panicked across native ABI".to_owned());
            }
            false
        }
    }
}

fn path_c_string(path: &Path) -> Result<CString, FrameworkOverlayBootstrapError> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| error(format!("path {} contains an embedded NUL", path.display())))
}

fn c_string(value: *const c_char, label: &str) -> Result<String, String> {
    if value.is_null() {
        return Err(format!("idmap bridge returned null {label}"));
    }
    // SAFETY: the bridge owns a NUL-terminated string for the callback duration.
    unsafe { CStr::from_ptr(value) }
        .to_str()
        .map(str::to_owned)
        .map_err(|_| format!("idmap bridge returned non-UTF-8 {label}"))
}

fn error(message: impl Into<String>) -> FrameworkOverlayBootstrapError {
    FrameworkOverlayBootstrapError(message.into())
}
