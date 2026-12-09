// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure SDK projections of immutable DeviceConfig.Properties operations.
use native_device_config_sdk_abi::{Entry, Text};
use std::collections::BTreeMap;
fn entries(properties: &BTreeMap<String, Option<String>>) -> Vec<Entry> {
    properties.iter().map(|(key, value)| Entry { key: Text::required(key), value: Text::optional(value.as_deref()) }).collect()
}
extern "C" {
    fn native_device_config_properties_sdk_int(entries: *const Entry, len: usize, name: Text, default: i32) -> i32;
    fn native_device_config_properties_sdk_long(entries: *const Entry, len: usize, name: Text, default: i64) -> i64;
    fn native_device_config_properties_sdk_float(entries: *const Entry, len: usize, name: Text, default: f32) -> f32;
    fn native_device_config_properties_sdk_boolean(entries: *const Entry, len: usize, name: Text, default: bool) -> bool;
}

/// Original same snapshot's get_int, implemented by its ConfigInfrastructure owner.
pub fn get_int(properties: &BTreeMap<String, Option<String>>, name: &str, default: i32) -> i32 {
    let entries = entries(properties);
    unsafe { native_device_config_properties_sdk_int(entries.as_ptr(), entries.len(), Text::required(name), default) }
}

/// Original same snapshot's get_long, implemented by its ConfigInfrastructure owner.
pub fn get_long(properties: &BTreeMap<String, Option<String>>, name: &str, default: i64) -> i64 {
    let entries = entries(properties);
    unsafe { native_device_config_properties_sdk_long(entries.as_ptr(), entries.len(), Text::required(name), default) }
}

/// Original same snapshot's get_float, implemented by its ConfigInfrastructure owner.
pub fn get_float(properties: &BTreeMap<String, Option<String>>, name: &str, default: f32) -> f32 {
    let entries = entries(properties);
    unsafe { native_device_config_properties_sdk_float(entries.as_ptr(), entries.len(), Text::required(name), default) }
}

/// Original same snapshot's get_boolean, implemented by its ConfigInfrastructure owner.
pub fn get_boolean(properties: &BTreeMap<String, Option<String>>, name: &str, default: bool) -> bool {
    let entries = entries(properties);
    unsafe { native_device_config_properties_sdk_boolean(entries.as_ptr(), entries.len(), Text::required(name), default) }
}
