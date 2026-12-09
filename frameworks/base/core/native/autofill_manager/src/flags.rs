// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AutofillFeatureFlags uses the original static DeviceConfig API on every
//! call. Its provider/cache and current-Application selection stay in that owner.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_array_set::Utf16StringSet;

pub(super) fn boolean(name: &str, default: bool) -> Result<bool, CallbackFailure> {
    native_device_config_read::get_boolean("autofill", name, default)
        .map_err(native_device_config_read::AppError::into_callback_failure)
}
pub(super) fn string(name: &str, default: &str) -> Result<Vec<u16>, CallbackFailure> {
    Ok(native_device_config_read::get_property("autofill", name)
        .map_err(native_device_config_read::AppError::into_callback_failure)?
        .unwrap_or_else(|| default.to_owned()).to_utf16_vec())
}
pub(super) fn split(value: &[u16], delimiter: u16) -> Result<Vec<Vec<u16>>, CallbackFailure> {
    native_core_oj::native_java_lang_string::split_zero(value, &[delimiter])
}
pub(super) fn string_set(value: &[u16]) -> Result<Utf16StringSet, CallbackFailure> {
    let mut set = Utf16StringSet::new();
    for value in split(value, 44)? { set.try_add(value)?; }
    Ok(set)
}
pub(super) fn hints() -> Result<Vec<Vec<u16>>, CallbackFailure> {
    let value = string("autofill_dialog_hints", "")?;
    if value.is_empty() { return Ok(Vec::new()); }
    Ok(split(&value, 58)?.into_iter().filter(|entry| !entry.is_empty()).collect())
}
pub(super) fn index_of(input: &[u16], part: &[u16], from: usize) -> Option<usize> {
    if from > input.len() { return None; }
    if part.is_empty() { return Some(from); }
    input[from..].windows(part.len()).position(|value| value == part).map(|offset| from + offset)
}
pub(super) fn package_marker(package: Option<&[u16]>) -> Vec<u16> {
    let mut marker = package.map_or_else(|| "null".to_utf16_vec(), <[u16]>::to_vec);
    marker.push(58);
    marker
}
pub(super) fn activity_set(input: &[u16], package: Option<&[u16]>)
    -> Result<Utf16StringSet, CallbackFailure> {
    let marker = package_marker(package);
    let package_index = index_of(input, &marker, 0).expect("same partial-package predicate");
    let end = index_of(input, &[59], package_index).map(|value| value as i32).unwrap_or(-1);
    let start = package_index + marker.len();
    if start as i64 >= i64::from(end) {
        native_log_println::println(6, &"AutofillManager".to_utf16_vec(),
            &"Failed to get denied activity names from list because it's wrongly formatted".to_utf16_vec());
        return Ok(Utf16StringSet::new());
    }
    string_set(&input[start..end as usize])
}
