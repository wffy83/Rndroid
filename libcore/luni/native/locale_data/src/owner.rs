// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LocaleData.mapInvalidAndNullLocales/getCompatibleLocaleForBug159514442.

#[cfg(not(native_core_libart_image))]
extern crate self as native_locale_data;

#[cfg(native_framework_libcore)]
use crate::native_vm_runtime;
#[cfg(not(native_framework_libcore))]
use native_vm_runtime_compat_client as native_vm_runtime;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub(crate) mod abi;
// Native's selected normal date path and Host/reference full implementation share this owner.
#[cfg(any(native_icu_date_core, not(native_calendar_date_diagnostic)))]
mod date_format_data;
#[cfg(native_icu_date_core)]
pub use date_format_data::{calendar_week_data, CalendarDataError};
use abi::Outcome;
use native_locale_client::LocaleValue;
use once_cell::sync::Lazy;
use std::{ffi::c_void, ptr};

// new Locale("en", "US", "POSIX") has these same fields and no extensions.
// Keep the private constant here, not in Formatter, ICU or the process default owner.
static EN_US_POSIX: Lazy<LocaleValue> = Lazy::new(|| {
    LocaleValue::for_language_tag(&"en-US-POSIX".to_utf16_vec())
});

/// # Safety
/// Non-null input is borrowed from the shared Locale owner for this call.
#[no_mangle]
pub unsafe extern "C" fn native_locale_data_map_invalid(value: *const c_void) -> Outcome {
    let result = if value.is_null() {
        // Original null branch returns default directly; do NOT map its "und" tag again.
        LocaleValue::default_value()
    } else {
        let value = LocaleValue::clone_borrowed(value);
        Ok(if value.language_tag_is_und() { LocaleValue::root() } else { value })
    };
    match result {
        Ok(value) => Outcome { code: 0, detail: 0, value: value.into_raw() },
        Err(error) => Outcome { code: error.code, detail: error.detail, value: ptr::null_mut() },
    }
}

/// # Safety
/// Non-null input is borrowed from the shared Locale owner for this call.
/// Null remains null, as in Locale.ROOT.equals(null); no SDK read in that branch.
#[no_mangle]
pub unsafe extern "C" fn native_locale_data_compatible(value: *const c_void) -> *mut c_void {
    if value.is_null() { return ptr::null_mut(); }
    let value = LocaleValue::clone_borrowed(value);
    if value.is_root() && native_vm_runtime::target_sdk_version() <= 29 {
        EN_US_POSIX.clone().into_raw()
    } else {
        value.into_raw()
    }
}
