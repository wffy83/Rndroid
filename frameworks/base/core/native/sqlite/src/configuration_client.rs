// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original configuration calls; no Locale or database flag cache is copied to this SDK.
use crate::native_sqlite_runtime_client::{Database, DatabaseError};
use native_locale_client::LocaleValue;
use std::ffi::c_void;

impl Database {
    /// Original setLocale over the same Locale/Pool/native collators and metadata transaction.
    pub fn set_locale(&self, locale: &LocaleValue) -> Result<(), DatabaseError> {
        let mut error = std::ptr::null_mut();
        if unsafe { native_sqlite_database_set_locale(self.transaction_reference(), locale.as_raw(), &mut error) } { Ok(()) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Original resolved journal-mode query on this same open Database.
    pub fn is_write_ahead_logging_enabled(&self) -> Result<bool, DatabaseError> {
        let (mut value, mut error) = (false, std::ptr::null_mut());
        if unsafe { native_sqlite_database_is_wal_enabled(self.transaction_reference(), &mut value, &mut error) } { Ok(value) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
}
extern "C" {
    fn native_sqlite_database_set_locale(database: *const c_void, locale: *const c_void,
        error: *mut *mut c_void) -> bool;
    fn native_sqlite_database_is_wal_enabled(database: *const c_void, output: *mut bool,
        error: *mut *mut c_void) -> bool;
}
