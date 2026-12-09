// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-local Android 14 Build and VMRuntime facts.
//!
//! Init/property_service remains the owner of the read-only Build properties. This module mirrors
//! `android.os.Build` class initialization by reading them once, preserves Java `Build`'s array
//! and fingerprint derivation semantics, and folds only `VMRuntime`'s fixed ABI-to-instruction-set
//! mapping into the same narrow immutable Native authority.

use once_cell::sync::OnceCell;
use std::fmt;
use std::sync::Arc;

#[cfg(target_os = "android")]
mod owner_abi;
mod vm;
use vm::instruction_set_for_abi;
pub use vm::is_64_bit_instruction_set;

const ABI_LIST_PROPERTY: &str = "ro.product.cpu.abilist";
const ABI_LIST_32_PROPERTY: &str = "ro.product.cpu.abilist32";
const ABI_LIST_64_PROPERTY: &str = "ro.product.cpu.abilist64";
const BUILD_FINGERPRINT_PROPERTY: &str = "ro.build.fingerprint";
const UNKNOWN: &str = "unknown";

static BOOT_RUNTIME_ABI_FACTS: OnceCell<Result<Arc<BootRuntimeAbiFacts>, RuntimeAbiFactsError>> =
    OnceCell::new();

/// Immutable API-34 `Build` facts captured by this process.
#[derive(Debug, Eq, PartialEq)]
pub struct BootRuntimeAbiFacts {
    supported_abis: Box<[String]>,
    supported_32_bit_abis: Box<[String]>,
    supported_64_bit_abis: Box<[String]>,
    build_fingerprint: String,
    is_debuggable: bool,
}

impl BootRuntimeAbiFacts {
    fn from_property_values(
        abilist: &str,
        abilist32: &str,
        abilist64: &str,
        build_fingerprint: &str,
    ) -> Self {
        Self {
            supported_abis: java_build_string_list(abilist),
            supported_32_bit_abis: java_build_string_list(abilist32),
            supported_64_bit_abis: java_build_string_list(abilist64),
            build_fingerprint: build_fingerprint.to_owned(),
            is_debuggable: false,
        }
    }

    /// Returns the process-immutable API-34 `Build.FINGERPRINT` value.
    pub fn build_fingerprint(&self) -> &str {
        &self.build_fingerprint
    }

    /// Original Build.IS_DEBUGGABLE, captured by the same Build initialization.
    pub fn is_debuggable(&self) -> bool {
        self.is_debuggable
    }

    /// Returns `Build.SUPPORTED_ABIS` in exact property order, including duplicates and inner
    /// empty elements representable by Java's default `String.split` behavior.
    pub fn supported_abis(&self) -> Vec<&str> {
        self.supported_abis.iter().map(String::as_str).collect()
    }

    /// Returns `Build.SUPPORTED_32_BIT_ABIS` in exact property order.
    pub fn supported_32_bit_abis(&self) -> Vec<&str> {
        self.supported_32_bit_abis.iter().map(String::as_str).collect()
    }

    /// Returns `Build.SUPPORTED_64_BIT_ABIS` in exact property order.
    pub fn supported_64_bit_abis(&self) -> Vec<&str> {
        self.supported_64_bit_abis.iter().map(String::as_str).collect()
    }

    /// Implements API-34 `VMRuntime.getInstructionSet` for one ABI.
    pub fn instruction_set_for_abi(&self, abi: &str) -> Result<&'static str, RuntimeAbiFactsError> {
        instruction_set_for_abi(abi)
    }

    /// Implements API-34 `VMRuntime.is64BitAbi`, including its unknown-ABI failure.
    pub fn is_64_bit_abi(&self, abi: &str) -> Result<bool, RuntimeAbiFactsError> {
        self.instruction_set_for_abi(abi)
            .map(is_64_bit_instruction_set)
    }
}

/// Error returned when the boot property snapshot cannot be read or an ABI is unsupported.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimeAbiFactsError(String);

impl fmt::Display for RuntimeAbiFactsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for RuntimeAbiFactsError {}

/// Returns the one immutable Build/VMRuntime authority for this process and boot.
///
/// The first result, including a property-read failure, is retained. Callers therefore cannot
/// combine a partially initialized read with a later property state or create a second snapshot.
pub fn boot_runtime_abi_facts() -> Result<Arc<BootRuntimeAbiFacts>, RuntimeAbiFactsError> {
    cached_boot_runtime_abi_facts(&BOOT_RUNTIME_ABI_FACTS, load_boot_runtime_abi_facts)
}

fn cached_boot_runtime_abi_facts(
    cell: &OnceCell<Result<Arc<BootRuntimeAbiFacts>, RuntimeAbiFactsError>>,
    load: impl FnOnce() -> Result<Arc<BootRuntimeAbiFacts>, RuntimeAbiFactsError>,
) -> Result<Arc<BootRuntimeAbiFacts>, RuntimeAbiFactsError> {
    cell.get_or_init(load).clone()
}

fn load_boot_runtime_abi_facts() -> Result<Arc<BootRuntimeAbiFacts>, RuntimeAbiFactsError> {
    let abilist = read_build_property(ABI_LIST_PROPERTY)?;
    let abilist32 = read_build_property(ABI_LIST_32_PROPERTY)?;
    let abilist64 = read_build_property(ABI_LIST_64_PROPERTY)?;
    let build_fingerprint = load_build_fingerprint()?;
    let mut facts = BootRuntimeAbiFacts::from_property_values(
        &abilist,
        &abilist32,
        &abilist64,
        &build_fingerprint,
    );
    #[cfg(target_os = "android")]
    {
        extern "C" { fn native_build_is_debuggable_property() -> bool; }
        // Original SystemProperties.getInt uses mature libbase ParseInt, not bool parsing.
        facts.is_debuggable = unsafe { native_build_is_debuggable_property() };
    }
    #[cfg(not(target_os = "android"))]
    { facts.is_debuggable = false; }
    Ok(Arc::new(facts))
}

fn load_build_fingerprint() -> Result<String, RuntimeAbiFactsError> {
    let fingerprint = read_build_property(BUILD_FINGERPRINT_PROPERTY)?;
    if !fingerprint.is_empty() {
        return Ok(fingerprint);
    }

    let brand = read_build_property_or_unknown("ro.product.brand")?;
    let name = read_build_property_or_unknown("ro.product.name")?;
    let device = read_build_property_or_unknown("ro.product.device")?;
    let release = read_build_property_or_unknown("ro.build.version.release")?;
    let id = read_build_property_or_unknown("ro.build.id")?;
    let incremental = read_build_property_or_unknown("ro.build.version.incremental")?;
    let build_type = read_build_property_or_unknown("ro.build.type")?;
    let tags = read_build_property_or_unknown("ro.build.tags")?;
    Ok(format!(
        "{brand}/{name}/{device}:{release}/{id}/{incremental}:{build_type}/{tags}"
    ))
}

fn read_build_property_or_unknown(name: &str) -> Result<String, RuntimeAbiFactsError> {
    read_build_property(name).map(|value| {
        if value.is_empty() {
            UNKNOWN.to_owned()
        } else {
            value
        }
    })
}

#[cfg(target_os = "android")]
fn read_build_property(name: &str) -> Result<String, RuntimeAbiFactsError> {
    rustutils::system_properties::read(name)
        .map(|value| value.unwrap_or_default())
        .map_err(|error| {
            RuntimeAbiFactsError(format!("reading Android build property {name}: {error}"))
        })
}

#[cfg(not(target_os = "android"))]
fn read_build_property(name: &str) -> Result<String, RuntimeAbiFactsError> {
    Err(RuntimeAbiFactsError(format!(
        "Android build property {name} is unavailable on this host"
    )))
}

fn java_build_string_list(value: &str) -> Box<[String]> {
    if value.is_empty() {
        return Vec::new().into_boxed_slice();
    }
    let mut values = value.split(',').map(str::to_owned).collect::<Vec<_>>();
    while matches!(values.last(), Some(value) if value.is_empty()) {
        values.pop();
    }
    values.into_boxed_slice()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn build_lists_preserve_order_duplicates_and_java_trailing_empty_behavior() {
        let facts = BootRuntimeAbiFacts::from_property_values(
            "x86_64,x86_64,,x86,,",
            "x86,",
            "x86_64,x86_64",
            "fingerprint",
        );
        assert_eq!(facts.supported_abis(), &["x86_64", "x86_64", "", "x86"]);
        assert_eq!(facts.supported_32_bit_abis(), &["x86"]);
        assert_eq!(facts.supported_64_bit_abis(), &["x86_64", "x86_64"]);
        assert_eq!(facts.build_fingerprint(), "fingerprint");
    }

    #[test]
    fn empty_bit_class_property_is_the_empty_build_array() {
        let facts =
            BootRuntimeAbiFacts::from_property_values("arm64-v8a", "", "arm64-v8a", "fingerprint");
        assert!(facts.supported_32_bit_abis().is_empty());
        assert_eq!(facts.supported_64_bit_abis(), &["arm64-v8a"]);
    }

    #[test]
    fn vmruntime_mapping_and_bitness_match_api_34() {
        let facts = BootRuntimeAbiFacts::from_property_values("", "", "", "fingerprint");
        assert_eq!(facts.instruction_set_for_abi("armeabi").unwrap(), "arm");
        assert_eq!(facts.instruction_set_for_abi("armeabi-v7a").unwrap(), "arm");
        assert_eq!(facts.instruction_set_for_abi("x86").unwrap(), "x86");
        assert_eq!(facts.instruction_set_for_abi("x86_64").unwrap(), "x86_64");
        assert_eq!(facts.instruction_set_for_abi("arm64-v8a").unwrap(), "arm64");
        assert_eq!(
            facts.instruction_set_for_abi("arm64-v8a-hwasan").unwrap(),
            "arm64"
        );
        assert_eq!(facts.instruction_set_for_abi("riscv64").unwrap(), "riscv64");
        assert!(!facts.is_64_bit_abi("armeabi-v7a").unwrap());
        assert!(facts.is_64_bit_abi("arm64-v8a").unwrap());
        assert!(facts.instruction_set_for_abi("unknown").is_err());
    }

    #[test]
    fn process_cache_returns_one_arc_and_runs_the_loader_once() {
        let cell = OnceCell::new();
        let loads = AtomicUsize::new(0);
        let first = cached_boot_runtime_abi_facts(&cell, || {
            loads.fetch_add(1, Ordering::Relaxed);
            Ok(Arc::new(BootRuntimeAbiFacts::from_property_values(
                "x86_64,x86",
                "x86",
                "x86_64",
                "fingerprint",
            )))
        })
        .unwrap();
        let second = cached_boot_runtime_abi_facts(&cell, || {
            loads.fetch_add(1, Ordering::Relaxed);
            Err(RuntimeAbiFactsError("loader ran twice".to_owned()))
        })
        .unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(loads.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn process_cache_retains_the_first_property_read_failure() {
        let cell = OnceCell::new();
        let first = cached_boot_runtime_abi_facts(&cell, || {
            Err(RuntimeAbiFactsError("property read failed".to_owned()))
        });
        let second = cached_boot_runtime_abi_facts(&cell, || {
            Ok(Arc::new(BootRuntimeAbiFacts::from_property_values(
                "x86_64",
                "",
                "x86_64",
                "fingerprint",
            )))
        });
        assert_eq!(first, second);
        assert_eq!(
            first.unwrap_err(),
            RuntimeAbiFactsError("property read failed".to_owned())
        );
    }
}
