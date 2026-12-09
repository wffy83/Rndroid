// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Build.java
// Copyright (C) 2007 The Android Open Source Project

//! frameworks/base/core/java/android/os/Build.java, with nested VERSION in the same
//! Framework product's Build owner. No VM metadata or class-init protocol.

#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;

#[cfg(not(native_framework_libcore))]
extern crate self as native_build_time_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_activity_thread_package_manager;
#[cfg(not(native_framework_libcore))]
extern crate native_array_set;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_system_properties_values_owner;

use native_handler_runtime::CallbackFailure;
use crate::native_system_properties_values_owner::SystemProperties as Properties;
use native_utf16::EncodeUtf16;
use once_cell::sync::OnceCell;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex},
};

/// Original Android Build version value or operation.
pub mod version;
mod vintf_common;
/// Original Android Build vintf_object value or operation.
pub mod vintf_object;
/// Original Android Build vintf_runtime_info value or operation.
pub mod vintf_runtime_info;
pub use version::version_codes;
/// Original Android Build UNKNOWN value or operation.
pub const UNKNOWN: &str = "unknown";
/// Original Android Build PERMISSIONS_REVIEW_REQUIRED value or operation.
pub const PERMISSIONS_REVIEW_REQUIRED: bool = true;
type Result<T> = std::result::Result<T, CallbackFailure>;
/// An original final array reference with mutable elements and fixed length. Clones alias
/// the same array; each access guard is short and is never held through an owner call.
pub type StringArray = Arc<Mutex<Box<[Vec<u16>]>>>;
/// Original Build static fields in source initialization order.
///
/// Holding table: every text field below / UTF-16 member / immutable property value /
/// process snapshot end. product/device/manufacturer/brand/model_for_attestation / members /
/// original vendor fallback results / snapshot end. supported_*_abis / member array references /
/// original mutable fixed arrays, independently borrowed via Arc / last array holder ends.
/// cpu_abi/cpu_abi2 / immutable members / elements captured at static initialization /
/// snapshot end; array replacement never changes these captured strings. No callbacks,
/// registrations, FD, Java object identity or GC lifetime exists in Build.
/// id / member / original immutable UTF-16 property value / process snapshot end.
/// display / member / original immutable UTF-16 property value / process snapshot end.
/// product / member / original immutable UTF-16 property value / process snapshot end.
/// device / member / original immutable UTF-16 property value / process snapshot end.
/// board / member / original immutable UTF-16 property value / process snapshot end.
/// manufacturer / member / original immutable UTF-16 property value / process snapshot end.
/// brand / member / original immutable UTF-16 property value / process snapshot end.
/// model / member / original immutable UTF-16 property value / process snapshot end.
/// soc_manufacturer / member / original immutable UTF-16 property value / process snapshot end.
/// soc_model / member / original immutable UTF-16 property value / process snapshot end.
/// bootloader / member / original immutable UTF-16 property value / process snapshot end.
/// hardware / member / original immutable UTF-16 property value / process snapshot end.
/// sku / member / original immutable UTF-16 property value / process snapshot end.
/// odm_sku / member / original immutable UTF-16 property value / process snapshot end.
/// serial / member / original immutable UTF-16 property value / process snapshot end.
/// build_type / member / original immutable UTF-16 property value / process snapshot end.
/// tags / member / original immutable UTF-16 property value / process snapshot end.
/// user / member / original immutable UTF-16 property value / process snapshot end.
/// host / member / original immutable UTF-16 property value / process snapshot end.
/// product_for_attestation / member / original immutable UTF-16 property value / process snapshot end.
/// device_for_attestation / member / original immutable UTF-16 property value / process snapshot end.
/// manufacturer_for_attestation / member / original immutable UTF-16 property value / process snapshot end.
/// brand_for_attestation / member / original immutable UTF-16 property value / process snapshot end.
/// model_for_attestation / member / original immutable UTF-16 property value / process snapshot end.
/// radio / member / original immutable UTF-16 property value / process snapshot end.
/// supported_abis / member reference and independent Arc loans / original mutable fixed array / last array holder end.
/// supported_32_bit_abis / member reference and independent Arc loans / original mutable fixed array / last array holder end.
/// supported_64_bit_abis / member reference and independent Arc loans / original mutable fixed array / last array holder end.
/// cpu_abi / member / original immutable UTF-16 property value / process snapshot end.
/// cpu_abi2 / member / original immutable UTF-16 property value / process snapshot end.
/// fingerprint / member / original immutable UTF-16 property value / process snapshot end.
pub struct Snapshot {
    /// Original Android Build id value or operation.
    pub id: Vec<u16>,
    /// Original Android Build display value or operation.
    pub display: Vec<u16>,
    /// Original Android Build product value or operation.
    pub product: Vec<u16>,
    /// Original Android Build device value or operation.
    pub device: Vec<u16>,
    /// Original Android Build board value or operation.
    pub board: Vec<u16>,
    /// Original Android Build manufacturer value or operation.
    pub manufacturer: Vec<u16>,
    /// Original Android Build brand value or operation.
    pub brand: Vec<u16>,
    /// Original Android Build el value or operation.
    pub model: Vec<u16>,
    /// Original Android Build soc_manufacturer value or operation.
    pub soc_manufacturer: Vec<u16>,
    /// Original Android Build soc_model value or operation.
    pub soc_model: Vec<u16>,
    /// Original Android Build bootloader value or operation.
    pub bootloader: Vec<u16>,
    /// Original Android Build hardware value or operation.
    pub hardware: Vec<u16>,
    /// Original Android Build sku value or operation.
    pub sku: Vec<u16>,
    /// Original Android Build odm_sku value or operation.
    pub odm_sku: Vec<u16>,
    /// Original Android Build serial value or operation.
    pub serial: Vec<u16>,
    /// Original Android Build build_type value or operation.
    pub build_type: Vec<u16>,
    /// Original Android Build tags value or operation.
    pub tags: Vec<u16>,
    /// Original Android Build user value or operation.
    pub user: Vec<u16>,
    /// Original Android Build host value or operation.
    pub host: Vec<u16>,
    /// Original Android Build product_for_attestation value or operation.
    pub product_for_attestation: Vec<u16>,
    /// Original Android Build device_for_attestation value or operation.
    pub device_for_attestation: Vec<u16>,
    /// Original Android Build manufacturer_for_attestation value or operation.
    pub manufacturer_for_attestation: Vec<u16>,
    /// Original Android Build brand_for_attestation value or operation.
    pub brand_for_attestation: Vec<u16>,
    /// Original Android Build el_for_attestation value or operation.
    pub model_for_attestation: Vec<u16>,
    /// Original Android Build radio value or operation.
    pub radio: Vec<u16>,
    /// Original Android Build supported_abis value or operation.
    pub supported_abis: StringArray,
    /// Original Android Build supported_32_bit_abis value or operation.
    pub supported_32_bit_abis: StringArray,
    /// Original Android Build supported_64_bit_abis value or operation.
    pub supported_64_bit_abis: StringArray,
    /// Original Android Build cpu_abi value or operation.
    pub cpu_abi: Vec<u16>,
    /// Original Android Build cpu_abi2 value or operation.
    pub cpu_abi2: Vec<u16>,
    /// Original Android Build fingerprint value or operation.
    pub fingerprint: Vec<u16>,
    /// Original Android Build time value or operation.
    pub time: i64,
    /// Original Android Build hw_timeout_multiplier value or operation.
    pub hw_timeout_multiplier: i32,
    /// Original Android Build is_emulator value or operation.
    pub is_emulator: bool,
    /// Original Android Build is_treble_enabled value or operation.
    pub is_treble_enabled: bool,
    /// Original Android Build is_debuggable value or operation.
    pub is_debuggable: bool,
    /// Original Android Build is_eng value or operation.
    pub is_eng: bool,
    /// Original Android Build is_userdebug value or operation.
    pub is_userdebug: bool,
    /// Original Android Build is_user value or operation.
    pub is_user: bool,
    /// Original Android Build is_arc value or operation.
    pub is_arc: bool,
}
static FIELDS: OnceCell<Snapshot> = OnceCell::new();
fn get(name: &str) -> Result<Vec<u16>> {
    Properties::get(Some(&name.to_utf16_vec()))
}
fn string(name: &str) -> Result<Vec<u16>> {
    Properties::get_with_default(Some(&name.to_utf16_vec()), Some(&UNKNOWN.to_utf16_vec()))
}
fn integer(name: &str, fallback: i32) -> Result<i32> {
    Properties::get_int(Some(&name.to_utf16_vec()), fallback)
}
fn boolean(name: &str) -> Result<bool> {
    Properties::get_boolean(Some(&name.to_utf16_vec()), false)
}
fn text_is(value: &[u16], text: &str) -> bool {
    value.iter().copied().eq(text.encode_utf16())
}
fn vendor_device_id(property: &str) -> Result<Vec<u16>> {
    let attest = string(&format!("ro.product.{property}_for_attestation"))?;
    // This intentionally matches API 34's surprising conditional: a present attestation
    // property returns UNKNOWN; only UNKNOWN selects ro.product.vendor.<property>.
    if text_is(&attest, UNKNOWN) {
        string(&format!("ro.product.vendor.{property}"))
    } else {
        Ok(UNKNOWN.to_utf16_vec())
    }
}
fn string_list(name: &str) -> Result<Vec<Vec<u16>>> {
    let value = get(name)?;
    if value.is_empty() {
        return Ok(Vec::new());
    }
    let mut parts: Vec<Vec<u16>> = value.split(|v| *v == 44).map(<[u16]>::to_vec).collect();
    while parts.last().is_some_and(Vec::is_empty) {
        parts.pop();
    }
    Ok(parts)
}
fn array(value: Vec<Vec<u16>>) -> StringArray {
    Arc::new(Mutex::new(value.into_boxed_slice()))
}
fn long(name: &str) -> Result<i64> {
    Ok(native_decimal_parse::i64_from_utf16(&get(name)?).unwrap_or(-1))
}
/// Generated TelephonyProperties StringList parser: backslash escapes the next UTF-16
/// unit, including comma/backslash, empty elements are null then join as empty strings.
/// getRadioVersion is dynamic; RADIO alone is captured during fields initialization.
fn read_radio_version() -> Result<Option<Vec<u16>>> {
    let value = get("gsm.version.baseband")?;
    let mut out = Vec::new();
    let mut i = 0;
    while i < value.len() {
        if value[i] == 92 {
            i += 1;
        }
        if i == value.len() {
            break;
        }
        out.push(value[i]);
        i += 1;
    }
    Ok((!out.is_empty()).then_some(out))
}
/// Original dynamic radio getter, after successful admission of Build's static fields.
pub fn get_radio_version() -> Result<Option<Vec<u16>>> {
    fields()?;
    read_radio_version()
}
fn derive_fingerprint() -> Result<Vec<u16>> {
    let mut value = get("ro.build.fingerprint")?;
    if !value.is_empty() {
        return Ok(value);
    }
    for (name, separator) in [
        ("ro.product.brand", Some(47)),
        ("ro.product.name", Some(47)),
        ("ro.product.device", Some(58)),
        ("ro.build.version.release", Some(47)),
        ("ro.build.id", Some(47)),
        ("ro.build.version.incremental", Some(58)),
        ("ro.build.type", Some(47)),
        ("ro.build.tags", None),
    ] {
        value.extend(string(name)?);
        if let Some(separator) = separator {
            value.push(separator);
        }
    }
    Ok(value)
}
/// First successful access publishes the complete source-ordered snapshot. Failed
/// construction is returned unchanged and publishes no partial state or cached failure.
pub fn fields() -> Result<&'static Snapshot> {
    FIELDS.get_or_try_init(|| {
        let id = string("ro.build.id")?;
        let display = string("ro.build.display.id")?;
        let product = string("ro.product.name")?;
        let product_for_attestation = vendor_device_id("name")?;
        let device = string("ro.product.device")?;
        let device_for_attestation = vendor_device_id("device")?;
        let board = string("ro.product.board")?;
        let manufacturer = string("ro.product.manufacturer")?;
        let manufacturer_for_attestation = vendor_device_id("manufacturer")?;
        let brand = string("ro.product.brand")?;
        let brand_for_attestation = vendor_device_id("brand")?;
        let model = string("ro.product.model")?;
        let model_for_attestation = vendor_device_id("model")?;
        let soc_manufacturer = string("ro.soc.manufacturer")?;
        let soc_model = string("ro.soc.model")?;
        let bootloader = string("ro.bootloader")?;
        let radio = read_radio_version()?.unwrap_or_else(|| UNKNOWN.to_utf16_vec());
        let hardware = string("ro.hardware")?;
        let sku = string("ro.boot.hardware.sku")?;
        let odm_sku = string("ro.boot.product.hardware.sku")?;
        let is_emulator = text_is(&string("ro.boot.qemu")?, "1");
        let serial = string("no.such.thing")?;
        let supported_abis = array(string_list("ro.product.cpu.abilist")?);
        let supported_32_bit_abis = array(string_list("ro.product.cpu.abilist32")?);
        let supported_64_bit_abis = array(string_list("ro.product.cpu.abilist64")?);
        let (cpu_abi, cpu_abi2) = {
            let abis = if cfg!(target_pointer_width = "64") {
                &supported_64_bit_abis
            } else {
                &supported_32_bit_abis
            };
            let abis = abis
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let first = abis
                .first()
                .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(0))?;
            (first.clone(), abis.get(1).cloned().unwrap_or_default())
        };
        let build_type = string("ro.build.type")?;
        let tags = string("ro.build.tags")?;
        let fingerprint = derive_fingerprint()?;
        let hw_timeout_multiplier = integer("ro.hw_timeout_multiplier", 1)?;
        let is_treble_enabled = boolean("ro.treble.enabled")?;
        let time = long("ro.build.date.utc")?.wrapping_mul(1000);
        let user = string("ro.build.user")?;
        let host = string("ro.build.host")?;
        let is_debuggable = integer("ro.debuggable", 0)? == 1;
        let is_eng = text_is(&build_type, "eng");
        let is_userdebug = text_is(&build_type, "userdebug");
        let is_user = text_is(&build_type, "user");
        let is_arc = boolean("ro.boot.container")?;
        Ok(Snapshot {
            id,
            display,
            product,
            product_for_attestation,
            device,
            device_for_attestation,
            board,
            manufacturer,
            manufacturer_for_attestation,
            brand,
            brand_for_attestation,
            model,
            model_for_attestation,
            soc_manufacturer,
            soc_model,
            bootloader,
            radio,
            hardware,
            sku,
            odm_sku,
            is_emulator,
            serial,
            supported_abis,
            supported_32_bit_abis,
            supported_64_bit_abis,
            cpu_abi,
            cpu_abi2,
            build_type,
            tags,
            fingerprint,
            hw_timeout_multiplier,
            is_treble_enabled,
            time,
            user,
            host,
            is_debuggable,
            is_eng,
            is_userdebug,
            is_user,
            is_arc,
        })
    })
}
/// Original implicit public constructor, with the same successful static field admission.
pub struct Build(());
impl Build {
    /// Original Android Build new value or operation.
    pub fn new() -> Result<Self> {
        fields()?;
        Ok(Self(()))
    }
}
/// ABI classification is an Android process/ABI responsibility. No VMRuntime, reflection
/// or Java class state is retained; the accepted ABI table is the original VMRuntime table.
pub fn is_64_bit_abi(abi: Option<&[u16]>) -> Result<bool> {
    fields()?;
    let text = abi.map(String::from_utf16_lossy);
    match text.as_deref() {
        Some("armeabi" | "armeabi-v7a" | "x86") => Ok(false),
        Some("x86_64" | "arm64-v8a" | "arm64-v8a-hwasan" | "riscv64") => Ok(true),
        _ => {
            let mut message = "Unsupported ABI: ".to_utf16_vec();
            message.extend_from_slice(abi.unwrap_or(&[110, 117, 108, 108]));
            Err(native_throwable_sdk::illegal_argument_message(Some(
                &message,
            )))
        }
    }
}
/// Original Android Build fingerprint value or operation.
pub fn fingerprint() -> Result<Vec<u16>> {
    Ok(fields()?.fingerprint.clone())
}
/// Original Android Build is_debuggable value or operation.
pub fn is_debuggable() -> Result<bool> {
    Ok(fields()?.is_debuggable)
}
/// Original Android Build is_eng_or_userdebug value or operation.
pub fn is_eng_or_userdebug() -> Result<bool> {
    let f = fields()?;
    Ok(f.is_eng || f.is_userdebug)
}
/// Original Android Build device_initial_sdk_int value or operation.
pub fn device_initial_sdk_int() -> Result<i32> {
    version::device_initial_sdk_int()
}
/// The read remains dynamic. Only IllegalArgumentException from the setter is caught;
/// runtime/security/OOM and logging failures propagate at their original positions.
pub fn ensure_fingerprint_property() -> Result<()> {
    let f = fields()?;
    if get("ro.build.fingerprint")?.is_empty() {
        if let Err(error) = Properties::set(
            Some(&"ro.build.fingerprint".to_utf16_vec()),
            Some(&f.fingerprint),
        ) {
            if !native_throwable_sdk::has_catch_membership(
                &error,
                native_throwable_sdk::CatchMembership::IllegalArgument,
            ) {
                return Err(error);
            }
            unsafe {
                crate::native_log_output::slog_with_exception(
                    6,
                    Some(&"Build".to_utf16_vec()),
                    Some(Some(&"Failed to set fingerprint property".to_utf16_vec())),
                    native_throwable_sdk::borrowed_readout(&error),
                )?;
            }
        }
    }
    Ok(())
}
fn error_log(text: &[u16]) -> Result<()> {
    crate::native_log_output::error_nullable(
        crate::native_log_output::SYSTEM,
        Some(&"Build".to_utf16_vec()),
        Some(text),
    )?;
    Ok(())
}
/// Original Android Build is_build_consistent value or operation.
pub fn is_build_consistent() -> Result<bool> {
    let f = fields()?;
    if f.is_eng {
        return Ok(true);
    }
    if f.is_treble_enabled {
        let result = vintf_object::VintfObject::verify_without_avb();
        if result != 0 {
            error_log(&format!("Vendor interface is incompatible, error={result}").to_utf16_vec())?;
        }
        return Ok(result == 0);
    }
    let system = get("ro.system.build.fingerprint")?;
    let vendor = get("ro.vendor.build.fingerprint")?;
    // These reads precede validation in the original, even though the additional checks
    // are commented out. Preserve their actual errors and source order.
    let _bootimage = get("ro.bootimage.build.fingerprint")?;
    let _required_bootloader = get("ro.build.expect.bootloader")?;
    let _current_bootloader = get("ro.bootloader")?;
    let _required_radio = get("ro.build.expect.baseband")?;
    let _current_radio = get_radio_version()?;
    if system.is_empty() {
        error_log(&"Required ro.system.build.fingerprint is empty!".to_utf16_vec())?;
        return Ok(false);
    }
    if !vendor.is_empty() && system != vendor {
        let mut message = "Mismatched fingerprints; system reported ".to_utf16_vec();
        message.extend(system);
        message.extend(" but vendor reported ".encode_utf16());
        message.extend(vendor);
        error_log(&message)?;
        return Ok(false);
    }
    Ok(true)
}
/// Original immutable Partition value. name/fingerprint / UTF-16 members / original
/// partition identity and build value / last returned value end. No resource or callback.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Partition {
    name: Vec<u16>,
    fingerprint: Vec<u16>,
    time_ms: i64,
}
impl Partition {
    /// Original Android Build PARTITION_NAME_SYSTEM value or operation.
    pub const PARTITION_NAME_SYSTEM: &'static str = "system";
    /// Original Android Build PARTITION_NAME_BOOTIMAGE value or operation.
    pub const PARTITION_NAME_BOOTIMAGE: &'static str = "bootimage";
    /// Original Android Build PARTITION_NAME_ODM value or operation.
    pub const PARTITION_NAME_ODM: &'static str = "odm";
    /// Original Android Build PARTITION_NAME_OEM value or operation.
    pub const PARTITION_NAME_OEM: &'static str = "oem";
    /// Original Android Build PARTITION_NAME_PRODUCT value or operation.
    pub const PARTITION_NAME_PRODUCT: &'static str = "product";
    /// Original Android Build PARTITION_NAME_SYSTEM_EXT value or operation.
    pub const PARTITION_NAME_SYSTEM_EXT: &'static str = "system_ext";
    /// Original Android Build PARTITION_NAME_VENDOR value or operation.
    pub const PARTITION_NAME_VENDOR: &'static str = "vendor";
    /// Original Android Build name value or operation.
    pub fn name(&self) -> &[u16] {
        &self.name
    }
    /// Original Android Build fingerprint value or operation.
    pub fn fingerprint(&self) -> &[u16] {
        &self.fingerprint
    }
    /// Original Android Build build_time_millis value or operation.
    pub fn build_time_millis(&self) -> i64 {
        self.time_ms
    }
    /// Original equals(null) is false; the Native type boundary handles non-Partition values.
    pub fn equals(&self, other: Option<&Self>) -> bool {
        other == Some(self)
    }
    /// Original Android Build hash_code value or operation.
    pub fn hash_code(&self) -> i32 {
        let hash = |text: &[u16]| {
            text.iter()
                .fold(0i32, |h, v| h.wrapping_mul(31).wrapping_add(i32::from(*v)))
        };
        [
            hash(&self.name),
            hash(&self.fingerprint),
            (self.time_ms ^ ((self.time_ms as u64 >> 32) as i64)) as i32,
        ]
        .into_iter()
        .fold(1i32, |h, v| h.wrapping_mul(31).wrapping_add(v))
    }
}
/// Original Android Build get_fingerprinted_partitions value or operation.
pub fn get_fingerprinted_partitions() -> Result<Vec<Partition>> {
    fields()?;
    let mut partitions = Vec::new();
    for name in [
        "bootimage",
        "odm",
        "product",
        "system_ext",
        "system",
        "vendor",
    ] {
        let fingerprint = get(&format!("ro.{name}.build.fingerprint"))?;
        if fingerprint.is_empty() {
            continue;
        }
        let time_ms = long(&format!("ro.{name}.build.date.utc"))?.wrapping_mul(1000);
        partitions.push(Partition {
            name: name.to_utf16_vec(),
            fingerprint,
            time_ms,
        });
    }
    Ok(partitions)
}

fn property_failure_code(cause: &CallbackFailure) -> i32 {
    if native_throwable_sdk::has_catch_membership(
        cause,
        native_throwable_sdk::CatchMembership::IllegalArgument,
    ) {
        1
    } else if native_throwable_sdk::borrowed_readout(cause)
        .is_some_and(|r| r.operations.runtime_exception)
    {
        2
    } else {
        3
    }
}

/// Direct Rust reads of the original Build snapshot for platform products.
pub mod platform {
    /// The original failure classification and diagnostic returned to platform callers.
    #[derive(Clone, Debug, Eq, PartialEq)]
    pub struct Error {
        /// Build property failure category.
        pub code: i32,
        /// The original property diagnostic.
        pub message: String,
    }
    impl std::fmt::Display for Error {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.message)
        }
    }
    impl std::error::Error for Error {}
    impl From<native_handler_runtime::CallbackFailure> for Error {
        fn from(cause: native_handler_runtime::CallbackFailure) -> Self {
            Self { code: super::property_failure_code(&cause), message: cause.to_string() }
        }
    }

    /// The original immutable Build.TYPE field.
    pub fn build_type() -> Result<String, Error> {
        Ok(String::from_utf16_lossy(&super::fields()?.build_type))
    }
    /// The original signed Build.HW_TIMEOUT_MULTIPLIER.
    pub fn hw_timeout_multiplier() -> Result<i32, Error> { Ok(super::fields()?.hw_timeout_multiplier) }
    /// The original Build.ID used by platform serialization and reporting.
    pub fn id() -> Result<String, Error> { Ok(String::from_utf16_lossy(&super::fields()?.id)) }
    /// Runs the same Build consistency check in the owning implementation.
    pub fn is_build_consistent() -> Result<bool, Error> { Ok(super::is_build_consistent()?) }
    /// The debug capability from the original process Build snapshot.
    pub fn is_debuggable() -> Result<bool, Error> { Ok(super::is_debuggable()?) }
    /// The emulator flag from the original process Build snapshot.
    pub fn is_emulator() -> Result<bool, Error> { Ok(super::fields()?.is_emulator) }
    /// The user-build flag derived by the original Build snapshot.
    pub fn is_user() -> Result<bool, Error> { Ok(super::fields()?.is_user) }
    /// Build.TIME in milliseconds from the original Build snapshot.
    pub fn time() -> Result<i64, Error> { Ok(super::fields()?.time) }
}

// Existing SDK exports keep their UTF-8/error-code contract for APP clients.
unsafe fn report(
    cause: &CallbackFailure,
    context: *mut c_void,
    error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
) -> bool {
    let code = property_failure_code(cause);
    let message = cause.to_string();
    error(context, code, message.as_ptr(), message.len());
    false
}
// API: F:android.os.Build#HARDWARE
#[no_mangle]
/// Original Android Build native_build_hardware_read value or operation.
pub unsafe extern "C" fn native_build_hardware_read(
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
) -> bool {
    match fields() {
        Ok(value) => {
            let text = String::from_utf16_lossy(&value.hardware);
            receive(context, text.as_ptr(), text.len());
            true
        }
        Err(cause) => report(&cause, context, error),
    }
}
// API: F:android.os.Build#BRAND
#[no_mangle]
/// Original Android Build native_build_brand_read value or operation.
pub unsafe extern "C" fn native_build_brand_read(
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
) -> bool {
    match fields() {
        Ok(value) => {
            let text = String::from_utf16_lossy(&value.brand);
            receive(context, text.as_ptr(), text.len());
            true
        }
        Err(cause) => report(&cause, context, error),
    }
}
// API: F:android.os.Build#MANUFACTURER
#[no_mangle]
/// Original Android Build native_build_manufacturer_read value or operation.
pub unsafe extern "C" fn native_build_manufacturer_read(
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
) -> bool {
    match fields() {
        Ok(value) => {
            let text = String::from_utf16_lossy(&value.manufacturer);
            receive(context, text.as_ptr(), text.len());
            true
        }
        Err(cause) => report(&cause, context, error),
    }
}
// API: F:android.os.Build#TYPE
#[no_mangle]
/// Original Android Build native_build_type_read value or operation.
pub unsafe extern "C" fn native_build_type_read(
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
) -> bool {
    match fields() {
        Ok(value) => {
            let text = String::from_utf16_lossy(&value.build_type);
            receive(context, text.as_ptr(), text.len());
            true
        }
        Err(cause) => report(&cause, context, error),
    }
}
// API: F:android.os.Build#MODEL
#[no_mangle]
/// Original Android Build native_build_model_read value or operation.
pub unsafe extern "C" fn native_build_model_read(
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
) -> bool {
    match fields() {
        Ok(value) => {
            let text = String::from_utf16_lossy(&value.model);
            receive(context, text.as_ptr(), text.len());
            true
        }
        Err(cause) => report(&cause, context, error),
    }
}
// API: F:android.os.Build#ID
#[no_mangle]
/// Original Android Build native_build_id_read value or operation.
pub unsafe extern "C" fn native_build_id_read(
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
) -> bool {
    match fields() {
        Ok(value) => {
            let text = String::from_utf16_lossy(&value.id);
            receive(context, text.as_ptr(), text.len());
            true
        }
        Err(cause) => report(&cause, context, error),
    }
}
#[no_mangle]
/// Original Android Build native_build_hw_timeout_multiplier_read value or operation.
pub unsafe extern "C" fn native_build_hw_timeout_multiplier_read(
    value: *mut i32,
    context: *mut c_void,
    error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
) -> bool {
    match fields().map(|f| f.hw_timeout_multiplier) {
        Ok(result) => {
            value.write(result);
            true
        }
        Err(cause) => report(&cause, context, error),
    }
}
#[no_mangle]
/// Original Android Build native_build_is_emulator_read value or operation.
pub unsafe extern "C" fn native_build_is_emulator_read(
    value: *mut bool,
    context: *mut c_void,
    error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
) -> bool {
    match fields().map(|f| f.is_emulator) {
        Ok(result) => {
            value.write(result);
            true
        }
        Err(cause) => report(&cause, context, error),
    }
}
#[no_mangle]
/// Original Android Build native_build_is_user_read value or operation.
pub unsafe extern "C" fn native_build_is_user_read(
    value: *mut bool,
    context: *mut c_void,
    error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
) -> bool {
    match fields().map(|f| f.is_user) {
        Ok(result) => {
            value.write(result);
            true
        }
        Err(cause) => report(&cause, context, error),
    }
}
// API: M:android.os.Build#isDebuggable()
#[no_mangle]
/// Original Android Build native_build_is_debuggable_read value or operation.
pub unsafe extern "C" fn native_build_is_debuggable_read(
    value: *mut bool,
    context: *mut c_void,
    error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
) -> bool {
    match is_debuggable() {
        Ok(result) => {
            value.write(result);
            true
        }
        Err(cause) => report(&cause, context, error),
    }
}
#[no_mangle]
/// Original Android Build native_build_is_consistent_read value or operation.
pub unsafe extern "C" fn native_build_is_consistent_read(
    value: *mut bool,
    context: *mut c_void,
    error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
) -> bool {
    match is_build_consistent() {
        Ok(result) => {
            value.write(result);
            true
        }
        Err(cause) => report(&cause, context, error),
    }
}
// API: F:android.os.Build#TIME
#[no_mangle]
/// Original Android Build native_build_time_read value or operation.
pub unsafe extern "C" fn native_build_time_read(
    value: *mut i64,
    context: *mut c_void,
    error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
) -> bool {
    match fields().map(|f| f.time) {
        Ok(result) => {
            value.write(result);
            true
        }
        Err(cause) => report(&cause, context, error),
    }
}

/// Original getSerial client: lookup/asInterface precede currentApplication. Keep the
/// actual Binder and Application lease through the call; no serial or package cache.
/// The policy service's getSerialForPackage permission implementation is an explicitly
/// external P1 dependency, so this file remains a partial unit until that owner closes it.
pub fn get_serial() -> Result<Vec<u16>> {
    fields()?;
    use binder::FromIBinder;
    use native_device_identifiers_policy_aidl::aidl::android::os::IDeviceIdentifiersPolicyService::IDeviceIdentifiersPolicyService;
    let service =
        native_framework_service_manager::get_service_original("device_identifiers")?;
    // asInterface(null) returns null; the original evaluates currentApplication and
    // getPackageName before dereferencing that nullable service receiver.
    let service: Option<binder::Strong<dyn IDeviceIdentifiersPolicyService>> = service
        .map(FromIBinder::try_from)
        .transpose()
        .map_err(|status| {
            native_binder_failure_sdk::status_to_callback_failure(binder::Status::from(status))
        })?;
    let application = crate::native_activity_thread_package_manager::current_application_lease();
    let package = application.as_ref().map(|a| a.package_name()).transpose()?;
    let service = service.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let package = package.as_deref().map(String::from_utf16_lossy);
    service
        .getSerialForPackage(package.as_deref(), None)
        .map(|s| s.to_utf16_vec())
        .map_err(|error| {
            let error = if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else {
                error
            };
            native_binder_failure_sdk::status_to_callback_failure(error)
        })
}
