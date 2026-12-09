// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Properties conversions stay solely in the ConfigInfrastructure class owner.
use native_device_config_sdk_abi::{Entry, Text};
unsafe fn input(entries: *const Entry, len: usize) -> std::collections::BTreeMap<String, Option<String>> {
    native_device_config_sdk_abi::properties(Text::required(""), 0, entries, len).properties
}
unsafe fn text<'a>(text: Text) -> &'a str {
    std::str::from_utf8_unchecked(if text.len == 0 { &[] } else { std::slice::from_raw_parts(text.bytes, text.len) })
}

// API: M:android.provider.DeviceConfig.Properties#getInt(String,int)
#[no_mangle]
/// Original immutable Properties.getInt, without copying its parsing policy into clients.
/// # Safety
/// Map entries/name are borrowed live for this synchronous actual API operation.
pub unsafe extern "C" fn native_device_config_properties_sdk_int(entries: *const Entry,
    len: usize, name: Text, default: i32) -> i32 {
    super::get_int(&input(entries, len), text(name), default)
}

// API: M:android.provider.DeviceConfig.Properties#getLong(String,long)
#[no_mangle]
/// Original immutable Properties.getLong, without copying its parsing policy into clients.
/// # Safety
/// Map entries/name are borrowed live for this synchronous actual API operation.
pub unsafe extern "C" fn native_device_config_properties_sdk_long(entries: *const Entry,
    len: usize, name: Text, default: i64) -> i64 {
    super::get_long(&input(entries, len), text(name), default)
}

// API: M:android.provider.DeviceConfig.Properties#getFloat(String,float)
#[no_mangle]
/// Original immutable Properties.getFloat, without copying its parsing policy into clients.
/// # Safety
/// Map entries/name are borrowed live for this synchronous actual API operation.
pub unsafe extern "C" fn native_device_config_properties_sdk_float(entries: *const Entry,
    len: usize, name: Text, default: f32) -> f32 {
    super::get_float(&input(entries, len), text(name), default)
}

// API: M:android.provider.DeviceConfig.Properties#getBoolean(String,boolean)
#[no_mangle]
/// Original immutable Properties.getBoolean, without copying its parsing policy into clients.
/// # Safety
/// Map entries/name are borrowed live for this synchronous actual API operation.
pub unsafe extern "C" fn native_device_config_properties_sdk_boolean(entries: *const Entry,
    len: usize, name: Text, default: bool) -> bool {
    super::get_boolean(&input(entries, len), text(name), default)
}
