// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ICU4J UScript Locale/name entry points over the same ICU4C engine.
//! Locale conversion stays in ULocale; no default state or data cache lives here.
use native_handler_failure_client::CallbackFailure;
mod codes;

/// Original script-property alias lookup; invalid aliases return INVALID_CODE.
pub fn get_code_from_name(name: &[u16]) -> Result<i32, CallbackFailure> {
    codes::from_name(name).map_err(failure)
}

/// Original getCode(Locale), including multi-script languages and null on a miss.
/// Unlike getCode(String), this must never reinterpret a language as a script alias.
pub fn get_code(locale: &native_locale_client::LocaleValue)
    -> Result<Option<Vec<i32>>, CallbackFailure> {
    let name = native_icu_ulocale_owner::date_locale_name(locale)
        .map_err(native_icu_ulocale_owner::DateLocaleError::into_callback_failure)?;
    codes::from_locale(&name).map_err(failure)
}

fn failure(status: i32) -> CallbackFailure {
    if status == 7 { native_throwable_sdk::out_of_memory_failure() }
    else { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
        format!("UScript shared ICU4C status {status}"))) }
}
