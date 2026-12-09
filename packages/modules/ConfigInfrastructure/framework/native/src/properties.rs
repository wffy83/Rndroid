// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 DeviceConfig.Properties value conversion over the original client's snapshot.
use crate::native_core_oj::native_decimal_parse;
use crate::{native_floating_decimal, native_long};
use native_utf16::EncodeUtf16 as _;
use std::collections::BTreeMap;
#[path = "properties_sdk.rs"]
mod properties_sdk;

/// Properties.getInt reads this snapshot; absent/null and malformed values use the default.
fn get_int(properties: &BTreeMap<String, Option<String>>, name: &str, default: i32) -> i32 {
    let Some(value) = properties.get(name).and_then(Option::as_deref) else {
        return default;
    };
    match native_decimal_parse::i32_from_utf16(&value.to_utf16_vec()) {
        Some(value) => value,
        None => {
            native_log_sdk::error("DeviceConfig",
                &format!("Parsing int failed for {name}"));
            default
        }
    }
}

/// Properties.getBoolean defaults only for null/missing; other strings parse as false.
fn get_boolean(properties: &BTreeMap<String, Option<String>>, name: &str, default: bool) -> bool {
    properties.get(name).and_then(Option::as_deref)
        .map_or(default, |value| value.eq_ignore_ascii_case("true"))
}

/// Properties.getFloat uses the shared Float parser, including Java whitespace and literals.
fn get_float(properties: &BTreeMap<String, Option<String>>, name: &str, default: f32) -> f32 {
    let Some(value) = properties.get(name).and_then(Option::as_deref) else {
        return default;
    };
    match native_floating_decimal::parse(value) {
        Ok(value) => value,
        Err(_) => {
            native_log_sdk::error("DeviceConfig",
                &format!("Parsing float failed for {name}"));
            default
        }
    }
}

/// Properties.getLong: null/missing defaults; malformed values log and default, never trim.
/// Long's shared conversion preserves signed limits and Character.digit UTF-16 semantics.
fn get_long(properties: &BTreeMap<String, Option<String>>, name: &str, default: i64) -> i64 {
    let Some(value) = properties.get(name).and_then(Option::as_deref) else {
        return default;
    };
    match native_long::parse_decimal(&value.to_utf16_vec()) {
        Some(value) => value,
        None => {
            native_log_sdk::error("DeviceConfig",
                &format!("Parsing long failed for {name}"),
            );
            default
        }
    }
}
