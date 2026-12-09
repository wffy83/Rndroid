// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached Android 14 TelephonyProperties Java surface, over the original property authority.
//! Parsing follows system/tools/sysprop/JavaGen.cpp, not the broader SystemProperties.getBoolean.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;
fn read(name: &str) -> Result<String, String> {
    rustutils::system_properties::read(name).map(|value| value.unwrap_or_default())
        .map_err(|error| error.to_string())
}

fn integer(value: &str) -> Option<i32> {
    native_decimal_parse::i32_from_utf16(&value.to_utf16_vec())
}

fn boolean(value: &str) -> Option<bool> {
    // Locale.US lowercasing can yield these ASCII words only from their ASCII case variants.
    if value == "1" || value.eq_ignore_ascii_case("true") { Some(true) }
    else if value == "0" || value.eq_ignore_ascii_case("false") { Some(false) }
    else { None }
}

/// TelephonyProperties.multi_sim_config, reread for every call.
pub fn multi_sim_config() -> Result<Option<String>, String> {
    read("persist.radio.multisim.config").map(|value| (!value.is_empty()).then_some(value))
}

/// TelephonyProperties.max_active_modems, including absent/malformed optional values.
pub fn max_active_modems() -> Result<Option<i32>, String> {
    read("telephony.active_modems.max_count").map(|value| integer(&value))
}

/// TelephonyProperties.data_roaming; caller owns the false default.
pub fn data_roaming() -> Result<Option<bool>, String> {
    read("ro.com.android.dataroaming").map(|value| boolean(&value))
}

/// TelephonyProperties.mobile_data; caller owns the true default.
pub fn mobile_data() -> Result<Option<bool>, String> {
    read("ro.com.android.mobiledata").map(|value| boolean(&value))
}

/// Original Java integer-list parser: escapes, trailing empty elements and invalid entries
/// are preserved. A wholly empty property is an empty list, not a single null element.
pub fn default_network() -> Result<Vec<Option<i32>>, String> {
    let value = read("ro.telephony.default_network")?;
    if value.is_empty() { return Ok(Vec::new()); }
    let mut result = Vec::new();
    let mut element = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        match ch {
            ',' => { result.push(integer(&element)); element.clear(); }
            '\\' => if let Some(escaped) = chars.next() { element.push(escaped); },
            _ => element.push(ch),
        }
    }
    result.push(integer(&element));
    Ok(result)
}
