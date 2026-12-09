// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DateTimePatternGenerator request on the shared I18n owner.
use native_handler_failure_client::CallbackFailure;
use native_locale_client::LocaleValue;
use std::ffi::c_void;

/// Runs getBestPattern for the generator selected by the original Locale.
pub fn best_pattern(locale: &LocaleValue, skeleton: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
    extern "C" {
        fn native_icu_date_pattern_sdk_best(locale: *const c_void, skeleton: *const u16,
            length: usize, context: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool) -> *mut c_void;
    }
    // API: M:android.icu.text.DateTimePatternGenerator#getBestPattern(String)
    unsafe extern "C" fn receive(context: *mut c_void, text: *const u16, length: usize) -> bool {
        let result = &mut *context.cast::<Vec<u16>>();
        if result.try_reserve_exact(length).is_err() { return false; }
        if length != 0 { result.extend_from_slice(std::slice::from_raw_parts(text, length)); }
        true
    }
    let mut pattern = Vec::new();
    let original = unsafe {
        native_icu_date_pattern_sdk_best(locale.as_raw(), skeleton.as_ptr(), skeleton.len(),
            (&mut pattern as *mut Vec<u16>).cast(), receive)
    };
    if original.is_null() { Ok(pattern) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
}
