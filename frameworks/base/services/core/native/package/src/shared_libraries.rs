// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 Package-owned shared-library configuration, providers, and dependency resolution.
//!
//! This translates `SystemConfig` and `SharedLibrariesImpl` semantics into one owner-local
//! snapshot. It retains library search order and provider identity
//! without recreating Java `SharedLibraryInfo` objects or exposing a cross-owner framework.
//! Java boot-classpath compatibility mutations retire with VM execution. Native packages keep
//! their declared dependencies, including original file-data consumers, and required failures.

use super::settings::CertificateBytes;
use super::manifest::{PackageManifest, PackageManifestRegistry, VersionedLibraryDependency};
use super::settings::{PackageSettingRecord, PackageSettingsRegistry};
use super::user_state::PackageUserStateRegistry;
#[cfg(target_os = "android")]
use native_framework::native_package_utils::sha256_digest_bytes as sha256;
#[cfg(not(target_os = "android"))]
use openssl::sha::sha256;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use xml::attribute::OwnedAttribute;
use xml::reader::{EventReader, XmlEvent};

const VERSION_UNDEFINED: i64 = -1;

/// Built-in Java/native library declared by Android `SystemConfig`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BuiltInLibrary {
    name: String,
    file: PathBuf,
    dependencies: Vec<String>,
    native: bool,
}

impl BuiltInLibrary {
    /// Exact `uses-library` or `uses-native-library` name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Jar path or native soname supplied to the application loader.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Declared built-in dependencies in configuration order.
    pub fn dependencies(&self) -> &[String] {
        &self.dependencies
    }

    /// Whether the entry came from a public native-library list.
    pub fn is_native(&self) -> bool {
        self.native
    }
}

/// Ordered built-in library authority reconstructed from partition and APEX configuration.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SharedLibraryConfig {
    libraries: BTreeMap<String, BuiltInLibrary>,
    order: Vec<String>,
    current_sdk: i32,
}

impl SharedLibraryConfig {
    /// Creates an empty Android release configuration for the supplied SDK level.
    pub fn new(current_sdk: i32) -> Self {
        Self {
            current_sdk,
            ..Self::default()
        }
    }

    /// Parses one `permissions`/`config` XML source. Missing or inapplicable entries are ignored
    /// exactly as `SystemConfig` ignores them while continuing the file.
    pub fn parse_file_with_exists<F>(
        &mut self,
        reader: impl Read,
        mut file_exists: F,
    ) -> Result<(), SharedLibraryConfigError>
    where
        F: FnMut(&Path) -> bool,
    {
        let mut depth = 0_usize;
        let mut saw_root = false;
        for event in EventReader::new(reader) {
            match event.map_err(SharedLibraryConfigError::Xml)? {
                XmlEvent::StartElement {
                    name, attributes, ..
                } => {
                    depth += 1;
                    if depth == 1 {
                        if saw_root
                            || (name.local_name != "permissions" && name.local_name != "config")
                        {
                            return Err(SharedLibraryConfigError::UnexpectedRoot(name.local_name));
                        }
                        saw_root = true;
                    } else if depth == 2
                        && (name.local_name == "library" || name.local_name == "apex-library")
                    {
                        self.parse_library(&attributes, &mut file_exists);
                    }
                }
                XmlEvent::EndElement { .. } => {
                    depth = depth
                        .checked_sub(1)
                        .ok_or(SharedLibraryConfigError::DepthUnderflow)?;
                }
                _ => {}
            }
        }
        if !saw_root {
            return Err(SharedLibraryConfigError::MissingRoot);
        }
        Ok(())
    }

    /// Parses one public native-library list (`soname [abi]` per non-comment line).
    pub fn parse_public_native_libraries(&mut self, reader: impl Read) -> Result<(), io::Error> {
        for line in BufReader::new(reader).lines() {
            let line = line?;
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some(soname) = line.split_whitespace().next() else {
                continue;
            };
            self.insert(BuiltInLibrary {
                name: soname.to_owned(),
                file: PathBuf::from(soname),
                dependencies: Vec::new(),
                native: true,
            });
        }
        Ok(())
    }

    /// Exact configured entry after partition precedence has been applied.
    pub fn library(&self, name: &str) -> Option<&BuiltInLibrary> {
        self.libraries.get(name)
    }

    /// Entries in Android file/insertion order; overwriting an entry keeps its original position.
    pub fn libraries(&self) -> impl Iterator<Item = &BuiltInLibrary> {
        self.order
            .iter()
            .filter_map(|name| self.libraries.get(name))
    }

    /// Number of configured names.
    pub fn len(&self) -> usize {
        self.libraries.len()
    }

    /// Whether no built-in libraries were configured.
    pub fn is_empty(&self) -> bool {
        self.libraries.is_empty()
    }

    fn parse_library<F>(&mut self, attributes: &[OwnedAttribute], file_exists: &mut F)
    where
        F: FnMut(&Path) -> bool,
    {
        let (Some(name), Some(file)) = (
            attribute(attributes, "name"),
            attribute(attributes, "file"),
        ) else {
            return;
        };
        if !sdk_at_least(self.current_sdk, attribute(attributes, "min-device-sdk"))
            || !sdk_at_most(self.current_sdk, attribute(attributes, "max-device-sdk"))
            || !file_exists(Path::new(file))
        {
            return;
        }
        self.insert(BuiltInLibrary {
            name: name.to_owned(),
            file: PathBuf::from(file),
            dependencies: attribute(attributes, "dependency")
                .map(|dependencies| dependencies.split(':').map(str::to_owned).collect())
                .unwrap_or_default(),
            native: false,
        });
    }

    fn insert(&mut self, library: BuiltInLibrary) {
        if !self.libraries.contains_key(&library.name) {
            self.order.push(library.name.clone());
        }
        self.libraries.insert(library.name.clone(), library);
    }
}

/// One non-fatal configuration file failure.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SharedLibraryConfigWarning {
    path: PathBuf,
    message: String,
}

impl SharedLibraryConfigWarning {
    /// Source path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Parse/open diagnostic.
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// Complete configuration load plus per-file warnings.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SharedLibraryConfigLoad {
    /// Successfully reconstructed built-in library map.
    pub config: SharedLibraryConfig,
    /// Files skipped after an open or parse failure.
    pub warnings: Vec<SharedLibraryConfigWarning>,
}

impl SharedLibraryConfigLoad {
    /// Reads XML directories in supplied Android precedence order, with `platform.xml` last in
    /// each directory, then reads supplied public-native-library lists.
    pub fn read(
        current_sdk: i32,
        xml_directories: &[impl AsRef<Path>],
        native_library_lists: &[impl AsRef<Path>],
    ) -> Result<Self, io::Error> {
        let mut load = Self {
            config: SharedLibraryConfig::new(current_sdk),
            warnings: Vec::new(),
        };
        for directory in xml_directories {
            load.read_directory(directory.as_ref())?;
        }
        for path in native_library_lists {
            let path = path.as_ref();
            match fs::File::open(path)
                .and_then(|file| load.config.parse_public_native_libraries(file))
            {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => load.warnings.push(SharedLibraryConfigWarning {
                    path: path.to_owned(),
                    message: error.to_string(),
                }),
            }
        }
        Ok(load)
    }

    /// Loads the Android 14 system/vendor/odm/product/system_ext and active-APEX library sources,
    /// followed by the public native-library lists.
    #[cfg(target_os = "android")]
    pub fn read_android_device() -> Result<Self, SharedLibraryDeviceLoadError> {
        let shared = crate::native_system_config::android_system_config()
            .map_err(|error| SharedLibraryDeviceLoadError::SystemConfig(error.to_string()))?;
        let authority = shared.shared_libraries();
        let mut config = SharedLibraryConfig::new(authority.current_sdk());
        for library in authority.libraries() {
            config.insert(BuiltInLibrary {
                name: library.name().to_owned(),
                file: library.file().to_owned(),
                dependencies: library.dependencies().to_vec(),
                native: library.is_native(),
            });
        }
        Ok(Self {
            config,
            warnings: shared
                .warnings()
                .iter()
                .map(|warning| SharedLibraryConfigWarning {
                    path: warning.path().to_owned(),
                    message: warning.message().to_owned(),
                })
                .collect(),
        })
    }

    fn read_directory(&mut self, directory: &Path) -> Result<(), io::Error> {
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        let mut files = Vec::new();
        let mut platform = None;
        for entry in entries {
            let path = entry?.path();
            if !path.is_file() || path.extension().and_then(|value| value.to_str()) != Some("xml") {
                continue;
            }
            if path.file_name().and_then(|value| value.to_str()) == Some("platform.xml") {
                platform = Some(path);
            } else {
                files.push(path);
            }
        }
        files.sort();
        if let Some(platform) = platform {
            files.push(platform);
        }
        for path in files {
            match fs::File::open(&path)
                .map_err(ConfigFileError::Io)
                .and_then(|file| {
                    self.config
                        .parse_file_with_exists(file, Path::exists)
                        .map_err(ConfigFileError::Parse)
                }) {
                Ok(()) => {}
                Err(error) => self.warnings.push(SharedLibraryConfigWarning {
                    path,
                    message: error.to_string(),
                }),
            }
        }
        Ok(())
    }
}

/// Failure to obtain live Android shared-library configuration inputs.
#[cfg(target_os = "android")]
#[derive(Debug)]
pub enum SharedLibraryDeviceLoadError {
    /// The process-shared SystemConfig owner could not be constructed.
    SystemConfig(String),
}

#[cfg(target_os = "android")]
impl fmt::Display for SharedLibraryDeviceLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SystemConfig(error) => formatter.write_str(error),
        }
    }
}

#[cfg(target_os = "android")]
impl std::error::Error for SharedLibraryDeviceLoadError {}

/// Malformed shared-library configuration XML.
#[derive(Debug)]
pub enum SharedLibraryConfigError {
    /// XML tokenizer failure.
    Xml(xml::reader::Error),
    /// Document contained no root.
    MissingRoot,
    /// Root was neither `<permissions>` nor `<config>`.
    UnexpectedRoot(String),
    /// End event escaped the root.
    DepthUnderflow,
}

impl fmt::Display for SharedLibraryConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Xml(error) => write!(formatter, "shared-library config XML: {error}"),
            Self::MissingRoot => formatter.write_str("shared-library config has no root"),
            Self::UnexpectedRoot(root) => {
                write!(
                    formatter,
                    "shared-library config has unexpected root {root:?}"
                )
            }
            Self::DepthUnderflow => formatter.write_str("shared-library config depth underflow"),
        }
    }
}

impl std::error::Error for SharedLibraryConfigError {}

#[derive(Debug)]
enum ConfigFileError {
    Io(io::Error),
    Parse(SharedLibraryConfigError),
}

impl fmt::Display for ConfigFileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(formatter),
            Self::Parse(error) => error.fmt(formatter),
        }
    }
}

/// Shared-library implementation type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SharedLibraryKind {
    /// Jar or public native library from `SystemConfig`.
    BuiltIn,
    /// Unversioned library exported by a system APK's `<library>` tag.
    Dynamic,
    /// Versioned `<static-library>` APK.
    Static,
    /// Versioned `<sdk-library>` APK.
    Sdk,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct LibraryKey {
    name: String,
    version: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ProviderSigning {
    current: std::sync::Arc<Vec<CertificateBytes>>,
    past: std::sync::Arc<Vec<CertificateBytes>>,
}

impl ProviderSigning {
    pub(crate) fn new(current: Vec<CertificateBytes>, past: Vec<CertificateBytes>) -> Self {
        Self { current: std::sync::Arc::new(current), past: std::sync::Arc::new(past) }
    }

    fn from_setting(setting: &PackageSettingRecord) -> Self {
        Self { current: setting.shared_current_signing_certificates(),
            past: setting.shared_past_signing_certificates() }
    }

    fn is_valid(&self) -> bool {
        !self.current.is_empty()
            && self
                .current
                .iter()
                .all(|certificate| !certificate.is_empty())
    }

    fn has_sha256_certificate(&self, digest: &[u8]) -> bool {
        if self.past.len() > 1
            && self.past[..self.past.len() - 1]
                .iter()
                .any(|certificate| sha256(certificate).as_slice() == digest)
        {
            return true;
        }
        self.current.len() == 1 && sha256(&self.current[0]).as_slice() == digest
    }

    fn current_digests(&self, all_signers: bool) -> Vec<String> {
        self.current
            .iter()
            .take(if all_signers { self.current.len() } else { 1 })
            .map(|certificate| encode_hex(&sha256(certificate)))
            .collect()
    }
}

/// One registered built-in or APK-provided shared library.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SharedLibraryInfo {
    key: LibraryKey,
    kind: SharedLibraryKind,
    path: Option<PathBuf>,
    package_name: Option<String>,
    declaring_package_name: String,
    declaring_package_version: i64,
    code_paths: Vec<PathBuf>,
    native: bool,
    signing: Option<ProviderSigning>,
    dependencies: Option<Vec<LibraryKey>>,
}

impl SharedLibraryInfo {
    pub(crate) fn key(&self) -> &LibraryKey {
        &self.key
    }

    pub(crate) fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub(crate) fn code_paths(&self) -> Option<&[PathBuf]> {
        self.package_name.as_ref().map(|_| self.code_paths.as_slice())
    }

    pub(crate) fn dependency_keys(&self) -> Option<&[LibraryKey]> {
        self.dependencies.as_deref()
    }

    /// Library lookup name.
    pub fn name(&self) -> &str {
        &self.key.name
    }

    /// Exact static/SDK version, or `None` for built-in/dynamic libraries.
    pub fn version(&self) -> Option<i64> {
        (self.key.version != VERSION_UNDEFINED).then_some(self.key.version)
    }

    /// Provider type.
    pub fn kind(&self) -> SharedLibraryKind {
        self.kind
    }

    /// Synthetic/internal package name for an APK provider.
    pub fn package_name(&self) -> Option<&str> {
        self.package_name.as_deref()
    }

    /// Original manifest package name exposed as the declaring package.
    pub fn declaring_package_name(&self) -> &str {
        &self.declaring_package_name
    }

    /// Long version code of the declaring APK. SharedLibraries passes this exact version to
    /// Package's internal all-user removal path while pruning an unused static library.
    pub fn declaring_package_version(&self) -> i64 {
        self.declaring_package_version
    }

    /// Whether this built-in entry is a public native library.
    pub fn is_native(&self) -> bool {
        self.native
    }
}

#[derive(Clone, Debug)]
struct RegisteredPackage {
    manifest: Arc<PackageManifest>,
}

/// Immutable Package-owner shared-library provider registry.
#[derive(Clone, Debug, Default)]
pub struct SharedLibraryRegistry {
    libraries: BTreeMap<LibraryKey, SharedLibraryInfo>,
    // Original outer WatchedArrayMap order; versions within each name are LongSparseArray order.
    library_name_order: Vec<String>,
    // SharedLibrariesImpl.mStaticLibsByDeclaringPackage indexes the same versioned family,
    // not a copy of provider facts and not a lookup by the synthetic package name.
    static_libraries_by_declaring_package: BTreeMap<String, String>,
    packages: BTreeMap<String, RegisteredPackage>,
}

impl SharedLibraryRegistry {
    pub(crate) fn get(&self, key: &LibraryKey) -> Option<&SharedLibraryInfo> {
        self.libraries.get(key)
    }

    /// SharedLibrariesImpl's initially empty provider tables. Providers are added from the
    /// original shared configuration at the later locked PMS edge.
    pub fn new() -> Self {
        Self::default()
    }

    /// PMS's two passes: first add every built-in, then connect the existing dependency nodes.
    /// The caller holds the original PMS mutation lock; this mutates the constructor's tables.
    pub fn add_built_in_libraries(&mut self, config: &SharedLibraryConfig) {
        for library in config.libraries() {
            self.record_library_name(&library.name);
            let key = LibraryKey {
                name: library.name.clone(),
                version: VERSION_UNDEFINED,
            };
            self
                .libraries
                .entry(key.clone())
                .or_insert_with(|| SharedLibraryInfo {
                    key,
                    kind: SharedLibraryKind::BuiltIn,
                    path: Some(library.file.clone()),
                    package_name: None,
                    declaring_package_name: "android".to_owned(),
                    declaring_package_version: 0,
                    code_paths: Vec::new(),
                    native: library.native,
                    signing: None,
                    dependencies: None,
                });
        }
        for library in config.libraries() {
            let key = LibraryKey {
                name: library.name.clone(),
                version: VERSION_UNDEFINED,
            };
            let dependencies: Vec<_> = library
                .dependencies
                .iter()
                .map(|name| LibraryKey {
                    name: name.clone(),
                    version: VERSION_UNDEFINED,
                })
                .filter(|dependency| self.libraries.contains_key(dependency))
                .collect();
            if let Some(info) = self.libraries.get_mut(&key) {
                // SharedLibraryInfo.addDependency appends; it neither clears nor deduplicates.
                if !dependencies.is_empty() {
                    info.dependencies.get_or_insert_with(Vec::new).extend(dependencies);
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn from_config(config: &SharedLibraryConfig) -> Self {
        let mut registry = Self::new();
        registry.add_built_in_libraries(config);
        registry
    }

    /// Registers scanned APK providers on the existing built-in library owner. Boot consumer
    /// validation runs with user effects in update_boot_shared_libraries. PMS creates the
    /// built-ins before reading Settings; scanning must
    /// not replace that registry with a second reconstruction.
    pub fn with_installed(
        self,
        settings: &PackageSettingsRegistry,
        manifests: &PackageManifestRegistry,
        disabled_system_manifests: &PackageManifestRegistry,
        scan_order: &[String],
    ) -> Result<Self, SharedLibraryError> {
        let mut registry = self;
        // Dynamic-library registration keeps the first provider. Iterating the manifest
        // BTreeMap here would change that choice from scan encounter order to package name.
        for name in scan_order {
            let manifest = manifests.shared_package(name).ok_or_else(|| library_error(
                SharedLibraryErrorKind::InvalidState, name,
                "scanned shared-library registration has no active manifest",
            ))?;
            let setting = settings.package(name).ok_or_else(|| {
                library_error(
                    SharedLibraryErrorKind::InvalidState,
                    name,
                    "active manifest has no package setting",
                )
            })?;
            let preloaded = if setting.is_system() && setting.is_updated_system_app()
                && manifest.sdk_library_name.is_none()
                && manifest.static_shared_library_name.is_none()
                && !manifest.library_names.is_empty()
            {
                // This projection currently lacks the original old-PackageSetting fallback.
                // An unavailable source is not evidence that its getPkg() returned null.
                Some(disabled_system_manifests.package(name).ok_or_else(|| library_error(
                    SharedLibraryErrorKind::InvalidState, name,
                    "updated dynamic-library provider has no original declaration source",
                ))?)
            } else {
                None
            };
            registry.register_provider(
                manifest,
                setting.is_system(),
                setting.is_updated_system_app(),
                preloaded,
                ProviderSigning::from_setting(setting),
                false,
            )?;
            registry.packages.insert(
                name.to_owned(),
                RegisteredPackage {
                    manifest: manifest.clone(),
                },
            );
        }
        Ok(registry)
    }

    /// Boot updateAllSharedLibrariesLPw: resolve consumers in reverse mPackages ArrayMap
    /// order and apply executeSharedLibrariesUpdateLPw's library files and user installation.
    /// Mutates the same restrictions later consumed by AppData and Settings persistence.
    /// Resolution errors still require the original DeletePackageHelper handling at the caller.
    pub fn update_boot_shared_libraries(
        &mut self,
        scan_order: &[String],
        settings: &mut PackageSettingsRegistry,
        user_ids: &[u32],
        users: &mut BTreeMap<u32, PackageUserStateRegistry>,
    ) -> Result<(), SharedLibraryError> {
        let mut package_order = Vec::new();
        for name in scan_order {
            if self.packages.contains_key(name) {
                super::android_collections::insert_array_order(&mut package_order, name.clone());
            }
        }
        if package_order.len() != self.packages.len()
            || user_ids.iter().any(|user| !users.contains_key(user))
        {
            return Err(library_error(SharedLibraryErrorKind::InvalidState, "android",
                "shared-library boot update lacks original package order or recovered user state"));
        }
        for name in package_order.iter().rev() {
            let manifest = Arc::clone(&self.packages[name].manifest);
            // collectSharedLibraryInfos validates this package's direct requirements. Static
            // user installation does not traverse provider manifests or build class-loader paths.
            let requirements = LibraryRequirements::from_manifest(&manifest);
            let libraries = self.resolve_direct(&manifest, &requirements)?;
            let mut dependencies = Vec::new();
            let mut files = Vec::new();
            let mut seen_files = BTreeSet::new();
            for key in &libraries {
                let library = &self.libraries[key];
                if let Some(path) = &library.path {
                    push_path(path, &mut seen_files, &mut files);
                } else if let Some(provider) = library.package_name()
                    .filter(|provider| self.packages.contains_key(*provider))
                {
                    for path in &library.code_paths {
                        push_path(path, &mut seen_files, &mut files);
                    }
                    // Path-backed libraries return before this addition in addSharedLibraryLPr.
                    dependencies.push(key.clone());
                    // addSharedLibraryLPr reads the provider's state as it stands now. It
                    // does not recursively resolve manifests, reorder packages or reject cycles.
                    if let Some(provider_setting) = settings.package(provider) {
                        for path in provider_setting.uses_library_files() {
                            push_path(path, &mut seen_files, &mut files);
                        }
                    }
                }
            }
            self.set_defining_dependencies(&manifest, dependencies);
            settings.set_package_libraries(name, libraries.clone(), files).map_err(|error| library_error(
                SharedLibraryErrorKind::InvalidState, name, error,
            ))?;
            // Capture before modifying providers, as in executeSharedLibrariesUpdateLPw.
            // Do not iterate to a fixed point: later consumers see earlier mutations only.
            let installed_users: Vec<_> = user_ids.iter().copied()
                .filter(|user| users[user].state(name).installed).collect();
            for key in libraries {
                let library = &self.libraries[&key];
                if library.kind() != SharedLibraryKind::Static { continue; }
                // with_installed registers only providers with an existing PackageSetting;
                // neither that setting nor its provider is removed during this boot update.
                let provider = library.package_name().ok_or_else(|| library_error(
                    SharedLibraryErrorKind::InvalidState, name,
                    "static shared library has no package identity",
                ))?;
                for user in &installed_users {
                    let restrictions = users.get_mut(user).expect("validated recovered user");
                    let mut state = restrictions.state(provider);
                    state.installed = true;
                    restrictions.set_state(provider, state).map_err(|error| library_error(
                        SharedLibraryErrorKind::InvalidState, provider, error.to_string(),
                    ))?;
                }
            }
        }
        Ok(())
    }

    /// Looks up an unversioned library.
    pub fn unversioned(&self, name: &str) -> Option<&SharedLibraryInfo> {
        self.libraries.get(&LibraryKey {
            name: name.to_owned(),
            version: VERSION_UNDEFINED,
        })
    }

    /// Looks up an exact static or SDK library version.
    pub fn versioned(&self, name: &str, version: i64) -> Option<&SharedLibraryInfo> {
        self.libraries.get(&LibraryKey {
            name: name.to_owned(),
            version,
        })
    }

    /// Iterates registered providers in stable name/version order.
    pub fn libraries(&self) -> impl Iterator<Item = &SharedLibraryInfo> {
        self.library_name_order.iter().flat_map(move |name| self.libraries.range(
            LibraryKey { name: name.clone(), version: i64::MIN }..=
            LibraryKey { name: name.clone(), version: i64::MAX }
        ).map(|(_, library)| library))
    }

    fn record_library_name(&mut self, name: &str) {
        if self.library_name_order.iter().any(|existing| existing == name) { return; }
        let hash = |value: &str| value.encode_utf16().fold(0i32,
            |result, unit| result.wrapping_mul(31).wrapping_add(i32::from(unit)));
        let key = hash(name);
        let index = self.library_name_order.iter().position(|existing| hash(existing) > key)
            .unwrap_or(self.library_name_order.len());
        self.library_name_order.insert(index, name.to_owned());
    }

    /// Original `getStaticLibraryInfos`, ordered by long library version, using the declaring
    /// package index maintained by the same register/remove operations as the provider table.
    pub fn static_library_infos(&self, declaring_package: &str) -> Vec<&SharedLibraryInfo> {
        let Some(name) = self.static_libraries_by_declaring_package.get(declaring_package) else {
            return Vec::new();
        };
        self.libraries.values().filter(|info| info.name() == name).collect()
    }

    pub(crate) fn versioned_family(
        &self,
        name: &str,
        kind: SharedLibraryKind,
    ) -> Vec<&SharedLibraryInfo> {
        self.libraries
            .values()
            .filter(|info| info.kind == kind && info.name() == name)
            .collect()
    }

    /// Resolves only actual native soname requirements for the library namespace receipt.
    /// Java compatibility/library path metadata is not an executable native-loader input.
    pub fn native_library_names_for_manifest(&self, manifest:&PackageManifest)
        ->Result<Vec<String>,SharedLibraryError>{
        let mut keys=Vec::new();
        let mut seen=BTreeSet::new();
        if manifest.target_sdk_version>=31 {
            for name in &manifest.uses_native_library_order {
                self.resolve_unversioned(manifest,name,"native shared",true,&mut seen,&mut keys)?;
            }
            for name in &manifest.uses_optional_native_library_order {
                self.resolve_unversioned(manifest,name,"native shared",false,&mut seen,&mut keys)?;
            }
        }
        Ok(keys.into_iter().filter_map(|key|self.libraries.get(&key))
            .filter(|info|info.is_native()).map(|info|info.name().to_owned()).collect())
    }

    /// Resolves the package's declared shared libraries without VM classpath compensation.
    pub fn resolve_for_manifest(
        &self,
        manifest: &PackageManifest,
    ) -> Result<ResolvedLibraries, SharedLibraryError> {
        let requirements = LibraryRequirements::from_manifest(manifest);
        let keys = self.resolve_direct(manifest, &requirements)?;
        let mut code_paths = Vec::new();
        let mut seen_paths = BTreeSet::new();
        let mut stack = BTreeSet::new();
        for key in &keys {
            self.collect_code_paths(
                key,
                manifest.package_name.as_str(),
                &mut stack,
                &mut seen_paths,
                &mut code_paths,
            )?;
        }
        Ok(ResolvedLibraries {
            libraries: keys
                .iter()
                .filter_map(|key| self.libraries.get(key).cloned())
                .collect(),
            code_paths,
        })
    }

    // SharedLibrariesImpl applies dependencies to the current definitions by name/version.
    fn set_defining_dependencies(&mut self, manifest: &PackageManifest, dependencies: Vec<LibraryKey>) {
        let definitions = if let Some(name) = &manifest.sdk_library_name {
            vec![LibraryKey { name: name.clone(), version: manifest.sdk_library_version_major }]
        } else if let Some(name) = &manifest.static_shared_library_name {
            vec![LibraryKey { name: name.clone(), version: manifest.static_shared_library_version }]
        } else {
            manifest.library_names.iter().map(|name| LibraryKey {
                name: name.clone(), version: VERSION_UNDEFINED,
            }).collect()
        };
        for key in definitions {
            if let Some(library) = self.libraries.get_mut(&key) {
                library.dependencies = (!dependencies.is_empty()).then(|| dependencies.clone());
            }
        }
    }

    pub(crate) fn reconcile_incoming(
        &self,
        incoming: &[IncomingLibraryPackage<'_>],
    ) -> Result<SharedLibraryBatchResolution, SharedLibraryError> {
        let mut next = self.clone();
        let mut names = BTreeSet::new();
        for package in incoming {
            if !names.insert(package.manifest.package_name.as_str()) {
                return Err(library_error(
                    SharedLibraryErrorKind::DuplicateProvider,
                    &package.manifest.package_name,
                    "package appears more than once in the incoming batch",
                ));
            }
            next.validate_static_version_order(package.manifest)?;
        }
        for package in incoming {
            next.remove_provider(&package.manifest.package_name);
            next.packages.remove(&package.manifest.package_name);
        }
        for package in incoming {
            if package.manifest.static_shared_library {
                let manifest_name = package.manifest.manifest_package_name.as_str();
                let collides_with_installed = next.packages.contains_key(manifest_name);
                let collides_with_batch = incoming.iter().any(|candidate| {
                    candidate.manifest.package_name == manifest_name
                        && candidate.manifest.package_name != package.manifest.package_name
                });
                if collides_with_installed || collides_with_batch {
                    return Err(library_error(
                        SharedLibraryErrorKind::DuplicateProvider,
                        &package.manifest.package_name,
                        format!(
                            "static library manifest package {manifest_name:?} collides with an installed package"
                        ),
                    ));
                }
            }
        }
        for package in incoming {
            next.register_provider(
                package.manifest,
                package.system,
                package.updated_system,
                package.preloaded,
                package.signing.clone(),
                true,
            )?;
            next.packages.insert(
                package.manifest.package_name.clone(),
                RegisteredPackage {
                    manifest: package.manifest.clone(),
                },
            );
        }

        let mut resolutions = BTreeMap::new();
        for (name, package) in &next.packages {
            let resolution = next.resolve_for_manifest(&package.manifest)?;
            resolutions.insert(name.clone(), resolution);
        }
        for (name, resolution) in &resolutions {
            let manifest = Arc::clone(&next.packages[name].manifest);
            // Path-backed built-ins return before adding a defining-library dependency.
            let dependencies = resolution.libraries().iter().filter(|library| {
                library.path().is_none() && library.package_name()
                    .is_some_and(|provider| next.packages.contains_key(provider))
            }).map(|library| library.key().clone()).collect();
            next.set_defining_dependencies(&manifest, dependencies);
        }
        for resolution in resolutions.values_mut() {
            for library in &mut resolution.libraries {
                *library = next.libraries[library.key()].clone();
            }
        }
        Ok(SharedLibraryBatchResolution {
            registry: next,
            package_resolutions: resolutions,
        })
    }

    pub(crate) fn reconcile_removal<F>(
        &self,
        package_name: &str,
        is_installed: F,
    ) -> Result<Self, SharedLibraryError>
    where
        F: Fn(&str) -> bool,
    {
        let provided = self
            .libraries
            .iter()
            .filter_map(|(key, info)| {
                (info.package_name.as_deref() == Some(package_name)
                    && matches!(
                        info.kind,
                        SharedLibraryKind::Static | SharedLibraryKind::Sdk
                    ))
                .then_some(key.clone())
            })
            .collect::<BTreeSet<_>>();
        if !provided.is_empty() {
            let mut dependents = Vec::new();
            for (name, package) in &self.packages {
                if name == package_name || !is_installed(name) {
                    continue;
                }
                let requirements = LibraryRequirements::from_manifest(&package.manifest);
                if self
                    .resolve_direct(&package.manifest, &requirements)?
                    .iter()
                    .any(|key| provided.contains(key))
                {
                    dependents.push(name.clone());
                }
            }
            if !dependents.is_empty() {
                return Err(library_error(
                    SharedLibraryErrorKind::LibraryInUse,
                    package_name,
                    format!("versioned library is used by {dependents:?}"),
                ));
            }
        }

        let mut next = self.clone();
        next.remove_provider(package_name);
        next.packages.remove(package_name);
        for (name, package) in &next.packages {
            if is_installed(name) {
                next.resolve_for_manifest(&package.manifest)?;
            }
        }
        Ok(next)
    }

    fn register_provider(
        &mut self,
        manifest: &PackageManifest,
        system: bool,
        updated_system: bool,
        preloaded: Option<&PackageManifest>,
        signing: ProviderSigning,
        reject_versioned_collision: bool,
    ) -> Result<(), SharedLibraryError> {
        let provider = if let Some(name) = manifest.sdk_library_name.as_deref() {
            Some((
                name,
                manifest.sdk_library_version_major,
                SharedLibraryKind::Sdk,
            ))
        } else {
            manifest.static_shared_library_name.as_deref().map(|name| {
                (
                    name,
                    manifest.static_shared_library_version,
                    SharedLibraryKind::Static,
                )
            })
        };
        if let Some((name, version, kind)) = provider {
            if !signing.is_valid() {
                return Err(library_error(
                    SharedLibraryErrorKind::InvalidState,
                    &manifest.package_name,
                    "versioned library provider has no signing identity",
                ));
            }
            let key = LibraryKey {
                name: name.to_owned(),
                version,
            };
            if reject_versioned_collision && self.libraries.contains_key(&key) {
                return Err(library_error(
                    SharedLibraryErrorKind::DuplicateProvider,
                    &manifest.package_name,
                    format!("shared library {name:?} version {version} is installed twice"),
                ));
            }
            self.record_library_name(name);
            self.libraries
                .insert(key.clone(), apk_library_info(key, kind, manifest, signing));
            if kind == SharedLibraryKind::Static {
                self.static_libraries_by_declaring_package.insert(
                    manifest.manifest_package_name.clone(), name.to_owned(),
                );
            }
            return Ok(());
        }

        if !system || manifest.library_names.is_empty() {
            return Ok(());
        }
        let allowed_dynamic = if updated_system {
            let Some(preloaded) = preloaded else {
                // getAllowedSharedLibInfos applies this restriction only to dynamic libraries,
                // after SDK/static providers have already returned. No original declaration
                // means warn and omit the library, not fail the package or admit all names.
                #[cfg(target_os = "android")]
                log::warn!(target: "PackageManager",
                    "Package {} declares libraries that are not declared on the system image; skipping",
                    manifest.package_name);
                return Ok(());
            };
            Some(&preloaded.library_names)
        } else {
            None
        };
        for name in &manifest.library_names {
            if allowed_dynamic.map_or(false, |allowed| !allowed.contains(name)) {
                #[cfg(target_os = "android")]
                log::warn!(target: "PackageManager",
                    "Package {} declares library {} that is not declared on system image; skipping",
                    manifest.package_name, name);
                continue;
            }
            let key = LibraryKey {
                name: name.clone(),
                version: VERSION_UNDEFINED,
            };
            if self.libraries.contains_key(&key) {
                #[cfg(target_os = "android")]
                log::warn!(target: "PackageManager",
                    "Package {} declares library {} that already exists; skipping",
                    manifest.package_name, name);
                continue;
            }
            self.record_library_name(name);
            self.libraries.insert(
                key.clone(),
                apk_library_info(key, SharedLibraryKind::Dynamic, manifest, signing.clone()),
            );
        }
        Ok(())
    }

    fn validate_static_version_order(
        &self,
        manifest: &PackageManifest,
    ) -> Result<(), SharedLibraryError> {
        let Some(library_name) = manifest.static_shared_library_name.as_deref() else {
            return Ok(());
        };
        let mut minimum = i64::MIN;
        let mut maximum = i64::MAX;
        for info in self
            .libraries
            .values()
            .filter(|info| info.kind == SharedLibraryKind::Static && info.name() == library_name)
        {
            let version = info.key.version;
            match version.cmp(&manifest.static_shared_library_version) {
                std::cmp::Ordering::Less => {
                    minimum = minimum.max(info.declaring_package_version.saturating_add(1));
                }
                std::cmp::Ordering::Greater => {
                    maximum = maximum.min(info.declaring_package_version.saturating_sub(1));
                }
                std::cmp::Ordering::Equal => {
                    minimum = info.declaring_package_version;
                    maximum = info.declaring_package_version;
                    break;
                }
            }
        }
        if manifest.version_code < minimum || manifest.version_code > maximum {
            return Err(library_error(
                SharedLibraryErrorKind::VersionOrdering,
                &manifest.package_name,
                format!(
                    "static library version {} requires package version in {minimum}..={maximum}, found {}",
                    manifest.static_shared_library_version, manifest.version_code
                ),
            ));
        }
        Ok(())
    }

    fn remove_provider(&mut self, package_name: &str) {
        let removed_static = self.libraries.values().filter(|info| {
            info.package_name.as_deref() == Some(package_name)
                && info.kind == SharedLibraryKind::Static
        }).map(|info| (info.name().to_owned(), info.declaring_package_name.clone()))
            .collect::<Vec<_>>();
        self.libraries
            .retain(|_, info| info.package_name.as_deref() != Some(package_name));
        for (name, declaring_package) in removed_static {
            if !self.libraries.values().any(|info| info.name() == name) {
                self.static_libraries_by_declaring_package.remove(&declaring_package);
                // Other declaring-name aliases pointed at the now-empty original family.
                // They must not attach themselves to a later newly-created family of this name.
                self.static_libraries_by_declaring_package.retain(|_, family| family != &name);
            }
        }
    }

    fn resolve_direct(
        &self,
        manifest: &PackageManifest,
        requirements: &LibraryRequirements,
    ) -> Result<Vec<LibraryKey>, SharedLibraryError> {
        let mut output = Vec::new();
        let mut seen = BTreeSet::new();
        for name in &requirements.required {
            self.resolve_unversioned(manifest, name, "shared", true, &mut seen, &mut output)?;
        }
        for dependency in &requirements.static_libraries {
            self.resolve_versioned(
                manifest,
                dependency,
                SharedLibraryKind::Static,
                &mut seen,
                &mut output,
            )?;
        }
        for name in &requirements.optional {
            self.resolve_unversioned(manifest, name, "shared", false, &mut seen, &mut output)?;
        }
        if manifest.target_sdk_version >= 31 {
            for name in &requirements.required_native {
                self.resolve_unversioned(
                    manifest,
                    name,
                    "native shared",
                    true,
                    &mut seen,
                    &mut output,
                )?;
            }
            for name in &requirements.optional_native {
                self.resolve_unversioned(
                    manifest,
                    name,
                    "native shared",
                    false,
                    &mut seen,
                    &mut output,
                )?;
            }
        }
        for dependency in &requirements.sdk_libraries {
            self.resolve_versioned(
                manifest,
                dependency,
                SharedLibraryKind::Sdk,
                &mut seen,
                &mut output,
            )?;
        }
        Ok(output)
    }

    fn resolve_unversioned(
        &self,
        manifest: &PackageManifest,
        name: &str,
        kind: &str,
        required: bool,
        seen: &mut BTreeSet<LibraryKey>,
        output: &mut Vec<LibraryKey>,
    ) -> Result<(), SharedLibraryError> {
        let key = LibraryKey {
            name: name.to_owned(),
            version: VERSION_UNDEFINED,
        };
        if !self.libraries.contains_key(&key) {
            if required {
                return Err(library_error(
                    SharedLibraryErrorKind::MissingRequired,
                    &manifest.package_name,
                    format!("requires unavailable {kind} library {name:?}"),
                ));
            }
            return Ok(());
        }
        if seen.insert(key.clone()) {
            output.push(key);
        }
        Ok(())
    }

    fn resolve_versioned(
        &self,
        manifest: &PackageManifest,
        dependency: &VersionedLibraryDependency,
        expected_kind: SharedLibraryKind,
        seen: &mut BTreeSet<LibraryKey>,
        output: &mut Vec<LibraryKey>,
    ) -> Result<(), SharedLibraryError> {
        let key = LibraryKey {
            name: dependency.name.clone(),
            version: dependency.version,
        };
        let info = self.libraries.get(&key).ok_or_else(|| {
            library_error(
                SharedLibraryErrorKind::MissingRequired,
                &manifest.package_name,
                format!(
                    "requires unavailable {:?} library {:?} version {}",
                    expected_kind, dependency.name, dependency.version
                ),
            )
        })?;
        if info.kind != expected_kind {
            return Err(library_error(
                SharedLibraryErrorKind::MissingRequired,
                &manifest.package_name,
                format!(
                    "library {:?} version {} has type {:?}, not {:?}",
                    dependency.name, dependency.version, info.kind, expected_kind
                ),
            ));
        }
        verify_library_certificates(manifest, dependency, info)?;
        if seen.insert(key.clone()) {
            output.push(key);
        }
        Ok(())
    }

    fn collect_code_paths(
        &self,
        key: &LibraryKey,
        consumer: &str,
        stack: &mut BTreeSet<LibraryKey>,
        seen_paths: &mut BTreeSet<PathBuf>,
        output: &mut Vec<PathBuf>,
    ) -> Result<(), SharedLibraryError> {
        if !stack.insert(key.clone()) {
            return Err(library_error(
                SharedLibraryErrorKind::DependencyCycle,
                consumer,
                format!("shared-library dependency cycle at {:?}", key.name),
            ));
        }
        let info = self.libraries.get(key).ok_or_else(|| {
            library_error(
                SharedLibraryErrorKind::InvalidState,
                consumer,
                format!("resolved library {:?} disappeared", key.name),
            )
        })?;
        if let Some(path) = &info.path {
            // SharedLibrariesImpl.addSharedLibraryLPr returns immediately for a path-backed
            // library. Its SharedLibraryInfo dependencies describe a separate relationship;
            // they are not flattened into PackageSetting.usesLibraryFiles here.
            push_path(path, seen_paths, output);
        } else {
            for path in &info.code_paths {
                push_path(path, seen_paths, output);
            }
            if let Some(package_name) = info.package_name.as_deref() {
                let package = self.packages.get(package_name).ok_or_else(|| {
                    library_error(
                        SharedLibraryErrorKind::InvalidState,
                        consumer,
                        format!("provider package {package_name:?} has no manifest state"),
                    )
                })?;
                let requirements = LibraryRequirements::from_manifest(&package.manifest);
                for dependency in self.resolve_direct(&package.manifest, &requirements)? {
                    self.collect_code_paths(&dependency, consumer, stack, seen_paths, output)?;
                }
            }
        }
        stack.remove(key);
        Ok(())
    }
}

pub(crate) struct IncomingLibraryPackage<'a> {
    pub(crate) manifest: &'a Arc<PackageManifest>,
    pub(crate) signing: ProviderSigning,
    pub(crate) system: bool,
    pub(crate) updated_system: bool,
    pub(crate) preloaded: Option<&'a PackageManifest>,
}

#[derive(Debug)]
pub(crate) struct SharedLibraryBatchResolution {
    pub(crate) registry: SharedLibraryRegistry,
    pub(crate) package_resolutions: BTreeMap<String, ResolvedLibraries>,
}

/// Ordered direct libraries plus transitive code paths selected for one package.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ResolvedLibraries {
    libraries: Vec<SharedLibraryInfo>,
    code_paths: Vec<PathBuf>,
}

impl ResolvedLibraries {
    /// Direct dependencies in Android class-loader category/search order.
    pub fn libraries(&self) -> &[SharedLibraryInfo] {
        &self.libraries
    }

    /// Deduplicated provider paths including transitive library-provider dependencies.
    pub fn code_paths(&self) -> &[PathBuf] {
        &self.code_paths
    }
}

#[derive(Clone, Debug)]
struct LibraryRequirements {
    required: Vec<String>,
    optional: Vec<String>,
    required_native: Vec<String>,
    optional_native: Vec<String>,
    static_libraries: Vec<VersionedLibraryDependency>,
    sdk_libraries: Vec<VersionedLibraryDependency>,
}

impl LibraryRequirements {
    fn from_manifest(manifest: &PackageManifest) -> Self {
        Self {
            required: manifest.uses_library_order.clone(),
            optional: manifest.uses_optional_library_order.clone(),
            required_native: manifest.uses_native_library_order.clone(),
            optional_native: manifest.uses_optional_native_library_order.clone(),
            static_libraries: manifest.uses_static_libraries.clone(),
            sdk_libraries: manifest.uses_sdk_libraries.clone(),
        }
    }
}

/// Stable shared-library reconciliation failure category.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SharedLibraryErrorKind {
    /// Settings/manifests/providers disagree.
    InvalidState,
    /// Same versioned provider appears twice in one transaction.
    DuplicateProvider,
    /// A required library is unavailable.
    MissingRequired,
    /// A single certificate digest is malformed hexadecimal.
    BadCertificateDigest,
    /// Provider certificate identity differs from the declaration.
    DifferentCertificate,
    /// Provider dependency graph contains a cycle.
    DependencyCycle,
    /// Static-library package version codes do not order with library versions.
    VersionOrdering,
    /// An installed package still consumes the versioned provider being removed.
    LibraryInUse,
}

/// Shared-library error bound to the affected package.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SharedLibraryError {
    kind: SharedLibraryErrorKind,
    package_name: String,
    message: String,
}

impl SharedLibraryError {
    /// Stable failure category.
    pub fn kind(&self) -> SharedLibraryErrorKind {
        self.kind
    }

    /// Package whose provider or dependency state failed.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }
}

impl fmt::Display for SharedLibraryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "shared libraries for {:?}: {}",
            self.package_name, self.message
        )
    }
}

impl std::error::Error for SharedLibraryError {}

fn apk_library_info(
    key: LibraryKey,
    kind: SharedLibraryKind,
    manifest: &PackageManifest,
    signing: ProviderSigning,
) -> SharedLibraryInfo {
    let mut code_paths = vec![manifest.base_apk_path.clone()];
    code_paths.extend(manifest.split_code_paths.values().cloned());
    code_paths.retain(|path| !path.as_os_str().is_empty());
    SharedLibraryInfo {
        key,
        kind,
        path: None,
        package_name: Some(manifest.package_name.clone()),
        declaring_package_name: manifest.manifest_package_name.clone(),
        declaring_package_version: manifest.version_code,
        code_paths,
        native: false,
        signing: Some(signing),
        dependencies: None,
    }
}

fn verify_library_certificates(
    manifest: &PackageManifest,
    dependency: &VersionedLibraryDependency,
    info: &SharedLibraryInfo,
) -> Result<(), SharedLibraryError> {
    let signing = info.signing.as_ref().ok_or_else(|| {
        library_error(
            SharedLibraryErrorKind::InvalidState,
            &manifest.package_name,
            format!(
                "versioned library {:?} has no signing state",
                dependency.name
            ),
        )
    })?;
    if dependency.certificate_digests.len() > 1 {
        let mut expected = dependency.certificate_digests.clone();
        let mut actual = signing.current_digests(manifest.target_sdk_version >= 27);
        expected.sort_unstable();
        actual.sort_unstable();
        if expected.len() != actual.len()
            || expected
                .iter()
                .zip(&actual)
                .any(|(expected, actual)| !expected.eq_ignore_ascii_case(actual))
        {
            return Err(library_error(
                SharedLibraryErrorKind::DifferentCertificate,
                &manifest.package_name,
                format!("requires differently signed library {:?}", dependency.name),
            ));
        }
    } else {
        let digest = dependency.certificate_digests.first().ok_or_else(|| {
            library_error(
                SharedLibraryErrorKind::BadCertificateDigest,
                &manifest.package_name,
                format!("library {:?} has no certificate digest", dependency.name),
            )
        })?;
        let digest = decode_hex(digest).ok_or_else(|| {
            library_error(
                SharedLibraryErrorKind::BadCertificateDigest,
                &manifest.package_name,
                format!("library {:?} has a bad certificate digest", dependency.name),
            )
        })?;
        if !signing.has_sha256_certificate(&digest) {
            return Err(library_error(
                SharedLibraryErrorKind::DifferentCertificate,
                &manifest.package_name,
                format!("requires differently signed library {:?}", dependency.name),
            ));
        }
    }
    Ok(())
}

fn push_path(path: &Path, seen: &mut BTreeSet<PathBuf>, output: &mut Vec<PathBuf>) {
    if seen.insert(path.to_owned()) {
        output.push(path.to_owned());
    }
}

fn library_error(
    kind: SharedLibraryErrorKind,
    package_name: impl Into<String>,
    message: impl Into<String>,
) -> SharedLibraryError {
    SharedLibraryError {
        kind,
        package_name: package_name.into(),
        message: message.into(),
    }
}

fn attribute<'a>(attributes: &'a [OwnedAttribute], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|attribute| attribute.name.local_name == name)
        .map(|attribute| attribute.value.as_str())
}

fn sdk_at_least(current_sdk: i32, requirement: Option<&str>) -> bool {
    requirement.map_or(true, |requirement| {
        requirement
            .parse::<i32>()
            .map(|minimum| current_sdk >= minimum)
            .unwrap_or(false)
    })
}

fn sdk_at_most(current_sdk: i32, requirement: Option<&str>) -> bool {
    requirement.map_or(true, |requirement| {
        requirement
            .parse::<i32>()
            .map(|maximum| current_sdk <= maximum)
            .unwrap_or(true)
    })
}

fn encode_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|value| format!("{value:02x}")).collect()
}

fn decode_hex(value: &str) -> Option<Vec<u8>> {
    if value.len() % 2 != 0 {
        return None;
    }
    value
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| Some((hex_nibble(pair[0])? << 4) | hex_nibble(pair[1])?))
        .collect()
}

fn hex_nibble(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signing(certificate: &[u8]) -> ProviderSigning {
        ProviderSigning::new(vec![CertificateBytes::new(certificate.to_vec())], Vec::new())
    }

    fn manifest(name: &str) -> PackageManifest {
        PackageManifest {
            package_name: name.to_owned(),
            manifest_package_name: name.to_owned(),
            target_sdk_version: 34,
            base_apk_path: PathBuf::from(format!("/data/app/{name}/base.apk")),
            ..PackageManifest::default()
        }
    }

    #[test]
    fn parses_config_sdk_file_and_native_list_rules() {
        let mut config = SharedLibraryConfig::new(34);
        config
            .parse_file_with_exists(
                br#"<permissions>
                    <library name="base" file="/system/base.jar"/>
                    <apex-library name="dependent" file="/apex/dependent.jar"
                        dependency="base:missing" min-device-sdk="33"/>
                    <library name="future" file="/system/future.jar" min-device-sdk="35"/>
                    <library name="gone" file="/system/gone.jar" max-device-sdk="33"/>
                    <library name="boot" file="/system/boot.jar"
                        on-bootclasspath-since="34"/>
                    <library name="absent" file="/system/absent.jar"/>
                </permissions>"#
                    .as_slice(),
                |path| path != Path::new("/system/absent.jar"),
            )
            .unwrap();
        config
            .parse_public_native_libraries(b"# comment\nlibpublic.so 64\nlibsecond.so\n".as_slice())
            .unwrap();

        assert_eq!(config.len(), 5);
        assert_eq!(
            config.library("dependent").unwrap().dependencies(),
            ["base", "missing"]
        );
        assert_eq!(config.library("boot").unwrap().file(), Path::new("/system/boot.jar"));
        assert!(config.library("libpublic.so").unwrap().is_native());
        assert!(config.library("future").is_none());
        assert!(config.library("gone").is_none());
        assert!(config.library("absent").is_none());
    }

    #[test]
    fn native_packages_do_not_gain_vm_compatibility_libraries() {
        // Original AndroidTestBase/RunnerSplit, AndroidHidl, OrgApacheHttpLegacy and
        // ApexSharedLibraryUpdater samples use these P/Q/R target and BCP boundaries.
        // Their Java classpath compensation retires; Native dependencies remain declared.
        let mut config = SharedLibraryConfig::new(34);
        config.parse_file_with_exists(br#"<permissions>
            <library name="org.apache.http.legacy" file="/system/framework/org.apache.http.legacy.jar"/>
            <library name="fooBcpBefore30" file="/system/foo.jar" on-bootclasspath-before="30"/>
            <library name="fooBcpSince30" file="/system/bar.jar" on-bootclasspath-since="30"/>
        </permissions>"#.as_slice(), |_| true).unwrap();
        let registry = SharedLibraryRegistry::from_config(&config);
        for target in [27, 28, 29, 30, 34] {
            let mut package = manifest("com.android.modulemetadata");
            package.target_sdk_version = target;
            package.has_code = false;
            let resolved = registry.resolve_for_manifest(&package).unwrap();
            assert!(resolved.libraries().is_empty(), "target SDK {target}");
            assert!(resolved.code_paths().is_empty(), "target SDK {target}");

            // Settings' real file-data dependency stays required at every target SDK.
            package.uses_libraries.insert("org.apache.http.legacy".to_owned());
            package.uses_library_order.push("org.apache.http.legacy".to_owned());
            assert_eq!(registry.resolve_for_manifest(&package).unwrap().code_paths(),
                &[PathBuf::from("/system/framework/org.apache.http.legacy.jar")]);
            package.uses_libraries.insert("fooBcpSince30".to_owned());
            package.uses_library_order.push("fooBcpSince30".to_owned());
            assert_eq!(registry.resolve_for_manifest(&package).unwrap().code_paths(),
                &[PathBuf::from("/system/framework/org.apache.http.legacy.jar"), PathBuf::from("/system/bar.jar")]);
        }

        // The late boot update uses the same requirements as direct/installation resolution.
        let package = PackageManifest {
            base_apk_path: PathBuf::from("/product/app/ModuleMetadata/ModuleMetadata.apk"),
            target_sdk_version: 28,
            has_code: false,
            ..manifest("com.android.modulemetadata")
        };
        let mut manifests = PackageManifestRegistry::default();
        manifests.insert(package).unwrap();
        let mut settings = PackageSettingsRegistry::parse(br#"<packages>
            <package name="com.android.modulemetadata" codePath="/product/app/ModuleMetadata" userId="10001" publicFlags="1"/>
        </packages>"#.as_slice()).unwrap();
        let registry = registry.with_installed(&settings, &manifests,
            &PackageManifestRegistry::default(), &["com.android.modulemetadata".to_owned()]).unwrap();
        let mut users = BTreeMap::from([(0, PackageUserStateRegistry::default())]);
        let mut registry = registry;
        registry.update_boot_shared_libraries(&["com.android.modulemetadata".to_owned()],
            &mut settings, &[0], &mut users).unwrap();
        assert!(settings.package("com.android.modulemetadata").unwrap().uses_library_files().is_empty());
    }

    #[test]
    fn explicit_missing_vm_and_native_libraries_keep_the_original_errors() {
        // Original Maps/IpSecIke/HIDL removal and test-library injection must neither
        // erase an explicit declaration nor turn absent Java providers into fake data.
        let registry = SharedLibraryRegistry::new();
        for name in ["android.test.base", "android.test.runner", "android.test.mock",
            "android.hidl.base-V1.0-java", "android.hidl.manager-V1.0-java",
            "android.net.ipsec.ike", "com.google.android.maps", "org.apache.http.legacy"] {
            let mut package = manifest("com.example.declared");
            package.target_sdk_version = 28;
            package.has_code = false;
            package.uses_libraries.insert(name.to_owned());
            package.uses_library_order.push(name.to_owned());
            assert_eq!(registry.resolve_for_manifest(&package).unwrap_err().kind(),
                SharedLibraryErrorKind::MissingRequired, "{name}");
            package.uses_libraries.clear();
            package.uses_library_order.clear();
            package.uses_optional_libraries.insert(name.to_owned());
            package.uses_optional_library_order.push(name.to_owned());
            assert!(registry.resolve_for_manifest(&package).unwrap().libraries().is_empty());
        }
        let mut package = manifest("com.example.native");
        package.uses_native_libraries.insert("libmissing.so".to_owned());
        package.uses_native_library_order.push("libmissing.so".to_owned());
        assert_eq!(registry.resolve_for_manifest(&package).unwrap_err().kind(),
            SharedLibraryErrorKind::MissingRequired);
    }

    #[test]
    fn resolves_declared_order_optional_native_and_transitive_provider_paths() {
        let mut config = SharedLibraryConfig::new(34);
        config
            .parse_file_with_exists(
                br#"<permissions>
                    <library name="android.test.base" file="/system/test-base.jar"/>
                    <library name="android.test.mock" file="/system/test-mock.jar"/>
                    <library name="android.test.runner" file="/system/test-runner.jar"
                        dependency="required:android.test.runner"/>
                    <library name="required" file="/system/required.jar"/>
                </permissions>"#
                    .as_slice(),
                |_| true,
            )
            .unwrap();
        config
            .parse_public_native_libraries(b"libnative.so\n".as_slice())
            .unwrap();
        let mut registry = SharedLibraryRegistry::new();
        assert!(registry.unversioned("required").is_none());
        registry.add_built_in_libraries(&config);
        assert!(registry.unversioned("required").is_some());

        let mut provider = manifest("com.example.provider");
        provider.library_names.insert("dynamic".to_owned());
        provider.uses_library_order.push("required".to_owned());
        provider.uses_libraries.insert("required".to_owned());
        registry
            .register_provider(&provider, true, false, None, signing(b"provider"), true)
            .unwrap();
        registry.packages.insert(
            provider.package_name.clone(),
            RegisteredPackage {
                manifest: Arc::new(provider),
            },
        );

        let mut consumer = manifest("com.example.consumer");
        consumer
            .uses_libraries
            .insert("android.test.runner".to_owned());
        consumer
            .uses_library_order
            .push("android.test.runner".to_owned());
        consumer.uses_libraries.insert("dynamic".to_owned());
        consumer.uses_library_order.push("dynamic".to_owned());
        consumer
            .uses_optional_libraries
            .insert("missing.optional".to_owned());
        consumer
            .uses_optional_library_order
            .push("missing.optional".to_owned());
        consumer
            .uses_native_libraries
            .insert("libnative.so".to_owned());
        consumer
            .uses_native_library_order
            .push("libnative.so".to_owned());

        let resolved = registry
            .resolve_for_manifest(&consumer)
            .unwrap();
        assert_eq!(
            resolved
                .libraries()
                .iter()
                .map(SharedLibraryInfo::name)
                .collect::<Vec<_>>(),
            [
                "android.test.runner",
                "dynamic",
                "libnative.so",
            ]
        );
        assert_eq!(
            resolved.code_paths(),
            [
                PathBuf::from("/system/test-runner.jar"),
                PathBuf::from("/data/app/com.example.provider/base.apk"),
                PathBuf::from("/system/required.jar"),
                PathBuf::from("libnative.so"),
            ]
        );

        // Two system APKs may declare the same dynamic library. The scanned first provider,
        // not the alphabetically first package, owns it (getAllowedSharedLibInfos/commit).
        let mut manifests = PackageManifestRegistry::default();
        for name in ["com.example.z", "com.example.a"] {
            let mut provider = manifest(name);
            provider.library_names.insert("duplicate.dynamic".to_owned());
            manifests.insert(provider).unwrap();
        }
        let settings = PackageSettingsRegistry::parse(br#"<packages>
            <package name="com.example.z" codePath="/system/app/z" userId="10001" publicFlags="1"/>
            <package name="com.example.a" codePath="/system/app/a" userId="10002" publicFlags="1"/>
        </packages>"#.as_slice()).unwrap();
        let registry = SharedLibraryRegistry::from_config(&config).with_installed(
            &settings, &manifests, &PackageManifestRegistry::default(),
            &["com.example.z".to_owned(), "com.example.a".to_owned()],
        ).unwrap();
        assert_eq!(registry.unversioned("duplicate.dynamic").unwrap().package_name(),
            Some("com.example.z"));
        // A known original APK declaring no such dynamic library contributes no provider.
        // An unavailable original APK projection must not be mistaken for that known state.
        let updated_settings = PackageSettingsRegistry::parse(br#"<packages>
            <package name="com.example.z" codePath="/data/app/z" userId="10001" publicFlags="129"/>
            <package name="com.example.a" codePath="/system/app/a" userId="10002" publicFlags="1"/>
        </packages>"#.as_slice()).unwrap();
        assert_eq!(SharedLibraryRegistry::from_config(&config).with_installed(
            &updated_settings, &manifests, &PackageManifestRegistry::default(),
            &["com.example.z".to_owned(), "com.example.a".to_owned()],
        ).unwrap_err().kind(), SharedLibraryErrorKind::InvalidState);
        let mut original = PackageManifestRegistry::default();
        original.insert(manifest("com.example.z")).unwrap();
        let registry = SharedLibraryRegistry::from_config(&config).with_installed(
            &updated_settings, &manifests, &original,
            &["com.example.z".to_owned(), "com.example.a".to_owned()],
        ).unwrap();
        assert_eq!(registry.unversioned("duplicate.dynamic").unwrap().package_name(),
            Some("com.example.a"));
        // Ordinary updated packages do not need an original APK for library admission at all.
        let registry = SharedLibraryRegistry::from_config(&config).with_installed(
            &updated_settings, &original, &PackageManifestRegistry::default(),
            &["com.example.z".to_owned()],
        ).unwrap();
        assert!(registry.unversioned("duplicate.dynamic").is_none());
    }

    #[test]
    fn versioned_dependencies_enforce_exact_version_and_certificate_semantics() {
        let config = SharedLibraryConfig::new(34);
        let mut registry = SharedLibraryRegistry::from_config(&config);
        let certificate = b"static certificate";
        let digest = encode_hex(&sha256(certificate));
        let mut provider = manifest("com.example.provider_7");
        provider.manifest_package_name = "com.example.provider".to_owned();
        provider.static_shared_library = true;
        provider.static_shared_library_name = Some("com.example.static".to_owned());
        provider.static_shared_library_version = 7;
        provider.version_code = 10;
        registry
            .register_provider(&provider, false, false, None, signing(certificate), true)
            .unwrap();
        registry.packages.insert(
            provider.package_name.clone(),
            RegisteredPackage {
                manifest: Arc::new(provider),
            },
        );

        let mut consumer = manifest("com.example.consumer");
        consumer
            .uses_static_libraries
            .push(VersionedLibraryDependency {
                name: "com.example.static".to_owned(),
                version: 7,
                certificate_digests: vec![digest],
            });
        assert!(registry
            .resolve_for_manifest(&consumer)
            .is_ok());
        consumer.library_names.insert("consumer.library".to_owned());
        registry.register_provider(&consumer, true, false, None, signing(b"consumer"), true)
            .unwrap();
        let consumer_library = LibraryKey {
            name: "consumer.library".to_owned(), version: VERSION_UNDEFINED,
        };
        registry.libraries.get_mut(&consumer_library).unwrap().dependencies = Some(vec![
            LibraryKey { name: "stale.library".to_owned(), version: VERSION_UNDEFINED },
        ]);
        registry.packages.insert(consumer.package_name.clone(), RegisteredPackage {
            manifest: Arc::new(consumer.clone()),
        });
        let restrictions = b"<package-restrictions><pkg name=\"com.example.provider_7\" installed=\"false\" hidden=\"true\" stopped=\"true\"/><pkg name=\"com.example.consumer\" installed=\"true\"/></package-restrictions>";
        let mut users = BTreeMap::from([
            (0, PackageUserStateRegistry::parse(&restrictions[..]).unwrap()),
            (10, PackageUserStateRegistry::parse(&restrictions[..]).unwrap()),
        ]);
        let mut absent = users[&10].state("com.example.consumer");
        absent.installed = false;
        users.get_mut(&10).unwrap().set_state("com.example.consumer", absent).unwrap();
        let provider_before = users[&0].state("com.example.provider_7");
        let mut settings = PackageSettingsRegistry::parse(br#"<packages>
            <package name="com.example.provider_7" codePath="/data/app/provider" userId="10001"/>
            <package name="com.example.consumer" codePath="/system/app/consumer" userId="10002" publicFlags="1"/>
        </packages>"#.as_slice()).unwrap();
        registry.update_boot_shared_libraries(
            &["com.example.provider_7".to_owned(), consumer.package_name.clone()],
            &mut settings, &[0, 10], &mut users,
        ).unwrap();
        assert_eq!(registry.unversioned("consumer.library").unwrap().dependencies,
            Some(vec![LibraryKey { name: "com.example.static".to_owned(), version: 7 }]));
        assert!(registry.versioned("com.example.static", 7).unwrap().dependencies.is_none());
        assert_eq!(settings.package(&consumer.package_name).unwrap().uses_library_files(),
            &[PathBuf::from("/data/app/com.example.provider_7/base.apk")]);
        // PackageStateUnserialized fields are recomputed by scan, not written to packages.xml.
        let mut bytes = Vec::new();
        settings.write_abx(&mut bytes).unwrap();
        assert!(PackageSettingsRegistry::parse(bytes.as_slice()).unwrap()
            .package(&consumer.package_name).unwrap().uses_library_files().is_empty());
        let mut provider_expected = provider_before;
        provider_expected.installed = true;
        assert_eq!(users[&0].state("com.example.provider_7"), provider_expected);
        assert_eq!(users[&10].state("com.example.provider_7"), provider_before);
        consumer.uses_static_libraries[0].version = 8;
        assert_eq!(
            registry
                .resolve_for_manifest(&consumer)
                .unwrap_err()
                .kind(),
            SharedLibraryErrorKind::MissingRequired
        );
        consumer.uses_static_libraries[0].version = 7;
        consumer.uses_static_libraries[0].certificate_digests = vec!["not-hex".to_owned()];
        assert_eq!(
            registry
                .resolve_for_manifest(&consumer)
                .unwrap_err()
                .kind(),
            SharedLibraryErrorKind::BadCertificateDigest
        );

        // ComputerEngine looks up the declaring package, not the library or synthetic name.
        assert!(registry.static_library_infos("com.example.static").is_empty());
        assert!(registry.static_library_infos("com.example.provider_7").is_empty());
        let mut older = manifest("com.example.provider_3");
        older.manifest_package_name = "com.example.provider".to_owned();
        older.static_shared_library = true;
        older.static_shared_library_name = Some("com.example.static".to_owned());
        older.static_shared_library_version = 3;
        older.version_code = 5;
        registry.register_provider(&older, false, false, None, signing(certificate), true).unwrap();
        assert_eq!(registry.static_library_infos("com.example.provider").iter()
            .map(|info| (info.version(), info.declaring_package_version())).collect::<Vec<_>>(),
            vec![(Some(3), 5), (Some(7), 10)]);
        let original = registry.clone();
        registry.remove_provider("com.example.provider_7");
        assert_eq!(registry.static_library_infos("com.example.provider").len(), 1);
        registry.remove_provider("com.example.provider_3");
        assert!(registry.static_library_infos("com.example.provider").is_empty());
        assert_eq!(original.static_library_infos("com.example.provider").len(), 2);
    }

    #[test]
    fn immutable_package_snapshots_share_replace_and_retire_parsed_objects() {
        let name = "com.example.provider";
        let mut manifests = PackageManifestRegistry::default();
        let mut parsed = manifest(name);
        parsed.version_code = 1;
        manifests.insert(parsed).unwrap();
        let settings = PackageSettingsRegistry::parse(br#"<packages>
            <package name="com.example.provider" codePath="/system/app/provider"
                userId="10001" publicFlags="1"/>
        </packages>"#.as_slice()).unwrap();
        let libraries = SharedLibraryRegistry::from_config(&SharedLibraryConfig::new(34))
            .with_installed(&settings, &manifests, &PackageManifestRegistry::default(),
                &[name.to_owned()]).unwrap();
        let old = Arc::downgrade(manifests.shared_package(name).unwrap());
        assert!(Arc::ptr_eq(manifests.shared_package(name).unwrap(),
            &libraries.packages[name].manifest));
        let old_packages = manifests.clone();
        let old_libraries = libraries.clone();
        assert!(Arc::ptr_eq(old_packages.shared_package(name).unwrap(),
            &old_libraries.packages[name].manifest));

        let mut replacement = manifest(name);
        replacement.version_code = 2;
        let replacement = Arc::new(replacement);
        let next = libraries.reconcile_incoming(&[IncomingLibraryPackage {
            manifest: &replacement, signing: signing(b"provider"), system: true,
            updated_system: true, preloaded: None,
        }]).unwrap();
        manifests.upsert_reconciled(replacement.clone()).unwrap();
        assert!(Arc::ptr_eq(manifests.shared_package(name).unwrap(),
            &next.registry.packages[name].manifest));
        assert_eq!(old_packages.package(name).unwrap().version_code, 1);
        assert_eq!(old_libraries.packages[name].manifest.version_code, 1);
        assert_eq!(manifests.package(name).unwrap().version_code, 2);
        drop(libraries);
        drop(old_packages);
        assert!(old.upgrade().is_some());
        drop(old_libraries);
        assert!(old.upgrade().is_none());

        let last = Arc::downgrade(&replacement);
        let removed = next.registry.reconcile_removal(name, |_| true).unwrap();
        manifests.remove(name).unwrap();
        drop(replacement);
        assert!(last.upgrade().is_some()); // Existing Computer reader retains its version.
        drop(next);
        assert!(last.upgrade().is_none());
        assert!(!removed.packages.contains_key(name));
    }

    #[test]
    fn batch_rejects_duplicate_provider_and_static_version_code_disorder() {
        let config = SharedLibraryConfig::new(34);
        let registry = SharedLibraryRegistry::from_config(&config);
        let mut first = manifest("com.example.one_1");
        first.manifest_package_name = "com.example.one".to_owned();
        first.static_shared_library = true;
        first.static_shared_library_name = Some("library".to_owned());
        first.static_shared_library_version = 1;
        first.version_code = 20;
        let first = Arc::new(first);
        let first_incoming = IncomingLibraryPackage {
            manifest: &first,
            signing: signing(b"one"),
            system: false,
            updated_system: false,
            preloaded: None,
        };
        let installed = registry.reconcile_incoming(&[first_incoming]).unwrap();
        assert!(installed
            .package_resolutions
            .contains_key("com.example.one_1"));

        let mut lower_code = manifest("com.example.two_2");
        lower_code.manifest_package_name = "com.example.two".to_owned();
        lower_code.static_shared_library = true;
        lower_code.static_shared_library_name = Some("library".to_owned());
        lower_code.static_shared_library_version = 2;
        lower_code.version_code = 19;
        let lower_code = Arc::new(lower_code);
        let error = installed
            .registry
            .reconcile_incoming(&[IncomingLibraryPackage {
                manifest: &lower_code,
                signing: signing(b"two"),
                system: false,
                updated_system: false,
                preloaded: None,
            }])
            .unwrap_err();
        assert_eq!(error.kind(), SharedLibraryErrorKind::VersionOrdering);

        let mut duplicate = first.as_ref().clone();
        duplicate.package_name = "com.example.duplicate_1".to_owned();
        duplicate.manifest_package_name = "com.example.duplicate".to_owned();
        let duplicate = Arc::new(duplicate);
        let error = registry
            .reconcile_incoming(&[
                IncomingLibraryPackage {
                    manifest: &first,
                    signing: signing(b"one"),
                    system: false,
                    updated_system: false,
                    preloaded: None,
                },
                IncomingLibraryPackage {
                    manifest: &duplicate,
                    signing: signing(b"duplicate"),
                    system: false,
                    updated_system: false,
                    preloaded: None,
                },
            ])
            .unwrap_err();
        assert_eq!(error.kind(), SharedLibraryErrorKind::DuplicateProvider);
    }

    #[cfg(target_os = "android")]
    #[test]
    fn live_reference_configuration_and_installed_registry_match_package_manager() {
        let load = SharedLibraryConfigLoad::read_android_device().unwrap();
        assert!(
            load.warnings.is_empty(),
            "shared-library config warnings: {:?}",
            load.warnings
        );
        assert_eq!(load.config.len(), 17);
        assert_eq!(
            load.config.library("android.test.base").unwrap().file(),
            Path::new("/system/framework/android.test.base.jar")
        );
        assert_eq!(
            load.config.library("android.net.ipsec.ike").unwrap().file(),
            Path::new("/apex/com.android.ipsec/javalib/android.net.ipsec.ike.jar")
        );

        let settings = PackageSettingsRegistry::load("/data/system/packages.xml").unwrap();
        let manifests = PackageManifestRegistry::scan_settings(
            &settings,
            "/system/framework/framework-res.apk",
        )
        .unwrap();
        let mut disabled_manifests = PackageManifestRegistry::default();
        for (name, setting) in settings.disabled_system_packages() {
            let manifest =
                PackageManifest::scan(setting.code_path(), "/system/framework/framework-res.apk")
                    .unwrap();
            assert_eq!(manifest.package_name, name);
            disabled_manifests.insert(manifest).unwrap();
        }
        let registry = SharedLibraryRegistry::from_config(&load.config).with_installed(
            &settings,
            &manifests,
            &disabled_manifests,
            &manifests.packages().map(|(name, _)| name.to_owned()).collect::<Vec<_>>(),
        )
        .unwrap();
        let libraries = registry
            .libraries()
            .map(|library| (library.name().to_owned(), library.version(), library.kind()))
            .collect::<Vec<_>>();
        assert_eq!(libraries.len(), 19, "live libraries: {libraries:?}");
        assert_eq!(
            registry
                .unversioned("android.ext.shared")
                .unwrap()
                .package_name(),
            Some("android.ext.shared")
        );
        assert_eq!(
            registry
                .unversioned("com.android.cts.ctsshim.shared_library")
                .unwrap()
                .package_name(),
            Some("com.android.cts.ctsshim")
        );
    }
}
