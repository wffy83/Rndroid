// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow LocaleData mapping client; no private defaults, SDK state or locale cache.

#[cfg(not(native_framework_libcore))]
extern crate self as native_locale_data_client;

#[cfg(not(native_framework_libcore))]
mod abi;
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_locale_data::abi;
use native_locale_client::{DefaultError, LocaleValue};
use std::{ffi::c_void, ptr};
extern "C" {
    fn native_locale_data_map_invalid(value: *const c_void) -> abi::Outcome;
    fn native_locale_data_compatible(value: *const c_void) -> *mut c_void;
}

/// Original nullable-locale mapping, retaining the default owner's failure result.
pub fn map_invalid_and_null(locale: Option<&LocaleValue>) -> Result<LocaleValue, DefaultError> {
    // Native's default result carries the original error lease. The original null branch
    // returns this default directly, without compatibility/und remapping.
    #[cfg(native_icu_date_core)]
    if locale.is_none() { return LocaleValue::default_value(); }
    let result = unsafe { native_locale_data_map_invalid(locale.map_or(ptr::null(), LocaleValue::as_raw)) };
    if result.code != 0 { return Err(DefaultError::from_codes(result.code, result.detail)); }
    Ok(unsafe { LocaleValue::from_owned(result.value) })
}

/// Original ROOT compatibility map; null is unchanged and SDK is read only for ROOT.
pub fn compatible_locale(locale: Option<&LocaleValue>) -> Option<LocaleValue> {
    let result = unsafe { native_locale_data_compatible(locale.map_or(ptr::null(), LocaleValue::as_raw)) };
    if result.is_null() { None } else { Some(unsafe { LocaleValue::from_owned(result) }) }
}
