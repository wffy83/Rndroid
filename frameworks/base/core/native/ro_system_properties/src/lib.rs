// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/RoSystemProperties.java
//   Copyright (C) 2016 The Android Open Source Project

//! Complete com.android.internal.os.RoSystemProperties.java.
//! Every access initializes all fields in source order through one shared cell. VM class
//! initialization wrappers are absent; failed construction publishes no partial snapshot.
//! Crypto/Hdmi generated sysprop parsing stays distinct from SystemProperties.getBoolean.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_ro_system_properties;
#[cfg(not(native_framework_libcore))]
extern crate native_system_properties_values_owner;

use native_handler_runtime::CallbackFailure;
use crate::native_system_properties_values_owner::SystemProperties as Properties;
use once_cell::sync::OnceCell;
/// Generated CryptoProperties.state_values, in original declaration order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CryptoState {
    /// The device reports encrypted storage.
    Encrypted,
    /// The device reports unencrypted storage.
    Unencrypted,
    /// Encryption is unsupported, or the property has no recognized enum value.
    Unsupported,
}
/// Generated CryptoProperties.type_values, in original declaration order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CryptoType {
    /// Block-based encryption.
    Block,
    /// File-based encryption.
    File,
    /// No encryption type, or no recognized enum value.
    None,
}
/// Original class fields, published together after successful source-ordered initialization.
///
/// Holding table: control_privapp_permissions / UTF-16 member / original policy-mode string /
/// process snapshot end. All other fields are scalar values, with no owned external resource.
/// This field exposes the existing UTF-16 value channel, not a Java String object identity;
/// current product consumers use the scalar policy fields and do not request that identity.
pub struct Snapshot {
    /// Whether ro.debuggable is exactly the integer 1.
    pub debuggable: bool,
    /// Read-only ro.factorytest mode.
    pub factorytest: i32,
    /// Original ro.control_privapp_permissions string, including unrecognized spellings.
    pub control_privapp_permissions: Vec<u16>,
    /// Whether the product supports one-handed mode.
    pub support_one_handed_mode: bool,
    /// Whether CEC audio devices forward volume keys with system audio mode disabled.
    pub cec_audio_device_forward_volume_keys_system_audio_mode_off: bool,
    /// Product request to avoid graphics acceleration.
    pub config_avoid_gfx_accel: bool,
    /// Product low-RAM classification.
    pub config_low_ram: bool,
    /// Product small-battery classification.
    pub config_small_battery: bool,
    /// Whether user 0 is the headless system user.
    pub multiuser_headless_system_user: bool,
    /// Generated CryptoProperties state value, defaulting to Unsupported.
    pub crypto_state: CryptoState,
    /// Generated CryptoProperties type value, defaulting to None.
    pub crypto_type: CryptoType,
    /// Whether crypto_state equals Encrypted.
    pub crypto_encrypted: bool,
    /// Whether crypto_type equals File, independently of crypto_state.
    pub crypto_file_encrypted: bool,
    /// Whether the policy string equals log, using Java's case-insensitive comparison.
    pub control_privapp_permissions_log: bool,
    /// Whether the policy string equals enforce, using Java's case-insensitive comparison.
    pub control_privapp_permissions_enforce: bool,
    /// Whether neither logging nor enforcing mode was selected.
    pub control_privapp_permissions_disable: bool,
}
static FIELDS: OnceCell<Snapshot> = OnceCell::new();
/// Original public, stateless class constructor.
///
/// There are no instance reference fields or instance resources. Construction observes the
/// same shared field initialization as a static access, without a VM class-init mechanism.
pub struct RoSystemProperties(());
impl RoSystemProperties {
    /// Initializes the class fields before completing the original implicit public constructor.
    pub fn new() -> Result<Self, CallbackFailure> {
        fields()?;
        Ok(Self(()))
    }
}
fn key(key: &str) -> Vec<u16> {
    key.encode_utf16().collect()
}
fn get(name: &str) -> Result<Vec<u16>, CallbackFailure> {
    Properties::get(Some(&key(name)))
}
fn boolean(name: &str) -> Result<bool, CallbackFailure> {
    Properties::get_boolean(Some(&key(name)), false)
}
extern "C" {
    // Original ICU4C C API, not a new Rust owner or JNI forwarding layer.
    fn u_strToUpper(
        dest: *mut u16,
        capacity: i32,
        source: *const u16,
        length: i32,
        locale: *const std::ffi::c_char,
        error: *mut i32,
    ) -> i32;
}
/// Generated Enum.valueOf(str.toUpperCase(Locale.US)); ICU owns Unicode casing/data.
pub fn sysprop_enum_name(value: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
    let source_length =
        i32::try_from(value.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    let mut error = 0;
    let length = unsafe {
        u_strToUpper(
            std::ptr::null_mut(),
            0,
            value.as_ptr(),
            source_length,
            b"en_US\0".as_ptr().cast(),
            &mut error,
        )
    };
    // Preflight succeeds for empty output; buffer overflow is the expected nonempty result.
    if error == 7 {
        return Err(native_throwable_sdk::out_of_memory_failure());
    }
    if error > 0 && error != 15 {
        return Err(native_throwable_sdk::illegal_argument_message(None));
    }
    let mut output = Vec::new();
    output
        .try_reserve_exact(length as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    output.resize(length as usize, 0);
    error = 0;
    unsafe {
        u_strToUpper(
            output.as_mut_ptr(),
            length,
            value.as_ptr(),
            source_length,
            b"en_US\0".as_ptr().cast(),
            &mut error,
        )
    };
    if error == 7 {
        return Err(native_throwable_sdk::out_of_memory_failure());
    }
    if error > 0 {
        return Err(native_throwable_sdk::illegal_argument_message(None));
    }
    Ok(output)
}
fn equals_ascii(value: &[u16], text: &str) -> bool {
    value.iter().copied().eq(text.encode_utf16())
}
/// Generated boolean accepts only 1/true and 0/false (case-insensitive), without trimming.
pub fn sysprop_boolean(value: &[u16]) -> Option<bool> {
    if value.len() == 1 {
        return match value[0] {
            49 => Some(true),
            48 => Some(false),
            _ => None,
        };
    }
    if ascii_ignore_case(value, "true") {
        Some(true)
    } else if ascii_ignore_case(value, "false") {
        Some(false)
    } else {
        None
    }
}
fn ascii_ignore_case(value: &[u16], text: &str) -> bool {
    value
        .iter()
        .map(|&u| if (65..=90).contains(&u) { u + 32 } else { u })
        .eq(text.encode_utf16())
}
fn initialize() -> Result<Snapshot, CallbackFailure> {
    let debuggable = Properties::get_int(Some(&key("ro.debuggable")), 0)? == 1;
    let factorytest = Properties::get_int(Some(&key("ro.factorytest")), 0)?;
    let control_privapp_permissions = get("ro.control_privapp_permissions")?;
    let support_one_handed_mode = boolean("ro.support_one_handed_mode")?;
    let cec_audio_device_forward_volume_keys_system_audio_mode_off = sysprop_boolean(&get(
        "ro.hdmi.cec_audio_device_forward_volume_keys_system_audio_mode_off",
    )?)
    .unwrap_or(false);
    let config_avoid_gfx_accel = boolean("ro.config.avoid_gfx_accel")?;
    let config_low_ram = boolean("ro.config.low_ram")?;
    let config_small_battery = boolean("ro.config.small_battery")?;
    let multiuser_headless_system_user = boolean("ro.fw.mu.headless_system_user")?;
    let state = sysprop_enum_name(&get("ro.crypto.state")?)?;
    let crypto_state = if equals_ascii(&state, "ENCRYPTED") {
        CryptoState::Encrypted
    } else if equals_ascii(&state, "UNENCRYPTED") {
        CryptoState::Unencrypted
    } else {
        CryptoState::Unsupported
    };
    let kind = sysprop_enum_name(&get("ro.crypto.type")?)?;
    let crypto_type = if equals_ascii(&kind, "BLOCK") {
        CryptoType::Block
    } else if equals_ascii(&kind, "FILE") {
        CryptoType::File
    } else {
        CryptoType::None
    };
    let crypto_encrypted = crypto_state == CryptoState::Encrypted;
    let crypto_file_encrypted = crypto_type == CryptoType::File;
    // These two fields use String.equalsIgnoreCase, not the generated enum parser.
    let control_privapp_permissions_log =
        native_core_oj::native_java_lang_string::compare_to_ignore_case(
            &control_privapp_permissions,
            &key("log"),
        ) == 0;
    let control_privapp_permissions_enforce =
        native_core_oj::native_java_lang_string::compare_to_ignore_case(
            &control_privapp_permissions,
            &key("enforce"),
        ) == 0;
    let control_privapp_permissions_disable =
        !control_privapp_permissions_log && !control_privapp_permissions_enforce;
    Ok(Snapshot {
        debuggable,
        factorytest,
        control_privapp_permissions,
        support_one_handed_mode,
        cec_audio_device_forward_volume_keys_system_audio_mode_off,
        config_avoid_gfx_accel,
        config_low_ram,
        config_small_battery,
        multiuser_headless_system_user,
        crypto_state,
        crypto_type,
        crypto_encrypted,
        crypto_file_encrypted,
        control_privapp_permissions_log,
        control_privapp_permissions_enforce,
        control_privapp_permissions_disable,
    })
}
/// The same immutable process-shared fields for every real consumer.
pub fn fields() -> Result<&'static Snapshot, CallbackFailure> {
    FIELDS.get_or_try_init(initialize)
}
