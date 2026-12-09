// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLiteDatabase configuration APIs on the same Database/Pool and native connections.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{database::Database, error::Error};
use std::ffi::c_void;

/// Original setLocale, with null rejection before locking the same Database.
/// # Safety
/// Database and non-null Locale capability are their original owner-issued objects.
// API: M:android.database.sqlite.SQLiteDatabase#setLocale(java.util.Locale)
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_database_set_locale(raw: *const c_void,
    locale: *const c_void, error: *mut *mut c_void) -> bool {
    let result = if locale.is_null() {
        Err(Error::Original(native_throwable_sdk::illegal_argument_message(Some(
            &"locale must not be null.".to_utf16_vec()))))
    } else {
        (*raw.cast::<Database>()).set_locale(native_locale_client::LocaleValue::clone_borrowed(locale))
    };
    match result { Ok(()) => true, Err(original) => { error.write(original.into_handle()); false } }
}
/// Original resolved journal-mode query, not a cached APP WAL preference.
/// # Safety
/// Database/output/error remain live throughout the synchronous call.
// API: M:android.database.sqlite.SQLiteDatabase#isWriteAheadLoggingEnabled()
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_database_is_wal_enabled(raw: *const c_void,
    output: *mut bool, error: *mut *mut c_void) -> bool {
    match (*raw.cast::<Database>()).is_wal_enabled() {
        Ok(value) => { output.write(value); true },
        Err(original) => { error.write(original.into_handle()); false },
    }
}
