// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SQLiteDatabase methods taking ContentValues from an APP SDK caller.
use super::{text, Database, DatabaseError, Text};
use std::ffi::c_void;

extern "C" {
    fn native_framework_sqlite_database_insert_values(raw: *const c_void, table: *const Text,
        null_column_hack: *const Text, values: *const native_content_values_abi::Reference,
        conflict: i32, catch_sql: bool, rowid: *mut i64, error: *mut *mut c_void) -> bool;
    fn native_sqlite_database_insert_content_values(raw: *const c_void, table: *const Text,
        values: *const native_content_values_abi::Reference, rowid: *mut i64,
        error: *mut *mut c_void) -> bool;
    fn native_sqlite_database_update_content_values(raw: *const c_void, table: *const Text,
        values: *const native_content_values_abi::Reference, selection: *const Text,
        args: *const Text, count: usize, changed: *mut i32, error: *mut *mut c_void) -> bool;
}

impl Database {
    fn insert_values(&self, table: &[u16], null_column_hack: Option<&[u16]>,
        values: &native_content_values_client::ContentValues, conflict: i32, catch_sql: bool) -> Result<i64, DatabaseError> {
        let hack = null_column_hack.map_or(Text { data: std::ptr::null(), length: 0 }, text);
        let (mut rowid, mut error) = (0, std::ptr::null_mut());
        if unsafe { native_framework_sqlite_database_insert_values(self.raw.as_ptr(), &text(table), &hack,
            &values.as_reference(), conflict, catch_sql, &mut rowid, &mut error) } { Ok(rowid) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Original insert's nullable column hack and SQLException-only log/-1 behavior.
    pub fn insert(&self, table: &[u16], null_column_hack: Option<&[u16]>,
        values: &native_content_values_client::ContentValues) -> Result<i64, DatabaseError> {
        self.insert_values(table, null_column_hack, values, 0, true)
    }
    /// Original replace, not replaceOrThrow: SQL exceptions are logged and return -1.
    pub fn replace(&self, table: &[u16], null_column_hack: Option<&[u16]>,
        values: &native_content_values_client::ContentValues) -> Result<i64, DatabaseError> {
        self.insert_values(table, null_column_hack, values, 5, true)
    }
    /// Original insertWithOnConflict: no SQLException catch/log/-1 conversion.
    pub fn insert_with_on_conflict(&self, table: &[u16], null_column_hack: Option<&[u16]>,
        values: &native_content_values_client::ContentValues, conflict: i32) -> Result<i64, DatabaseError> {
        self.insert_values(table, null_column_hack, values, conflict, false)
    }
    // Synchronous SDK capability argument, not a private database-layout read.
    pub(in crate::native_sqlite_runtime_client) fn reference_data(&self) -> *const c_void { self.raw.as_ptr() }

    /// Original insert(CONFLICT_NONE,nullColumnHack=null) on the same ContentValues map.
    /// Unknown columns remain in the SQL statement and retain the original SQL catch/log/-1.
    pub fn insert_content_values(&self, table: &[u16],
        values: &native_content_values_client::ContentValues) -> Result<i64, DatabaseError> {
        let mut error = std::ptr::null_mut();
        let mut rowid = 0;
        if unsafe { native_sqlite_database_insert_content_values(self.raw.as_ptr(), &text(table),
            &values.as_reference(), &mut rowid, &mut error) } { Ok(rowid) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Original update with every field in the same map and the original bound selection.
    pub fn update_content_values(&self, table: &[u16],
        values: &native_content_values_client::ContentValues, selection: Option<&[u16]>,
        arguments: &[Option<&[u16]>]) -> Result<i32, DatabaseError> {
        let selection = selection.map_or(Text { data: std::ptr::null(), length: 0 }, text);
        let arguments: Vec<_> = arguments.iter().map(|argument| argument.map_or(
            Text { data: std::ptr::null(), length: 0 }, text)).collect();
        let mut error = std::ptr::null_mut();
        let mut changed = 0;
        if unsafe { native_sqlite_database_update_content_values(self.raw.as_ptr(), &text(table),
            &values.as_reference(), &selection, arguments.as_ptr(), arguments.len(), &mut changed,
            &mut error) } { Ok(changed) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
}
