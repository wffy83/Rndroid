// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned ABI and APK native-library reconciliation.
//!
//! This is the native counterpart of Android 14 `PackageAbiHelperImpl` and the Java policy half
//! of `NativeLibraryHelper`. Zip validation and extraction stay in the mature C++ implementation
//! behind one narrow C ABI. Incremental storage remains an external authority and is represented
//! only by explicit configure/rollback calls. ART dexopt/profile behavior is intentionally absent.

pub use native_framework::native_runtime_abi::BootRuntimeAbiFacts;
#[cfg(any(test, not(target_os = "android")))]
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, CStr, CString};
use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

const INSTALL_SUCCEEDED: i32 = 1;
const INSTALL_FAILED_NO_MATCHING_ABIS: i32 = -113;
const NO_NATIVE_LIBRARIES: i32 = -114;
const ERROR_BUFFER_SIZE: usize = 512;

/// Native ABI bitness used by Android's separate supported-32 and supported-64 lists.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AbiBitness {
    /// A 32-bit ABI and instruction set.
    Bit32,
    /// A 64-bit ABI and instruction set.
    Bit64,
}

/// Semantic instruction-set selection passed from Package to a native process launcher.
///
/// `SystemDefault` preserves the API-34 distinction between an absent `primaryCpuAbi` and an
/// explicitly selected ABI.  The associated [`PackageProcessInstructionSet`] still records the
/// preferred ABI's authoritative instruction set and bitness, but consumers must not treat that
/// as an explicit package ABI selection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageProcessInstructionSetKind {
    /// No package primary ABI was selected; the process uses the system default ISA.
    SystemDefault,
    /// The selected ABI maps to Android's `arm64` instruction set.
    Arm64,
    /// The selected ABI maps to another exact instruction set.
    Other,
}

/// Package's lossless process instruction-set fact derived from the selected primary ABI.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageProcessInstructionSet {
    kind: PackageProcessInstructionSetKind,
    instruction_set: String,
    bitness: AbiBitness,
}

impl PackageProcessInstructionSet {
    /// Returns whether Package selected a concrete ABI or retained the system default.
    pub fn kind(&self) -> PackageProcessInstructionSetKind {
        self.kind
    }

    /// Returns the exact Package ABI authority instruction-set name.
    pub fn instruction_set(&self) -> &str {
        &self.instruction_set
    }

    /// Returns the authoritative bitness of that instruction set.
    pub fn bitness(&self) -> AbiBitness {
        self.bitness
    }
}

/// One device-supported ABI and the instruction set used for its native libraries.
#[cfg(any(test, not(target_os = "android")))]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SupportedAbi {
    name: String,
    instruction_set: String,
    bitness: AbiBitness,
}

#[cfg(any(test, not(target_os = "android")))]
impl SupportedAbi {
    /// Creates one supported ABI mapping.
    pub fn new(
        name: impl Into<String>,
        instruction_set: impl Into<String>,
        bitness: AbiBitness,
    ) -> Self {
        Self {
            name: name.into(),
            instruction_set: instruction_set.into(),
            bitness,
        }
    }

    /// Returns the Android ABI name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the instruction-set directory name.
    pub fn instruction_set(&self) -> &str {
        &self.instruction_set
    }

    /// Returns whether this ABI is 32- or 64-bit.
    pub fn bitness(&self) -> AbiBitness {
        self.bitness
    }
}

#[derive(Clone, Copy)]
struct SupportedAbiView<'a> {
    name: &'a str,
    instruction_set: &'a str,
    bitness: AbiBitness,
}

impl SupportedAbiView<'_> {
    fn name(&self) -> &str {
        self.name
    }

    fn instruction_set(&self) -> &str {
        self.instruction_set
    }

    fn bitness(&self) -> AbiBitness {
        self.bitness
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum PackageAbiFacts {
    Boot(Arc<BootRuntimeAbiFacts>),
    #[cfg(any(test, not(target_os = "android")))]
    Test(Vec<SupportedAbi>),
}

/// Immutable device ABI facts corresponding to `Build.SUPPORTED_ABIS` and Environment roots.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageAbiEnvironment {
    facts: PackageAbiFacts,
    app_lib32_install_dir: PathBuf,
    partition_roots: Vec<PathBuf>,
}

impl PackageAbiEnvironment {
    fn new(
        facts: PackageAbiFacts,
        app_lib32_install_dir: impl Into<PathBuf>,
        partition_roots: Vec<PathBuf>,
    ) -> Result<Self, PackageAbiError> {
        let app_lib32_install_dir = app_lib32_install_dir.into();
        require_absolute_normal_path(&app_lib32_install_dir, "app-lib root")?;
        if partition_roots.is_empty() {
            return Err(contract("bundled-app partition root list is empty"));
        }
        for root in &partition_roots {
            require_absolute_normal_path(root, "partition root")?;
        }
        Ok(Self {
            facts,
            app_lib32_install_dir,
            partition_roots,
        })
    }

    /// Constructs Package's filesystem ABI policy around D01's one boot ABI authority.
    pub fn android(runtime_abis: Arc<BootRuntimeAbiFacts>) -> Result<Self, PackageAbiError> {
        Self::new(
            PackageAbiFacts::Boot(runtime_abis),
            "/data/app-lib",
            [
                "/system",
                "/oem",
                "/vendor",
                "/odm",
                "/product",
                "/system_ext",
                "/apex",
            ]
            .into_iter()
            .map(PathBuf::from)
            .collect(),
        )
    }

    #[cfg(any(test, not(target_os = "android")))]
    /// Constructs Package-owned fixture facts for Host tests only; Android product
    /// libraries do not expose this constructor or the synthetic ABI variant.
    pub fn new_for_test(
        supported_abis: Vec<SupportedAbi>,
        app_lib32_install_dir: impl Into<PathBuf>,
        partition_roots: Vec<PathBuf>,
    ) -> Result<Self, PackageAbiError> {
        if supported_abis.is_empty() {
            return Err(contract("device supported ABI list is empty"));
        }
        let mut names = BTreeSet::new();
        let mut instruction_set_bitness = BTreeMap::new();
        for abi in &supported_abis {
            if abi.name.is_empty() || abi.instruction_set.is_empty() {
                return Err(contract("supported ABI name/instruction set is empty"));
            }
            if !names.insert(abi.name.clone()) {
                return Err(contract(format!("duplicate supported ABI {:?}", abi.name)));
            }
            if let Some(previous) =
                instruction_set_bitness.insert(abi.instruction_set.clone(), abi.bitness)
            {
                if previous != abi.bitness {
                    return Err(contract(format!(
                        "instruction set {:?} has conflicting bitness",
                        abi.instruction_set
                    )));
                }
            }
        }
        Self::new(
            PackageAbiFacts::Test(supported_abis),
            app_lib32_install_dir,
            partition_roots,
        )
    }

    fn supported_abis(&self) -> Result<Vec<SupportedAbiView<'_>>, PackageAbiError> {
        match &self.facts {
            PackageAbiFacts::Boot(facts) => facts
                .supported_abis()
                .into_iter()
                .map(|name| self.abi_view(name))
                .collect(),
            #[cfg(any(test, not(target_os = "android")))]
            PackageAbiFacts::Test(abis) => Ok(abis
                .iter()
                .map(|abi| SupportedAbiView {
                    name: abi.name(),
                    instruction_set: abi.instruction_set(),
                    bitness: abi.bitness(),
                })
                .collect()),
        }
    }

    /// Maps Package's selected primary ABI to the process ISA fact used by API-34 ProcessList.
    ///
    /// An absent primary ABI deliberately remains `SystemDefault`. An explicit ABI must exist in
    /// this same environment; a stale or cross-device Settings value fails closed.
    pub fn process_instruction_set(
        &self,
        selected_primary_abi: Option<&str>,
    ) -> Result<PackageProcessInstructionSet, PackageAbiError> {
        let (kind, abi) = match selected_primary_abi {
            Some(name) => {
                let abi = self
                    .abi(name)?
                    .ok_or_else(|| incompatible(format!("selected ABI {name:?} is unsupported")))?;
                let kind = if abi.instruction_set() == "arm64" {
                    PackageProcessInstructionSetKind::Arm64
                } else {
                    PackageProcessInstructionSetKind::Other
                };
                (kind, abi)
            }
            None => {
                let abi = self
                    .supported_abis()?
                    .into_iter()
                    .next()
                    .ok_or_else(|| incompatible("device supported ABI list is empty"))?;
                (PackageProcessInstructionSetKind::SystemDefault, abi)
            }
        };
        Ok(PackageProcessInstructionSet {
            kind,
            instruction_set: abi.instruction_set().to_owned(),
            bitness: abi.bitness(),
        })
    }

    fn supported_by_bitness(
        &self,
        bitness: AbiBitness,
    ) -> Result<Vec<SupportedAbiView<'_>>, PackageAbiError> {
        match &self.facts {
            PackageAbiFacts::Boot(facts) => {
                let names = match bitness {
                    AbiBitness::Bit32 => facts.supported_32_bit_abis(),
                    AbiBitness::Bit64 => facts.supported_64_bit_abis(),
                };
                names.into_iter().map(|name| self.abi_view(name)).collect()
            }
            #[cfg(any(test, not(target_os = "android")))]
            PackageAbiFacts::Test(_) => Ok(self
                .supported_abis()?
                .into_iter()
                .filter(|abi| abi.bitness == bitness)
                .collect()),
        }
    }

    fn abi(&self, name: &str) -> Result<Option<SupportedAbiView<'_>>, PackageAbiError> {
        match &self.facts {
            PackageAbiFacts::Boot(facts) => {
                let Some(supported_name) = facts
                    .supported_abis()
                    .into_iter()
                    .find(|candidate| *candidate == name)
                else {
                    return Ok(None);
                };
                self.abi_view(supported_name).map(Some)
            }
            #[cfg(any(test, not(target_os = "android")))]
            PackageAbiFacts::Test(abis) => {
                Ok(abis
                    .iter()
                    .find(|abi| abi.name == name)
                    .map(|abi| SupportedAbiView {
                        name: abi.name(),
                        instruction_set: abi.instruction_set(),
                        bitness: abi.bitness(),
                    }))
            }
        }
    }

    fn abi_view<'a>(&'a self, name: &'a str) -> Result<SupportedAbiView<'a>, PackageAbiError> {
        #[cfg(all(not(test), target_os = "android"))]
        let PackageAbiFacts::Boot(facts) = &self.facts;
        #[cfg(any(test, not(target_os = "android")))]
        let facts = match &self.facts {
            PackageAbiFacts::Boot(facts) => facts,
            PackageAbiFacts::Test(_) => {
                return Err(contract("test ABI facts cannot use the boot ABI lookup"));
            }
        };
        let instruction_set = facts
            .instruction_set_for_abi(name)
            .map_err(|error| incompatible(error.to_string()))?;
        let bitness = if facts
            .is_64_bit_abi(name)
            .map_err(|error| incompatible(error.to_string()))?
        {
            AbiBitness::Bit64
        } else {
            AbiBitness::Bit32
        };
        Ok(SupportedAbiView {
            name,
            instruction_set,
            bitness,
        })
    }

    fn instruction_set(&self, abi: Option<&str>) -> Result<&str, PackageAbiError> {
        match abi {
            Some(name) => self
                .abi(name)?
                .map(|abi| abi.instruction_set)
                .ok_or_else(|| incompatible(format!("selected ABI {name:?} is unsupported"))),
            None => self
                .supported_abis()?
                .into_iter()
                .next()
                .map(|abi| abi.instruction_set)
                .ok_or_else(|| incompatible("device supported ABI list is empty")),
        }
    }
}

/// Package facts frozen by Package parsing/session owners before ABI policy executes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageAbiRequest {
    /// Parsed package name.
    pub package_name: String,
    /// Current staged/boot code path containing `apk_paths` and receiving pre-rename effects.
    pub scan_code_path: PathBuf,
    /// Package-owner-selected final code path used in the published runtime projection.
    pub final_code_path: PathBuf,
    /// Final base APK path, used to select the bundled partition root.
    pub final_base_apk_path: PathBuf,
    /// Exact base/split APKs in PackageLite order at the current scan path.
    pub apk_paths: Vec<PathBuf>,
    /// Whether the package requests both supported bitnesses.
    pub multi_arch: bool,
    /// Whether Package should prefer a 32-bit primary ABI.
    pub prefer_32_bit_abi: bool,
    /// Whether manifest policy permits native-library extraction.
    pub extract_native_libs: bool,
    /// Whether debuggable native-library handling is permitted.
    pub debuggable: bool,
    /// Whether this package is itself a shared-library provider.
    pub is_library: bool,
    /// Whether the active package is supplied by a system partition.
    pub is_system_app: bool,
    /// Whether this is a data update of a system package.
    pub is_updated_system_app: bool,
    /// Whether code is backed by IncrementalService.
    pub is_incremental: bool,
    /// Authorized override after `CLEAR_ABI_OVERRIDE` (`-`) normalization.
    pub cpu_abi_override: Option<String>,
}

/// Primary/secondary ABI plus their instruction sets.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PackageAbis {
    primary: Option<String>,
    secondary: Option<String>,
    primary_instruction_set: Option<String>,
    secondary_instruction_set: Option<String>,
}

impl PackageAbis {
    /// Returns the selected primary ABI.
    pub fn primary(&self) -> Option<&str> {
        self.primary.as_deref()
    }

    /// Returns the selected secondary ABI.
    pub fn secondary(&self) -> Option<&str> {
        self.secondary.as_deref()
    }

    /// Returns the primary ABI's instruction set.
    pub fn primary_instruction_set(&self) -> Option<&str> {
        self.primary_instruction_set.as_deref()
    }

    /// Returns the secondary ABI's instruction set.
    pub fn secondary_instruction_set(&self) -> Option<&str> {
        self.secondary_instruction_set.as_deref()
    }
}

/// Runtime native-library paths applied to AndroidPackage/ApplicationInfo consumers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeLibraryPaths {
    root_dir: PathBuf,
    root_requires_isa: bool,
    primary_dir: PathBuf,
    secondary_dir: Option<PathBuf>,
}

impl NativeLibraryPaths {
    /// Returns the package native-library root.
    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    /// Returns whether ABI instruction-set subdirectories are required below the root.
    pub fn root_requires_isa(&self) -> bool {
        self.root_requires_isa
    }

    /// Returns the primary ABI library directory.
    pub fn primary_dir(&self) -> &Path {
        &self.primary_dir
    }

    /// Returns the secondary ABI library directory, when selected.
    pub fn secondary_dir(&self) -> Option<&Path> {
        self.secondary_dir.as_deref()
    }
}

/// Immutable ABI fields that Package's unpublished Settings working copy consumes atomically.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageAbiSettingsProjection {
    package_name: String,
    native_library_path: PathBuf,
    primary_cpu_abi: Option<String>,
    secondary_cpu_abi: Option<String>,
    cpu_abi_override: Option<String>,
}

impl PackageAbiSettingsProjection {
    /// Returns the package receiving these Settings fields.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Returns the persisted native-library root path.
    pub fn native_library_path(&self) -> &Path {
        &self.native_library_path
    }

    /// Returns the persisted primary CPU ABI.
    pub fn primary_cpu_abi(&self) -> Option<&str> {
        self.primary_cpu_abi.as_deref()
    }

    /// Returns the persisted secondary CPU ABI.
    pub fn secondary_cpu_abi(&self) -> Option<&str> {
        self.secondary_cpu_abi.as_deref()
    }

    /// Returns the normalized installer ABI override.
    pub fn cpu_abi_override(&self) -> Option<&str> {
        self.cpu_abi_override.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        package_name: impl Into<String>,
        native_library_path: impl Into<PathBuf>,
        primary_cpu_abi: Option<&str>,
        secondary_cpu_abi: Option<&str>,
        cpu_abi_override: Option<&str>,
    ) -> Self {
        Self {
            package_name: package_name.into(),
            native_library_path: native_library_path.into(),
            primary_cpu_abi: primary_cpu_abi.map(str::to_owned),
            secondary_cpu_abi: secondary_cpu_abi.map(str::to_owned),
            cpu_abi_override: cpu_abi_override.map(str::to_owned),
        }
    }
}

/// Complete publishable Package ABI result. It contains no effect capability.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageAbiProjection {
    abis: PackageAbis,
    native_library_paths: NativeLibraryPaths,
    primary_native_library_path_32: Option<PathBuf>,
    settings: PackageAbiSettingsProjection,
    final_code_path: PathBuf,
}

impl PackageAbiProjection {
    /// Returns selected ABI identities and instruction sets.
    pub fn abis(&self) -> &PackageAbis {
        &self.abis
    }

    /// Returns publishable native-library paths.
    pub fn native_library_paths(&self) -> &NativeLibraryPaths {
        &self.native_library_paths
    }

    /// Exact path passed to installd's per-user native-library symlink operation. API 34 emits
    /// this only when the selected primary ABI is 32-bit; a 32-bit secondary ABI is not linked.
    pub fn primary_native_library_path_32(&self) -> Option<&Path> {
        self.primary_native_library_path_32.as_deref()
    }

    /// Returns Package Settings fields for the same ABI decision.
    pub fn settings(&self) -> &PackageAbiSettingsProjection {
        &self.settings
    }

    /// Returns the final code path bound to this projection.
    pub fn final_code_path(&self) -> &Path {
        &self.final_code_path
    }
}

/// Stable failure category for ABI selection and native-library effects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageAbiErrorKind {
    /// Caller-supplied Package facts violate the ABI contract.
    InvalidContract,
    /// APK native-library content is malformed.
    InvalidApk,
    /// No device ABI is compatible with the package.
    IncompatibleAbi,
    /// A native-library filesystem or Incremental effect failed.
    NativeLibraryEffect,
    /// Restoring a partially applied effect failed.
    Rollback,
}

/// ABI failure with a stable category and owner diagnostic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageAbiError {
    kind: PackageAbiErrorKind,
    message: String,
}

impl PackageAbiError {
    /// Returns the stable failure category.
    pub fn kind(&self) -> PackageAbiErrorKind {
        self.kind
    }
}

impl fmt::Display for PackageAbiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "package ABI {:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for PackageAbiError {}

fn error(kind: PackageAbiErrorKind, message: impl Into<String>) -> PackageAbiError {
    PackageAbiError {
        kind,
        message: message.into(),
    }
}

fn contract(message: impl Into<String>) -> PackageAbiError {
    error(PackageAbiErrorKind::InvalidContract, message)
}

fn invalid_apk(message: impl Into<String>) -> PackageAbiError {
    error(PackageAbiErrorKind::InvalidApk, message)
}

fn incompatible(message: impl Into<String>) -> PackageAbiError {
    error(PackageAbiErrorKind::IncompatibleAbi, message)
}

/// Result of scanning one APK against an ordered ABI list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SupportedAbiMatch {
    /// The APK contains no native libraries.
    NoNativeLibraries,
    /// Native libraries exist but none match the supplied ABI order.
    NoMatchingAbi,
    /// Index of the first supported ABI matched by the APK.
    Match(usize),
}

/// Read-only native-library inspection. Tests can supply frozen APK facts without side effects.
pub trait NativeLibraryInspector {
    /// Finds the first supported ABI contained in one APK.
    fn find_supported_abi(
        &self,
        apk_path: &Path,
        supported_abis: &[&str],
        debuggable: bool,
    ) -> Result<SupportedAbiMatch, String>;

    /// Reports whether the APK contains legacy RenderScript bitcode.
    fn has_renderscript_bitcode(&self, apk_path: &Path) -> Result<bool, String>;
}

/// Effect seam. Incremental implementations must delegate to the existing Incremental authority.
pub trait NativeLibraryEffects {
    /// Creates or validates one extraction directory.
    fn prepare_directory(&self, path: &Path) -> Result<(), String>;

    /// Copies one APK's matching libraries into its prepared destination.
    fn copy_native_binaries(
        &self,
        apk_path: &Path,
        destination: &Path,
        abi: &str,
        extract_native_libs: bool,
        debuggable: bool,
    ) -> Result<(), String>;

    /// Configures IncrementalService native binaries for one APK.
    fn configure_incremental_native_binaries(
        &self,
        apk_path: &Path,
        relative_lib_dir: &Path,
        abi: &str,
        extract_native_libs: bool,
    ) -> Result<(), String>;

}

/// Production ZipFileRO implementation. Incremental methods fail closed until composed with the
/// existing Incremental service adapter by Package's executor.
#[derive(Clone, Copy, Debug, Default)]
pub struct CxxNativeLibraryHelper;

impl NativeLibraryInspector for CxxNativeLibraryHelper {
    fn find_supported_abi(
        &self,
        apk_path: &Path,
        supported_abis: &[&str],
        debuggable: bool,
    ) -> Result<SupportedAbiMatch, String> {
        cxx_find_supported_abi(apk_path, supported_abis, debuggable)
    }

    fn has_renderscript_bitcode(&self, apk_path: &Path) -> Result<bool, String> {
        cxx_has_renderscript_bitcode(apk_path)
    }
}

impl NativeLibraryEffects for CxxNativeLibraryHelper {
    fn prepare_directory(&self, path: &Path) -> Result<(), String> {
        cxx_prepare_directory(path)
    }

    fn copy_native_binaries(
        &self,
        apk_path: &Path,
        destination: &Path,
        abi: &str,
        extract_native_libs: bool,
        debuggable: bool,
    ) -> Result<(), String> {
        cxx_copy_native_binaries(apk_path, destination, abi, extract_native_libs, debuggable)
    }

    fn configure_incremental_native_binaries(
        &self,
        _apk_path: &Path,
        _relative_lib_dir: &Path,
        _abi: &str,
        _extract_native_libs: bool,
    ) -> Result<(), String> {
        Err("Incremental native-library authority was not supplied".to_owned())
    }

}

#[derive(Clone, Debug)]
enum NativeLibraryAction {
    Copy {
        apk_path: PathBuf,
        destination: PathBuf,
        abi: String,
        extract_native_libs: bool,
        debuggable: bool,
    },
    Incremental {
        apk_path: PathBuf,
        relative_lib_dir: PathBuf,
        abi: String,
        extract_native_libs: bool,
    },
}

/// A read-only ABI decision plus exact effects. Consuming `apply` prevents replay.
#[derive(Debug)]
pub struct PreparedPackageAbi {
    projection: PackageAbiProjection,
    actions: Vec<NativeLibraryAction>,
    extraction_roots: Vec<PathBuf>,
    extraction_directories: Vec<PathBuf>,
}

impl PreparedPackageAbi {
    /// Returns the read-only projection before effects are applied.
    pub fn projection(&self) -> &PackageAbiProjection {
        &self.projection
    }

    /// Applies prepared filesystem/Incremental effects and returns the regular-filesystem guard.
    /// Incremental effects stay owned by PackageInstaller's exact stage lifecycle, matching
    /// API-34, which exposes no per-ABI rollback operation.
    pub fn apply(
        self,
        effects: &dyn NativeLibraryEffects,
    ) -> Result<AppliedPackageAbi, PackageAbiError> {
        let mut applied = AppliedPackageAbi {
            projection: Some(self.projection),
            backups: Vec::new(),
            committed: false,
        };
        for root in self.extraction_roots {
            if let Err(failure) = applied.back_up_extraction_root(&root) {
                let rollback = applied.rollback_inner();
                return Err(effect_failure(failure, rollback));
            }
        }
        for directory in self.extraction_directories {
            if let Err(failure) = effects.prepare_directory(&directory) {
                let rollback = applied.rollback_inner();
                return Err(effect_failure(failure, rollback));
            }
        }
        for action in self.actions {
            let result = match &action {
                NativeLibraryAction::Copy {
                    apk_path,
                    destination,
                    abi,
                    extract_native_libs,
                    debuggable,
                } => effects.copy_native_binaries(
                    apk_path,
                    destination,
                    abi,
                    *extract_native_libs,
                    *debuggable,
                ),
                NativeLibraryAction::Incremental {
                    apk_path,
                    relative_lib_dir,
                    abi,
                    extract_native_libs,
                } => effects.configure_incremental_native_binaries(
                    apk_path,
                    relative_lib_dir,
                    abi,
                    *extract_native_libs,
                ),
            };
            if let Err(failure) = result {
                let rollback = applied.rollback_inner();
                return Err(effect_failure(failure, rollback));
            }
        }
        Ok(applied)
    }
}

#[derive(Debug)]
struct DirectoryBackup {
    live: PathBuf,
    backup: Option<PathBuf>,
}

/// Applied effects that must be committed only after Package's outer transaction publishes, or
/// rolled back while the unpublished working copy is discarded.
pub struct AppliedPackageAbi {
    projection: Option<PackageAbiProjection>,
    backups: Vec<DirectoryBackup>,
    committed: bool,
}

impl fmt::Debug for AppliedPackageAbi {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppliedPackageAbi")
            .field("projection", &self.projection)
            .field("backups", &self.backups)
            .field("committed", &self.committed)
            .finish()
    }
}

impl AppliedPackageAbi {
    /// Returns the projection protected by this uncommitted effect guard.
    pub fn projection(&self) -> &PackageAbiProjection {
        self.projection
            .as_ref()
            .expect("applied ABI projection is present until terminal consumption")
    }

    fn back_up_extraction_root(&mut self, live: &Path) -> Result<(), String> {
        let backup = live.with_extension("native-abi-backup");
        if fs::symlink_metadata(&backup).is_ok() {
            return Err(format!(
                "stale native-library backup exists at {}",
                backup.display()
            ));
        }
        let existing = match fs::symlink_metadata(live) {
            Ok(_) => {
                fs::rename(live, &backup).map_err(|error| {
                    format!(
                        "back up native-library directory {}: {error}",
                        live.display()
                    )
                })?;
                Some(backup)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(format!("inspect {}: {error}", live.display())),
        };
        self.backups.push(DirectoryBackup {
            live: live.to_owned(),
            backup: existing,
        });
        Ok(())
    }

    /// Discards the unpublished ABI transaction and restores every prior directory/configuration.
    pub fn rollback(mut self) -> Result<PackageAbiProjection, PackageAbiError> {
        let failures = self.rollback_inner();
        let projection = self
            .projection
            .take()
            .expect("ABI projection is present before terminal consumption");
        self.committed = true;
        if failures.is_empty() {
            Ok(projection)
        } else {
            Err(error(PackageAbiErrorKind::Rollback, failures.join("; ")))
        }
    }

    /// Finalizes effects after the same outer Package commit published the projection.
    /// Backup deletion is best effort just like AOSP's obsolete code cleanup and is reported.
    pub fn commit(mut self) -> PackageAbiEffectCommit {
        let mut cleanup_warnings = Vec::new();
        for backup in &self.backups {
            if let Some(path) = &backup.backup {
                if let Err(error) = remove_exact_path(path) {
                    cleanup_warnings.push(format!("remove ABI backup {}: {error}", path.display()));
                }
            }
        }
        self.committed = true;
        PackageAbiEffectCommit {
            projection: self
                .projection
                .take()
                .expect("ABI projection is present before terminal consumption"),
            cleanup_warnings,
        }
    }

    fn rollback_inner(&mut self) -> Vec<String> {
        let mut failures = Vec::new();
        for backup in self.backups.iter().rev() {
            if let Err(error) = remove_exact_path(&backup.live) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    failures.push(format!(
                        "remove {} during ABI rollback: {error}",
                        backup.live.display()
                    ));
                }
            }
            if let Some(saved) = &backup.backup {
                if let Err(error) = fs::rename(saved, &backup.live) {
                    failures.push(format!(
                        "restore ABI backup {} to {}: {error}",
                        saved.display(),
                        backup.live.display()
                    ));
                }
            }
        }
        self.backups.clear();
        failures
    }
}

impl Drop for AppliedPackageAbi {
    fn drop(&mut self) {
        if !self.committed {
            let _ = self.rollback_inner();
        }
    }
}

/// Committed ABI projection plus non-fatal obsolete-directory cleanup diagnostics.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageAbiEffectCommit {
    /// ABI projection safe to publish with Package state.
    pub projection: PackageAbiProjection,
    /// Failures cleaning obsolete backups after the commit point.
    pub cleanup_warnings: Vec<String>,
}

/// Prepares ABI selection and exact native-library effects without mutating filesystem or state.
pub fn prepare_package_abi(
    request: PackageAbiRequest,
    environment: &PackageAbiEnvironment,
    inspector: &dyn NativeLibraryInspector,
) -> Result<PreparedPackageAbi, PackageAbiError> {
    validate_request(&request, environment)?;
    let extract = !request.is_library
        && request.extract_native_libs
        && (!request.is_system_app || request.is_updated_system_app);
    let selection = select_abis(&request, environment, inspector, extract)?;
    let final_paths = derive_native_library_paths(
        &selection,
        &request.final_code_path,
        &request.final_base_apk_path,
        request.is_system_app,
        request.is_updated_system_app,
        environment,
    )?;
    let scan_paths = derive_native_library_paths(
        &selection,
        &request.scan_code_path,
        request
            .apk_paths
            .first()
            .ok_or_else(|| contract("package has no base APK"))?,
        request.is_system_app,
        request.is_updated_system_app,
        environment,
    )?;
    let mut actions = Vec::new();
    let mut extraction_roots = Vec::new();
    let mut extraction_directories = Vec::new();
    for (abi, destination) in selected_destinations(&selection, &scan_paths) {
        if request.is_incremental {
            let apk_parent = request.apk_paths[0]
                .parent()
                .ok_or_else(|| contract("Incremental base APK has no parent"))?;
            let relative_lib_dir = destination.strip_prefix(apk_parent).map_err(|_| {
                contract(format!(
                    "Incremental native-library path {} is outside APK parent {}",
                    destination.display(),
                    apk_parent.display()
                ))
            })?;
            require_relative_normal_path(relative_lib_dir, "Incremental library directory")?;
            for apk_path in &request.apk_paths {
                actions.push(NativeLibraryAction::Incremental {
                    apk_path: apk_path.clone(),
                    relative_lib_dir: relative_lib_dir.to_owned(),
                    abi: abi.to_owned(),
                    extract_native_libs: extract,
                });
            }
        } else {
            if extract {
                extraction_roots.push(scan_paths.root_dir.clone());
                extraction_directories.push(scan_paths.root_dir.clone());
                extraction_directories.push(destination.to_owned());
            }
            for apk_path in &request.apk_paths {
                actions.push(NativeLibraryAction::Copy {
                    apk_path: apk_path.clone(),
                    destination: destination.to_owned(),
                    abi: abi.to_owned(),
                    extract_native_libs: extract,
                    debuggable: request.debuggable,
                });
            }
        }
    }
    extraction_roots.sort();
    extraction_roots.dedup();
    extraction_directories.sort();
    extraction_directories.dedup();
    let projection = PackageAbiProjection {
        abis: selection.clone(),
        native_library_paths: final_paths.clone(),
        primary_native_library_path_32: match selection.primary.as_deref() {
            Some(abi) => environment
                .abi(abi)?
                .filter(|abi| abi.bitness() == AbiBitness::Bit32)
                .map(|_| final_paths.primary_dir.clone()),
            None => None,
        },
        settings: PackageAbiSettingsProjection {
            package_name: request.package_name,
            native_library_path: final_paths.root_dir,
            primary_cpu_abi: selection.primary,
            secondary_cpu_abi: selection.secondary,
            cpu_abi_override: normalize_override(request.cpu_abi_override),
        },
        final_code_path: request.final_code_path,
    };
    Ok(PreparedPackageAbi {
        projection,
        actions,
        extraction_roots,
        extraction_directories,
    })
}

fn validate_request(
    request: &PackageAbiRequest,
    environment: &PackageAbiEnvironment,
) -> Result<(), PackageAbiError> {
    if request.package_name.is_empty() || request.package_name.contains('\0') {
        return Err(contract("package name is empty or contains NUL"));
    }
    require_absolute_normal_path(&request.scan_code_path, "scan code path")?;
    require_absolute_normal_path(&request.final_code_path, "final code path")?;
    require_absolute_normal_path(&request.final_base_apk_path, "final base APK")?;
    if request.apk_paths.is_empty() {
        return Err(contract("package APK path list is empty"));
    }
    for apk in &request.apk_paths {
        require_absolute_normal_path(apk, "APK path")?;
    }
    if is_apk_path(&request.scan_code_path) {
        if request.apk_paths.len() != 1 || request.apk_paths[0] != request.scan_code_path {
            return Err(contract(
                "monolithic scan code path does not exactly own its sole APK",
            ));
        }
    } else if request
        .apk_paths
        .iter()
        .any(|apk| apk.parent() != Some(request.scan_code_path.as_path()))
    {
        return Err(contract(
            "cluster APK path is not a direct child of the scan code path",
        ));
    }
    if is_apk_path(&request.final_code_path) {
        if request.final_base_apk_path != request.final_code_path {
            return Err(contract(
                "monolithic final base APK differs from final code path",
            ));
        }
    } else if request.final_base_apk_path.parent() != Some(request.final_code_path.as_path()) {
        return Err(contract(
            "final base APK is not a direct child of final cluster code path",
        ));
    }
    if is_apk_path(&request.scan_code_path) != is_apk_path(&request.final_code_path) {
        return Err(contract(
            "scan and final code paths disagree on monolithic/cluster layout",
        ));
    }
    if request.is_updated_system_app && !request.is_system_app {
        return Err(contract("updated-system package is not marked system"));
    }
    if !request.multi_arch {
        if let Some(override_abi) = normalize_override(request.cpu_abi_override.clone()) {
            if environment.abi(&override_abi)?.is_none() {
                return Err(incompatible(format!(
                    "ABI override {override_abi:?} is unsupported"
                )));
            }
        }
    }
    if request.is_incremental && is_apk_path(&request.scan_code_path) {
        return Err(contract(
            "Incremental monolithic code path cannot contain its relative lib directory",
        ));
    }
    Ok(())
}

fn select_abis(
    request: &PackageAbiRequest,
    environment: &PackageAbiEnvironment,
    inspector: &dyn NativeLibraryInspector,
    extract: bool,
) -> Result<PackageAbis, PackageAbiError> {
    let mut primary = None;
    let mut secondary = None;
    if request.multi_arch {
        let supported_32 = environment.supported_by_bitness(AbiBitness::Bit32)?;
        let selected_32 = select_for_list(
            &request.apk_paths,
            &supported_32,
            request.debuggable,
            inspector,
            true,
        )?;
        if selected_32.is_some() && request.is_library && extract {
            return Err(error(
                PackageAbiErrorKind::NativeLibraryEffect,
                "shared-library native extraction is unsupported",
            ));
        }
        let supported_64 = environment.supported_by_bitness(AbiBitness::Bit64)?;
        let selected_64 = select_for_list(
            &request.apk_paths,
            &supported_64,
            request.debuggable,
            inspector,
            true,
        )?;
        if selected_64.is_some() && request.is_library && extract {
            return Err(error(
                PackageAbiErrorKind::NativeLibraryEffect,
                "shared-library native extraction is unsupported",
            ));
        }
        if let Some(abi) = selected_64 {
            primary = Some(abi);
        }
        if let Some(abi32) = selected_32 {
            if primary.is_some() {
                if request.prefer_32_bit_abi {
                    secondary = primary.take();
                    primary = Some(abi32);
                } else {
                    secondary = Some(abi32);
                }
            } else {
                primary = Some(abi32);
            }
        }
    } else {
        let override_abi = normalize_override(request.cpu_abi_override.clone());
        let mut candidates = match override_abi.as_deref() {
            Some(name) => vec![environment
                .abi(name)?
                .expect("request ABI override was validated")],
            None => environment.supported_abis()?,
        };
        let mut render_script_override = false;
        if override_abi.is_none()
            && !environment
                .supported_by_bitness(AbiBitness::Bit64)?
                .is_empty()
            && has_renderscript(&request.apk_paths, inspector)?
        {
            candidates = environment.supported_by_bitness(AbiBitness::Bit32)?;
            if candidates.is_empty() {
                return Err(incompatible(
                    "RenderScript bitcode package is unsupported on a 64-bit-only device",
                ));
            }
            render_script_override = true;
        }
        primary = select_for_list(
            &request.apk_paths,
            &candidates,
            request.debuggable,
            inspector,
            false,
        )?;
        if primary.is_some() && request.is_library {
            return Err(error(
                PackageAbiErrorKind::NativeLibraryEffect,
                "shared library with native libraries must be multiarch",
            ));
        }
        if primary.is_none() {
            primary = override_abi
                .or_else(|| render_script_override.then(|| candidates[0].name().to_owned()));
        }
    }

    if primary.is_none() && request.is_system_app && !request.is_updated_system_app {
        let bundled = bundled_app_abis(request, environment)?;
        primary = bundled.0;
        secondary = bundled.1;
    }
    let primary_instruction_set = primary
        .as_deref()
        .map(|abi| environment.instruction_set(Some(abi)).map(str::to_owned))
        .transpose()?;
    let secondary_instruction_set = secondary
        .as_deref()
        .map(|abi| environment.instruction_set(Some(abi)).map(str::to_owned))
        .transpose()?;
    Ok(PackageAbis {
        primary,
        secondary,
        primary_instruction_set,
        secondary_instruction_set,
    })
}

fn select_for_list(
    apk_paths: &[PathBuf],
    candidates: &[SupportedAbiView<'_>],
    debuggable: bool,
    inspector: &dyn NativeLibraryInspector,
    tolerate_no_match: bool,
) -> Result<Option<String>, PackageAbiError> {
    if candidates.is_empty() {
        return Ok(None);
    }
    let names = candidates.iter().map(|abi| abi.name()).collect::<Vec<_>>();
    let mut best = None;
    let mut saw_no_match = false;
    for apk in apk_paths {
        match inspector
            .find_supported_abi(apk, &names, debuggable)
            .map_err(invalid_apk)?
        {
            SupportedAbiMatch::NoNativeLibraries => {}
            SupportedAbiMatch::NoMatchingAbi => saw_no_match = true,
            SupportedAbiMatch::Match(index) if index < candidates.len() => {
                best = Some(best.map_or(index, |old: usize| old.min(index)));
            }
            SupportedAbiMatch::Match(index) => {
                return Err(invalid_apk(format!(
                    "native helper returned out-of-range ABI index {index}"
                )))
            }
        }
    }
    match best {
        Some(index) => Ok(Some(candidates[index].name().to_owned())),
        None if saw_no_match && !tolerate_no_match => Err(incompatible(
            "APK contains native libraries but none match the selected ABI list",
        )),
        None => Ok(None),
    }
}

fn has_renderscript(
    apk_paths: &[PathBuf],
    inspector: &dyn NativeLibraryInspector,
) -> Result<bool, PackageAbiError> {
    for apk in apk_paths {
        if inspector
            .has_renderscript_bitcode(apk)
            .map_err(invalid_apk)?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn bundled_app_abis(
    request: &PackageAbiRequest,
    environment: &PackageAbiEnvironment,
) -> Result<(Option<String>, Option<String>), PackageAbiError> {
    let supported_32 = environment.supported_by_bitness(AbiBitness::Bit32)?;
    let supported_64 = environment.supported_by_bitness(AbiBitness::Bit64)?;
    let (has_32, has_64) = if is_apk_path(&request.final_code_path) {
        let root = calculate_bundled_apk_root(&request.final_base_apk_path, environment)?;
        let name = derive_code_path_name(&request.final_code_path)?;
        (
            root.join("lib").join(&name).exists(),
            root.join("lib64").join(name).exists(),
        )
    } else {
        let root = request.final_code_path.join("lib");
        let isa_32 = supported_32.first().map(|abi| abi.instruction_set());
        let isa_64 = supported_64.first().map(|abi| abi.instruction_set());
        (
            isa_32.map(|isa| root.join(isa).exists()).unwrap_or(false),
            isa_64.map(|isa| root.join(isa).exists()).unwrap_or(false),
        )
    };
    let first_32 = supported_32.first().map(|abi| abi.name().to_owned());
    let first_64 = supported_64.first().map(|abi| abi.name().to_owned());
    match (has_32, has_64) {
        (true, false) => Ok((first_32, None)),
        (false, true) => Ok((first_64, None)),
        (true, true) => {
            let preferred_64 = environment
                .supported_abis()?
                .first()
                .ok_or_else(|| incompatible("device supported ABI list is empty"))?
                .bitness()
                == AbiBitness::Bit64;
            if preferred_64 {
                Ok((first_64, first_32))
            } else {
                Ok((first_32, first_64))
            }
        }
        (false, false) => Ok((None, None)),
    }
}

fn derive_native_library_paths(
    abis: &PackageAbis,
    code_path: &Path,
    base_apk_path: &Path,
    is_system_app: bool,
    is_updated_system_app: bool,
    environment: &PackageAbiEnvironment,
) -> Result<NativeLibraryPaths, PackageAbiError> {
    let bundled = is_system_app && !is_updated_system_app;
    if is_apk_path(code_path) {
        let root_dir = if bundled {
            let apk_root = calculate_bundled_apk_root(base_apk_path, environment)?;
            let name = derive_code_path_name(code_path)?;
            let _primary_isa = environment.instruction_set(abis.primary())?;
            let primary_64 = match abis.primary() {
                Some(primary) => {
                    environment
                        .abi(primary)?
                        .ok_or_else(|| {
                            incompatible(format!("selected ABI {primary:?} is unsupported"))
                        })?
                        .bitness()
                        == AbiBitness::Bit64
                }
                None => {
                    environment
                        .supported_abis()?
                        .first()
                        .ok_or_else(|| incompatible("device supported ABI list is empty"))?
                        .bitness()
                        == AbiBitness::Bit64
                }
            };
            apk_root
                .join(if primary_64 { "lib64" } else { "lib" })
                .join(name)
        } else {
            environment
                .app_lib32_install_dir
                .join(derive_code_path_name(code_path)?)
        };
        let secondary_dir = if bundled && abis.secondary.is_some() {
            let apk_root = calculate_bundled_apk_root(base_apk_path, environment)?;
            let primary_64 = environment
                .abi(
                    abis.primary
                        .as_deref()
                        .expect("secondary ABI requires primary ABI"),
                )?
                .ok_or_else(|| incompatible("selected primary ABI is unsupported"))
                .map(|abi| abi.bitness == AbiBitness::Bit64)?;
            Some(
                apk_root
                    .join(if primary_64 { "lib" } else { "lib64" })
                    .join(derive_code_path_name(code_path)?),
            )
        } else {
            None
        };
        Ok(NativeLibraryPaths {
            root_dir: root_dir.clone(),
            root_requires_isa: false,
            primary_dir: root_dir,
            secondary_dir,
        })
    } else {
        let root_dir = code_path.join("lib");
        let primary_dir = root_dir.join(environment.instruction_set(abis.primary())?);
        let secondary_dir = abis
            .secondary()
            .map(|abi| {
                environment
                    .instruction_set(Some(abi))
                    .map(|isa| root_dir.join(isa))
            })
            .transpose()?;
        Ok(NativeLibraryPaths {
            root_dir,
            root_requires_isa: true,
            primary_dir,
            secondary_dir,
        })
    }
}

fn selected_destinations<'a>(
    abis: &'a PackageAbis,
    paths: &'a NativeLibraryPaths,
) -> Vec<(&'a str, &'a Path)> {
    let mut selected = Vec::new();
    if let Some(primary) = abis.primary() {
        selected.push((primary, paths.primary_dir()));
    }
    if let (Some(secondary), Some(directory)) = (abis.secondary(), paths.secondary_dir()) {
        selected.push((secondary, directory));
    }
    selected
}

fn calculate_bundled_apk_root(
    base_apk_path: &Path,
    environment: &PackageAbiEnvironment,
) -> Result<PathBuf, PackageAbiError> {
    for root in &environment.partition_roots {
        if root == Path::new("/apex") && base_apk_path.starts_with(root) {
            let mut components = base_apk_path.components();
            let _ = components.next();
            let _ = components.next();
            let module = components
                .next()
                .ok_or_else(|| contract("APEX package path has no module segment"))?;
            return Ok(Path::new("/apex").join(module.as_os_str()));
        }
        if base_apk_path.starts_with(root) {
            return Ok(root.clone());
        }
    }
    let canonical = base_apk_path.canonicalize().map_err(|error| {
        contract(format!(
            "cannot canonicalize unrecognized bundled code path {}: {error}",
            base_apk_path.display()
        ))
    })?;
    canonical
        .components()
        .nth(1)
        .map(|component| Path::new("/").join(component.as_os_str()))
        .ok_or_else(|| contract("unrecognized bundled code path has no root segment"))
}

fn derive_code_path_name(path: &Path) -> Result<String, PackageAbiError> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| contract(format!("code path {} has no UTF-8 name", path.display())))?;
    if !is_apk_path(path) && path.extension().and_then(|value| value.to_str()) != Some("tmp") {
        return Ok(name.to_owned());
    }
    path.file_stem()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| contract(format!("code path {} has no package stem", path.display())))
}

fn normalize_override(value: Option<String>) -> Option<String> {
    value.filter(|value| value != "-")
}

fn is_apk_path(path: &Path) -> bool {
    path.extension().and_then(|value| value.to_str()) == Some("apk")
}

fn require_absolute_normal_path(path: &Path, label: &str) -> Result<(), PackageAbiError> {
    if !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
    {
        return Err(contract(format!(
            "{label} {} is not an absolute normalized path",
            path.display()
        )));
    }
    Ok(())
}

fn require_relative_normal_path(path: &Path, label: &str) -> Result<(), PackageAbiError> {
    if path.is_absolute()
        || path.as_os_str().is_empty()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(contract(format!(
            "{label} {} is not a non-empty normalized relative path",
            path.display()
        )));
    }
    Ok(())
}

fn remove_exact_path(path: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() => {
            fs::remove_dir_all(path)
        }
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    }
}

fn effect_failure(failure: String, rollback: Vec<String>) -> PackageAbiError {
    let mut message = failure;
    if !rollback.is_empty() {
        message.push_str("; rollback failures: ");
        message.push_str(&rollback.join("; "));
    }
    error(PackageAbiErrorKind::NativeLibraryEffect, message)
}

/// One installed shared-UID member's persisted primary ABI fact.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SharedUserPackageAbi {
    /// Installed member package name.
    pub package_name: String,
    /// Persisted PackageSetting primary ABI.
    pub primary_cpu_abi: Option<String>,
    /// Parsed live package primary ABI, when a runtime package object exists.
    pub runtime_primary_cpu_abi: Option<String>,
    /// Code path reported when reconciliation changes the effective ABI.
    pub code_path: PathBuf,
}

/// Exact Package-owned mutations corresponding to `applyAdjustedAbiToSharedUser`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SharedUserAbiReconciliation {
    adjusted_primary_cpu_abi: Option<String>,
    scanned_package_primary_cpu_abi: Option<String>,
    settings_updates: Vec<(String, String)>,
    changed_code_paths: Vec<PathBuf>,
    instruction_set_mismatches: Vec<String>,
}

impl SharedUserAbiReconciliation {
    /// Returns the ABI required by the shared UID after reconciliation.
    pub fn adjusted_primary_cpu_abi(&self) -> Option<&str> {
        self.adjusted_primary_cpu_abi.as_deref()
    }

    /// Returns the ABI assigned to the package currently being scanned.
    pub fn scanned_package_primary_cpu_abi(&self) -> Option<&str> {
        self.scanned_package_primary_cpu_abi.as_deref()
    }

    /// Returns package-name/ABI pairs that must update Package Settings.
    pub fn settings_updates(&self) -> &[(String, String)] {
        &self.settings_updates
    }

    /// Returns code paths whose ABI-derived runtime state changed.
    pub fn changed_code_paths(&self) -> &[PathBuf] {
        &self.changed_code_paths
    }

    /// Returns warn-and-continue instruction-set mismatch diagnostics.
    pub fn instruction_set_mismatches(&self) -> &[String] {
        &self.instruction_set_mismatches
    }
}

/// Reconciles the primary ABI of one shared UID. Mismatches retain API-34's warn-and-continue
/// behavior; packages already carrying a primary ABI are never overwritten.
pub fn reconcile_shared_user_abis(
    members: &[SharedUserPackageAbi],
    scanned_package: Option<(&str, Option<&str>)>,
    environment: &PackageAbiEnvironment,
) -> Result<SharedUserAbiReconciliation, PackageAbiError> {
    let mut required_instruction_set = scanned_package
        .and_then(|(_, abi)| abi)
        .map(|abi| environment.instruction_set(Some(abi)).map(str::to_owned))
        .transpose()?;
    let mut requiring_member: Option<&SharedUserPackageAbi> = None;
    let mut mismatches = Vec::new();
    for member in members {
        if scanned_package.map(|(name, _)| name) == Some(member.package_name.as_str()) {
            continue;
        }
        let Some(abi) = member.primary_cpu_abi.as_deref() else {
            continue;
        };
        let instruction_set = environment.instruction_set(Some(abi))?;
        if let Some(required) = required_instruction_set.as_deref() {
            if required != instruction_set {
                mismatches.push(format!(
                    "{} requires {instruction_set}, existing requirement is {required}",
                    member.package_name
                ));
            }
        } else {
            required_instruction_set = Some(instruction_set.to_owned());
            requiring_member = Some(member);
        }
    }
    let adjusted = match (required_instruction_set, requiring_member, scanned_package) {
        (None, _, _) => None,
        (Some(_), Some(member), _) => member.primary_cpu_abi.clone(),
        (Some(_), None, Some((_, abi))) => abi.map(str::to_owned),
        (Some(_), None, None) => None,
    };
    let mut settings_updates = Vec::new();
    let mut changed_code_paths = Vec::new();
    if let Some(adjusted) = adjusted.as_deref() {
        for member in members {
            if scanned_package.map(|(name, _)| name) == Some(member.package_name.as_str())
                || member.primary_cpu_abi.is_some()
            {
                continue;
            }
            settings_updates.push((member.package_name.clone(), adjusted.to_owned()));
            if member.runtime_primary_cpu_abi.as_deref() != Some(adjusted) {
                changed_code_paths.push(member.code_path.clone());
            }
        }
    }
    Ok(SharedUserAbiReconciliation {
        adjusted_primary_cpu_abi: adjusted.clone(),
        scanned_package_primary_cpu_abi: scanned_package.and(adjusted),
        settings_updates,
        changed_code_paths,
        instruction_set_mismatches: mismatches,
    })
}

extern "C" {
    fn native_package_find_supported_abi(
        apk_path: *const c_char,
        supported_abis: *const *const c_char,
        supported_abi_count: usize,
        debuggable: bool,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
    fn native_package_copy_native_binaries(
        apk_path: *const c_char,
        native_library_directory: *const c_char,
        abi: *const c_char,
        extract_native_libs: bool,
        debuggable: bool,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
    fn native_package_prepare_native_library_directory(
        path: *const c_char,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
    fn native_package_has_renderscript_bitcode(
        apk_path: *const c_char,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
}

fn path_cstring(path: &Path) -> Result<CString, String> {
    let value = path
        .to_str()
        .ok_or_else(|| format!("path is not UTF-8: {}", path.display()))?;
    CString::new(value.as_bytes()).map_err(|_| format!("path contains NUL: {}", path.display()))
}

fn bridge_error(buffer: &[c_char; ERROR_BUFFER_SIZE], fallback: &str) -> String {
    let message = unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_string_lossy();
    if message.is_empty() {
        fallback.to_owned()
    } else {
        message.into_owned()
    }
}

fn cxx_find_supported_abi(
    apk_path: &Path,
    supported_abis: &[&str],
    debuggable: bool,
) -> Result<SupportedAbiMatch, String> {
    let apk_path = path_cstring(apk_path)?;
    let names = supported_abis
        .iter()
        .map(|name| CString::new(*name).map_err(|_| "ABI contains NUL".to_owned()))
        .collect::<Result<Vec<_>, _>>()?;
    let pointers = names.iter().map(|name| name.as_ptr()).collect::<Vec<_>>();
    let mut buffer = [0; ERROR_BUFFER_SIZE];
    let result = unsafe {
        native_package_find_supported_abi(
            apk_path.as_ptr(),
            pointers.as_ptr(),
            pointers.len(),
            debuggable,
            buffer.as_mut_ptr(),
            buffer.len(),
        )
    };
    match result {
        NO_NATIVE_LIBRARIES => Ok(SupportedAbiMatch::NoNativeLibraries),
        INSTALL_FAILED_NO_MATCHING_ABIS => Ok(SupportedAbiMatch::NoMatchingAbi),
        index if index >= 0 => Ok(SupportedAbiMatch::Match(index as usize)),
        _ => Err(bridge_error(&buffer, "native ABI scan failed")),
    }
}

fn cxx_copy_native_binaries(
    apk_path: &Path,
    destination: &Path,
    abi: &str,
    extract_native_libs: bool,
    debuggable: bool,
) -> Result<(), String> {
    let apk_path = path_cstring(apk_path)?;
    let destination = path_cstring(destination)?;
    let abi = CString::new(abi).map_err(|_| "ABI contains NUL".to_owned())?;
    let mut buffer = [0; ERROR_BUFFER_SIZE];
    let result = unsafe {
        native_package_copy_native_binaries(
            apk_path.as_ptr(),
            destination.as_ptr(),
            abi.as_ptr(),
            extract_native_libs,
            debuggable,
            buffer.as_mut_ptr(),
            buffer.len(),
        )
    };
    if result == INSTALL_SUCCEEDED {
        Ok(())
    } else {
        Err(bridge_error(
            &buffer,
            "native-library copy/validation failed",
        ))
    }
}

fn cxx_prepare_directory(path: &Path) -> Result<(), String> {
    let path = path_cstring(path)?;
    let mut buffer = [0; ERROR_BUFFER_SIZE];
    let result = unsafe {
        native_package_prepare_native_library_directory(
            path.as_ptr(),
            buffer.as_mut_ptr(),
            buffer.len(),
        )
    };
    if result == INSTALL_SUCCEEDED {
        Ok(())
    } else {
        Err(bridge_error(
            &buffer,
            "native-library directory setup failed",
        ))
    }
}

fn cxx_has_renderscript_bitcode(apk_path: &Path) -> Result<bool, String> {
    let apk_path = path_cstring(apk_path)?;
    let mut buffer = [0; ERROR_BUFFER_SIZE];
    let result = unsafe {
        native_package_has_renderscript_bitcode(
            apk_path.as_ptr(),
            buffer.as_mut_ptr(),
            buffer.len(),
        )
    };
    match result {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(bridge_error(&buffer, "RenderScript bitcode scan failed")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    #[derive(Default)]
    struct FakeBackend {
        matches: HashMap<(PathBuf, Vec<String>), SupportedAbiMatch>,
        renderscript: BTreeSet<PathBuf>,
        calls: RefCell<Vec<String>>,
        fail_call_containing: Option<String>,
    }

    impl NativeLibraryInspector for FakeBackend {
        fn find_supported_abi(
            &self,
            apk_path: &Path,
            supported_abis: &[&str],
            _debuggable: bool,
        ) -> Result<SupportedAbiMatch, String> {
            Ok(*self
                .matches
                .get(&(
                    apk_path.to_owned(),
                    supported_abis
                        .iter()
                        .map(|value| (*value).to_owned())
                        .collect(),
                ))
                .unwrap_or(&SupportedAbiMatch::NoNativeLibraries))
        }

        fn has_renderscript_bitcode(&self, apk_path: &Path) -> Result<bool, String> {
            Ok(self.renderscript.contains(apk_path))
        }
    }

    impl NativeLibraryEffects for FakeBackend {
        fn prepare_directory(&self, path: &Path) -> Result<(), String> {
            fs::create_dir_all(path).map_err(|error| error.to_string())?;
            self.record(format!("mkdir:{}", path.display()))
        }

        fn copy_native_binaries(
            &self,
            apk_path: &Path,
            destination: &Path,
            abi: &str,
            extract_native_libs: bool,
            _debuggable: bool,
        ) -> Result<(), String> {
            self.record(format!(
                "copy:{}:{}:{abi}:{extract_native_libs}",
                apk_path.display(),
                destination.display()
            ))
        }

        fn configure_incremental_native_binaries(
            &self,
            apk_path: &Path,
            relative_lib_dir: &Path,
            abi: &str,
            extract_native_libs: bool,
        ) -> Result<(), String> {
            self.record(format!(
                "inc:{}:{}:{abi}:{extract_native_libs}",
                apk_path.display(),
                relative_lib_dir.display()
            ))
        }

    }

    impl FakeBackend {
        fn record(&self, call: String) -> Result<(), String> {
            self.calls.borrow_mut().push(call.clone());
            if self
                .fail_call_containing
                .as_deref()
                .map(|needle| call.contains(needle))
                .unwrap_or(false)
            {
                Err(format!("injected failure: {call}"))
            } else {
                Ok(())
            }
        }
    }

    fn environment(root: &Path) -> PackageAbiEnvironment {
        PackageAbiEnvironment::new_for_test(
            vec![
                SupportedAbi::new("x86_64", "x86_64", AbiBitness::Bit64),
                SupportedAbi::new("x86", "x86", AbiBitness::Bit32),
            ],
            root.join("data/app-lib"),
            vec![
                root.join("system"),
                root.join("vendor"),
                root.join("product"),
            ],
        )
        .unwrap()
    }

    #[test]
    fn process_instruction_set_preserves_default_arm64_other_and_bitness() {
        let environment = PackageAbiEnvironment::new_for_test(
            vec![
                SupportedAbi::new("arm64-v8a", "arm64", AbiBitness::Bit64),
                SupportedAbi::new("armeabi-v7a", "arm", AbiBitness::Bit32),
            ],
            "/data/app-lib",
            vec![PathBuf::from("/system")],
        )
        .unwrap();

        let system_default = environment.process_instruction_set(None).unwrap();
        assert_eq!(
            system_default.kind(),
            PackageProcessInstructionSetKind::SystemDefault
        );
        assert_eq!(system_default.instruction_set(), "arm64");
        assert_eq!(system_default.bitness(), AbiBitness::Bit64);

        let arm64 = environment
            .process_instruction_set(Some("arm64-v8a"))
            .unwrap();
        assert_eq!(arm64.kind(), PackageProcessInstructionSetKind::Arm64);
        assert_eq!(arm64.instruction_set(), "arm64");
        assert_eq!(arm64.bitness(), AbiBitness::Bit64);

        let other = environment
            .process_instruction_set(Some("armeabi-v7a"))
            .unwrap();
        assert_eq!(other.kind(), PackageProcessInstructionSetKind::Other);
        assert_eq!(other.instruction_set(), "arm");
        assert_eq!(other.bitness(), AbiBitness::Bit32);
        assert!(environment
            .process_instruction_set(Some("unknown-abi"))
            .is_err());
    }

    fn request(root: &Path) -> PackageAbiRequest {
        PackageAbiRequest {
            package_name: "com.example".to_owned(),
            scan_code_path: root.join("stage"),
            final_code_path: root.join("data/app/com.example/random"),
            final_base_apk_path: root.join("data/app/com.example/random/base.apk"),
            apk_paths: vec![root.join("stage/base.apk")],
            multi_arch: false,
            prefer_32_bit_abi: false,
            extract_native_libs: true,
            debuggable: false,
            is_library: false,
            is_system_app: false,
            is_updated_system_app: false,
            is_incremental: false,
            cpu_abi_override: None,
        }
    }

    fn temp_root(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("native-package-abi-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("stage")).unwrap();
        root
    }

    #[test]
    fn multiarch_prefers_64_then_honors_32_bit_preference() {
        let root = temp_root("multiarch");
        let env = environment(&root);
        let mut backend = FakeBackend::default();
        let apk = root.join("stage/base.apk");
        backend.matches.insert(
            (apk.clone(), vec!["x86".to_owned()]),
            SupportedAbiMatch::Match(0),
        );
        backend.matches.insert(
            (apk, vec!["x86_64".to_owned()]),
            SupportedAbiMatch::Match(0),
        );
        let mut input = request(&root);
        input.multi_arch = true;
        let plan = prepare_package_abi(input.clone(), &env, &backend).unwrap();
        assert_eq!(plan.projection().abis().primary(), Some("x86_64"));
        assert_eq!(plan.projection().abis().secondary(), Some("x86"));
        input.prefer_32_bit_abi = true;
        let plan = prepare_package_abi(input, &env, &backend).unwrap();
        assert_eq!(plan.projection().abis().primary(), Some("x86"));
        assert_eq!(plan.projection().abis().secondary(), Some("x86_64"));
        assert_eq!(
            plan.projection().primary_native_library_path_32(),
            Some(root.join("data/app/com.example/random/lib/x86").as_path())
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn no_extract_still_emits_validation_copy_without_directory_effect() {
        let root = temp_root("direct");
        let env = environment(&root);
        let mut backend = FakeBackend::default();
        backend.matches.insert(
            (
                root.join("stage/base.apk"),
                vec!["x86_64".to_owned(), "x86".to_owned()],
            ),
            SupportedAbiMatch::Match(0),
        );
        let mut input = request(&root);
        input.extract_native_libs = false;
        let plan = prepare_package_abi(input, &env, &backend).unwrap();
        let applied = plan.apply(&backend).unwrap();
        assert_eq!(backend.calls.borrow().len(), 1);
        assert!(backend.calls.borrow()[0].ends_with(":x86_64:false"));
        let _ = applied.commit();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn incremental_uses_relative_finalizable_path_and_rolls_back_prior_configuration() {
        let root = temp_root("incremental");
        let env = environment(&root);
        let mut backend = FakeBackend::default();
        backend.matches.insert(
            (
                root.join("stage/base.apk"),
                vec!["x86_64".to_owned(), "x86".to_owned()],
            ),
            SupportedAbiMatch::Match(0),
        );
        backend.fail_call_containing = Some("split.apk".to_owned());
        let mut input = request(&root);
        input.apk_paths.push(root.join("stage/split.apk"));
        input.is_incremental = true;
        let failure = prepare_package_abi(input, &env, &backend)
            .unwrap()
            .apply(&backend)
            .unwrap_err();
        assert_eq!(failure.kind(), PackageAbiErrorKind::NativeLibraryEffect);
        let calls = backend.calls.borrow();
        assert!(calls[0].contains(":lib/x86_64:x86_64:true"));
        // API-34 IncrementalStorage has no per-ABI rollback endpoint. PackageInstaller's exact
        // stage lifecycle owns cleanup after a failed install.
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn extraction_failure_restores_preexisting_library_directory() {
        let root = temp_root("rollback");
        let env = environment(&root);
        let mut backend = FakeBackend::default();
        backend.matches.insert(
            (
                root.join("stage/base.apk"),
                vec!["x86_64".to_owned(), "x86".to_owned()],
            ),
            SupportedAbiMatch::Match(0),
        );
        backend.fail_call_containing = Some("copy:".to_owned());
        fs::create_dir_all(root.join("stage/lib/x86_64")).unwrap();
        fs::write(root.join("stage/lib/original"), b"old").unwrap();
        let failure = prepare_package_abi(request(&root), &env, &backend)
            .unwrap()
            .apply(&backend)
            .unwrap_err();
        assert_eq!(failure.kind(), PackageAbiErrorKind::NativeLibraryEffect);
        assert_eq!(fs::read(root.join("stage/lib/original")).unwrap(), b"old");
        assert!(!root.join("stage/lib.native-abi-backup").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn shared_user_only_fills_missing_member_abis_and_preserves_mismatch_diagnostic() {
        let root = temp_root("shared-user");
        let env = environment(&root);
        let members = vec![
            SharedUserPackageAbi {
                package_name: "existing64".to_owned(),
                primary_cpu_abi: Some("x86_64".to_owned()),
                runtime_primary_cpu_abi: Some("x86_64".to_owned()),
                code_path: root.join("existing64"),
            },
            SharedUserPackageAbi {
                package_name: "empty".to_owned(),
                primary_cpu_abi: None,
                runtime_primary_cpu_abi: None,
                code_path: root.join("empty"),
            },
        ];
        let result =
            reconcile_shared_user_abis(&members, Some(("incoming", Some("x86"))), &env).unwrap();
        assert_eq!(result.adjusted_primary_cpu_abi(), Some("x86"));
        assert_eq!(
            result.settings_updates(),
            &[("empty".to_owned(), "x86".to_owned())]
        );
        assert_eq!(result.instruction_set_mismatches().len(), 1);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn non_multiarch_no_matching_native_abi_fails_closed() {
        let root = temp_root("no-match");
        let env = environment(&root);
        let mut backend = FakeBackend::default();
        backend.matches.insert(
            (
                root.join("stage/base.apk"),
                vec!["x86_64".to_owned(), "x86".to_owned()],
            ),
            SupportedAbiMatch::NoMatchingAbi,
        );
        let failure = prepare_package_abi(request(&root), &env, &backend).unwrap_err();
        assert_eq!(failure.kind(), PackageAbiErrorKind::IncompatibleAbi);
        let _ = fs::remove_dir_all(root);
    }
}

/// Reuses PackageAbiHelper's original final path projection for generated ApplicationInfo.
/// Settings already owns selected ABIs; this does not re-extract libraries or select an ABI.
pub fn application_native_library_paths(
    setting:&super::settings::PackageSettingRecord,
    manifest:&super::manifest::PackageManifest,
    environment:&PackageAbiEnvironment,
)->Result<NativeLibraryPaths,PackageAbiError>{
    let abis=PackageAbis {
        primary:setting.primary_cpu_abi().map(str::to_owned),
        secondary:setting.secondary_cpu_abi().map(str::to_owned),
        primary_instruction_set:None, secondary_instruction_set:None,
    };
    derive_native_library_paths(&abis,Path::new(setting.code_path()),&manifest.base_apk_path,
        setting.is_system(),setting.is_updated_system_app(),environment)
}
