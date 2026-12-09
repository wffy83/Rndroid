// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
#[cfg(target_os = "android")]
use std::ffi::CStr;
use std::fmt;
use std::fs;
use std::io::{self, Read};
#[cfg(target_os = "android")]
use std::os::raw::c_char;
use std::path::{Path, PathBuf};
use xml::attribute::OwnedAttribute;
use xml::reader::{EventReader, XmlEvent};

const FEATURE_ADOPTABLE_STORAGE: &str = "android.software.adoptable_storage";
const FEATURE_APP_ENUMERATION: &str = "android.software.app_enumeration";
const FEATURE_EROFS: &str = "android.software.erofs";
const FEATURE_EROFS_LEGACY: &str = "android.software.erofs_legacy";
const FEATURE_FILE_BASED_ENCRYPTION: &str = "android.software.file_based_encryption";
const FEATURE_INCREMENTAL_DELIVERY: &str = "android.software.incremental_delivery";
const FEATURE_IPSEC_TUNNEL_MIGRATION: &str = "android.software.ipsec_tunnel_migration";
const FEATURE_IPSEC_TUNNELS: &str = "android.software.ipsec_tunnels";
const FEATURE_RAM_LOW: &str = "android.hardware.ram.low";
const FEATURE_RAM_NORMAL: &str = "android.hardware.ram.normal";
const FEATURE_SECURELY_REMOVES_USERS: &str = "android.software.securely_removes_users";

/// Available feature names and maximum declared versions from Android system configuration.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FeatureRegistry {
    available: BTreeMap<String, i32>,
    unavailable: BTreeSet<String>,
}

impl FeatureRegistry {
    /// AOSP keeps the highest version when multiple partitions declare the same feature.
    pub fn add(&mut self, name: impl Into<String>, version: i32) {
        self.available
            .entry(name.into())
            .and_modify(|current| *current = (*current).max(version))
            .or_insert(version);
    }

    /// Records a feature removed after each configuration file has been processed.
    pub fn mark_unavailable(&mut self, name: impl Into<String>) {
        self.unavailable.insert(name.into());
    }

    /// Applies all retained `unavailable-feature` declarations.
    pub fn apply_unavailable(&mut self) {
        for name in &self.unavailable {
            self.available.remove(name);
        }
    }

    /// Returns true when a feature exists at least at the requested version.
    pub fn has(&self, name: &str, minimum_version: i32) -> bool {
        matches!(self.available.get(name), Some(version) if *version >= minimum_version)
    }

    /// Returns the highest declared version.
    pub fn version(&self, name: &str) -> Option<i32> {
        self.available.get(name).copied()
    }

    /// Number of available feature names.
    pub fn len(&self) -> usize {
        self.available.len()
    }

    /// Whether no features are available.
    pub fn is_empty(&self) -> bool {
        self.available.is_empty()
    }

    /// Iterates exact names and versions.
    pub fn iter(&self) -> impl Iterator<Item = (&str, i32)> {
        self.available
            .iter()
            .map(|(name, version)| (name.as_str(), *version))
    }

    /// Parses one feature-only `permissions` or `config` document.
    pub fn parse_file(
        &mut self,
        reader: impl Read,
        low_ram: bool,
    ) -> Result<(), FeatureParseError> {
        let mut depth = 0_usize;
        let mut saw_root = false;
        for event in EventReader::new(reader) {
            match event.map_err(FeatureParseError::Xml)? {
                XmlEvent::StartElement {
                    name, attributes, ..
                } => {
                    depth += 1;
                    if depth == 1 {
                        if saw_root
                            || (name.local_name != "permissions" && name.local_name != "config")
                        {
                            return Err(FeatureParseError::UnexpectedRoot(name.local_name));
                        }
                        saw_root = true;
                    } else if depth == 2 {
                        self.parse_element(&name.local_name, &attributes, low_ram);
                    }
                }
                XmlEvent::EndElement { .. } => {
                    depth = depth
                        .checked_sub(1)
                        .ok_or(FeatureParseError::DepthUnderflow)?;
                }
                _ => {}
            }
        }
        if !saw_root {
            return Err(FeatureParseError::MissingRoot);
        }
        Ok(())
    }

    pub(crate) fn parse_element(
        &mut self,
        element: &str,
        attributes: &[OwnedAttribute],
        low_ram: bool,
    ) {
        match element {
            "feature" => {
                let Some(name) = attribute(attributes, "name") else {
                    return;
                };
                // XmlUtils.readIntAttribute(..., 0) retains zero for malformed values.
                let version = attribute(attributes, "version")
                    .and_then(|value| value.parse::<i32>().ok())
                    .unwrap_or(0);
                // SystemConfig compares the literal string "true", case-sensitively.
                let excluded = low_ram && attribute(attributes, "notLowRam") == Some("true");
                if !excluded {
                    self.add(name, version);
                }
            }
            "unavailable-feature" => {
                if let Some(name) = attribute(attributes, "name") {
                    self.mark_unavailable(name);
                }
            }
            _ => {}
        }
    }

    /// Adds features synthesized from storage, memory, kernel, and property state.
    pub fn apply_runtime_environment(&mut self, environment: &FeatureEnvironment) {
        if environment.file_encrypted {
            self.add(FEATURE_FILE_BASED_ENCRYPTION, 0);
            self.add(FEATURE_SECURELY_REMOVES_USERS, 0);
        }
        if environment.adoptable_storage {
            self.add(FEATURE_ADOPTABLE_STORAGE, 0);
        }
        self.add(
            if environment.low_ram {
                FEATURE_RAM_LOW
            } else {
                FEATURE_RAM_NORMAL
            },
            0,
        );
        if environment.incremental_version > 0 {
            self.add(
                FEATURE_INCREMENTAL_DELIVERY,
                environment.incremental_version,
            );
        }
        if environment.app_enumeration_enabled {
            self.add(FEATURE_APP_ENUMERATION, 0);
        }
        if environment.device_initial_sdk >= 29 {
            self.add(FEATURE_IPSEC_TUNNELS, 0);
        }
        if environment.vendor_api_level > 33 {
            self.add(FEATURE_IPSEC_TUNNEL_MIGRATION, 0);
        }
        if environment.erofs_supported {
            if environment.kernel_version >= (5, 10) {
                self.add(FEATURE_EROFS, 0);
            } else if environment.kernel_version >= (4, 19) {
                self.add(FEATURE_EROFS_LEGACY, 0);
            }
        }
    }
}

/// Runtime inputs used by AOSP `SystemConfig` to synthesize non-XML features.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeatureEnvironment {
    pub file_encrypted: bool,
    pub adoptable_storage: bool,
    pub low_ram: bool,
    pub incremental_version: i32,
    pub app_enumeration_enabled: bool,
    pub device_initial_sdk: i32,
    pub vendor_api_level: i32,
    pub erofs_supported: bool,
    pub kernel_version: (i32, i32),
    pub vendor_sku: String,
    pub hardware_sku: String,
}

#[cfg(target_os = "android")]
impl FeatureEnvironment {
    /// Reads the same Android properties and mature IncFS C ABI used by Java `SystemConfig`.
    pub fn detect() -> Result<Self, FeatureEnvironmentError> {
        let debuggable = property_i32("ro.debuggable", 0)? == 1;
        let low_ram = property_bool("ro.config.low_ram", false)?
            || (debuggable && property_bool("debug.force_low_ram", false)?);
        let encrypted = property("ro.crypto.state")?.as_deref() == Some("encrypted");
        let file_encrypted = encrypted && property("ro.crypto.type")?.as_deref() == Some("file");
        let adoptable_storage = match property("persist.sys.adoptable")?.as_deref() {
            Some("force_on") => true,
            Some("force_off") => false,
            _ => property_bool("vold.has_adoptable", false)?,
        };
        let device_initial_sdk = property_i32("ro.product.first_api_level", 0)?;
        let vendor_api_level = property_i32("ro.vendor.api_level", device_initial_sdk)?;
        // SystemConfig.java delegates to VintfRuntimeInfo.getKernelVersion(), whose native
        // owner reads uname(2).  /proc/sys/kernel/osrelease can be denied by the recovery proc
        // policy even though the original uname path is available to system_server.
        let kernel_version = parse_kernel_version(
            &kernel_release().map_err(FeatureEnvironmentError::KernelRelease)?,
        );
        let incremental_version = unsafe {
            // SAFETY: libincfs exposes these argument-free process-wide queries as a stable C ABI.
            if IncFs_IsEnabled() {
                if IncFs_Features() & INCFS_FEATURE_V2 != 0 {
                    2
                } else {
                    1
                }
            } else {
                0
            }
        };
        Ok(Self {
            file_encrypted,
            adoptable_storage,
            low_ram,
            incremental_version,
            app_enumeration_enabled: true,
            device_initial_sdk,
            vendor_api_level,
            erofs_supported: Path::new("/sys/fs/erofs").exists(),
            kernel_version,
            vendor_sku: property("ro.boot.product.vendor.sku")?.unwrap_or_default(),
            hardware_sku: property("ro.boot.product.hardware.sku")?.unwrap_or_default(),
        })
    }
}

#[cfg(target_os = "android")]
#[repr(C)]
struct UtsName {
    sysname: [c_char; 65],
    nodename: [c_char; 65],
    release: [c_char; 65],
    version: [c_char; 65],
    machine: [c_char; 65],
    domainname: [c_char; 65],
}

#[cfg(target_os = "android")]
extern "C" {
    fn uname(name: *mut UtsName) -> i32;
}

#[cfg(target_os = "android")]
fn kernel_release() -> io::Result<String> {
    let mut name = std::mem::MaybeUninit::<UtsName>::zeroed();
    // SAFETY: uname initializes the fixed-size utsname structure on success.
    let result = unsafe { uname(name.as_mut_ptr()) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: uname succeeded and release is NUL-terminated by the kernel ABI.
    let name = unsafe { name.assume_init() };
    let release = unsafe { CStr::from_ptr(name.release.as_ptr()) };
    Ok(release.to_string_lossy().into_owned())
}

#[cfg(target_os = "android")]
const INCFS_FEATURE_V2: i32 = 1 << 1;

#[cfg(target_os = "android")]
extern "C" {
    fn IncFs_IsEnabled() -> bool;
    fn IncFs_Features() -> i32;
}

#[cfg(target_os = "android")]
fn property(name: &str) -> Result<Option<String>, FeatureEnvironmentError> {
    rustutils::system_properties::read(name)
        .map_err(|error| FeatureEnvironmentError::Property(name.to_owned(), error.to_string()))
}

#[cfg(target_os = "android")]
fn property_bool(name: &str, default: bool) -> Result<bool, FeatureEnvironmentError> {
    rustutils::system_properties::read_bool(name, default)
        .map_err(|error| FeatureEnvironmentError::Property(name.to_owned(), error.to_string()))
}

#[cfg(target_os = "android")]
fn property_i32(name: &str, default: i32) -> Result<i32, FeatureEnvironmentError> {
    Ok(property(name)?
        .and_then(|value| value.parse().ok())
        .unwrap_or(default))
}

#[cfg(any(target_os = "android", test))]
fn parse_kernel_version(release: &str) -> (i32, i32) {
    let mut parts = release.trim().split('.');
    let major = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    (major, minor)
}

/// Failure to obtain a runtime feature input on Android.
#[derive(Debug)]
pub enum FeatureEnvironmentError {
    Property(String, String),
    KernelRelease(io::Error),
}

impl fmt::Display for FeatureEnvironmentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Property(name, error) => write!(formatter, "property {name}: {error}"),
            Self::KernelRelease(error) => write!(formatter, "kernel release: {error}"),
        }
    }
}

impl std::error::Error for FeatureEnvironmentError {}

/// Validation failure in one feature-only XML document.
#[derive(Debug)]
pub enum FeatureParseError {
    Xml(xml::reader::Error),
    MissingRoot,
    UnexpectedRoot(String),
    DepthUnderflow,
}

impl fmt::Display for FeatureParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Xml(error) => write!(formatter, "feature XML: {error}"),
            Self::MissingRoot => formatter.write_str("feature XML has no root element"),
            Self::UnexpectedRoot(root) => {
                write!(
                    formatter,
                    "feature XML root {root:?} is not permissions or config"
                )
            }
            Self::DepthUnderflow => formatter.write_str("feature XML depth underflow"),
        }
    }
}

impl std::error::Error for FeatureParseError {}

/// Non-fatal failure for one configuration file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeatureFileWarning {
    pub path: PathBuf,
    pub message: String,
}

/// Feature projection of the shared SystemConfig snapshot.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FeatureLoad {
    pub registry: FeatureRegistry,
    pub warnings: Vec<FeatureFileWarning>,
}

impl FeatureLoad {
    /// Reads caller-supplied directories using AOSP per-directory file ordering.
    pub fn read_directories(
        directories: &[impl AsRef<Path>],
        low_ram: bool,
    ) -> Result<Self, io::Error> {
        let mut load = Self::default();
        for directory in directories {
            for path in super::configuration_files(directory.as_ref())? {
                match fs::File::open(&path)
                    .map_err(FeatureFileError::Io)
                    .and_then(|file| {
                        load.registry
                            .parse_file(file, low_ram)
                            .map_err(FeatureFileError::Parse)
                    }) {
                    Ok(()) => {}
                    Err(error) => load.warnings.push(FeatureFileWarning {
                        path,
                        message: error.to_string(),
                    }),
                }
                load.registry.apply_unavailable();
            }
        }
        Ok(load)
    }

    /// Returns the feature projection of the one process-shared Android SystemConfig instance.
    #[cfg(target_os = "android")]
    pub fn read_android_device() -> Result<Self, FeatureDeviceLoadError> {
        let config =
            super::android_system_config().map_err(FeatureDeviceLoadError::SystemConfig)?;
        Ok(Self {
            registry: config.features().clone(),
            warnings: config
                .warnings()
                .iter()
                .map(|warning| FeatureFileWarning {
                    path: warning.path().to_owned(),
                    message: warning.message().to_owned(),
                })
                .collect(),
        })
    }
}

/// Failure to load the live shared SystemConfig owner.
#[derive(Debug)]
pub enum FeatureDeviceLoadError {
    SystemConfig(super::SystemConfigLoadError),
}

impl fmt::Display for FeatureDeviceLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SystemConfig(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for FeatureDeviceLoadError {}

#[derive(Debug)]
enum FeatureFileError {
    Io(io::Error),
    Parse(FeatureParseError),
}

impl fmt::Display for FeatureFileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(formatter),
            Self::Parse(error) => error.fmt(formatter),
        }
    }
}

fn attribute<'a>(attributes: &'a [OwnedAttribute], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|attribute| attribute.name.local_name == name)
        .map(|attribute| attribute.value.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retains_max_version_and_literal_not_low_ram_semantics() {
        let xml = br#"<permissions>
            <feature name="camera" version="bad"/>
            <feature name="camera" version="3"/>
            <feature name="case" notLowRam="TRUE"/>
            <feature name="excluded" notLowRam="true"/>
        </permissions>"#;
        let mut registry = FeatureRegistry::default();
        registry.parse_file(xml.as_slice(), true).unwrap();
        assert_eq!(registry.version("camera"), Some(3));
        assert!(registry.has("case", 0));
        assert!(!registry.has("excluded", 0));
    }

    #[test]
    fn runtime_additions_are_removed_by_retained_unavailable_set() {
        let mut registry = FeatureRegistry::default();
        registry.mark_unavailable(FEATURE_ADOPTABLE_STORAGE);
        registry.apply_runtime_environment(&FeatureEnvironment {
            file_encrypted: true,
            adoptable_storage: true,
            low_ram: false,
            incremental_version: 2,
            app_enumeration_enabled: true,
            device_initial_sdk: 34,
            vendor_api_level: 34,
            erofs_supported: true,
            kernel_version: (6, 1),
            vendor_sku: String::new(),
            hardware_sku: String::new(),
        });
        registry.apply_unavailable();
        assert!(registry.has(FEATURE_FILE_BASED_ENCRYPTION, 0));
        assert!(!registry.has(FEATURE_ADOPTABLE_STORAGE, 0));
        assert!(registry.has(FEATURE_EROFS, 0));
    }

    #[test]
    fn parses_kernel_prefix() {
        assert_eq!(parse_kernel_version("6.1.0-android14"), (6, 1));
        assert_eq!(parse_kernel_version("bad"), (0, 0));
    }
}
