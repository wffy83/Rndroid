// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK for Framework's DatabaseUtils.InsertHelper allocation.
use crate::native_sqlite_runtime_client::{database_abi::Text, Database, DatabaseError};
use std::{ffi::c_void, ptr::NonNull};
extern "C" {
    fn native_framework_sqlite_insert_helper_new(database: *const c_void, table: *const Text) -> *mut c_void;
    fn native_framework_sqlite_insert_helper_insert(helper: *mut c_void,
        values: *const native_content_values_abi::Reference, replace: bool,
        rowid: *mut i64, error: *mut *mut c_void) -> bool;
    fn native_framework_sqlite_insert_helper_drop(helper: *mut c_void);
}
/// Original InsertHelper state stays in Framework. The original insert/replace transaction
/// provides its compatibility serialization; this facade adds no APP-local statement cache.
pub struct InsertHelper(NonNull<c_void>);
unsafe impl Send for InsertHelper {}
unsafe impl Sync for InsertHelper {}
impl InsertHelper {
    /// Original constructor only captures the same Database and table; SQL remains lazy.
    pub fn new(database: &Database, table: &[u16]) -> Self {
        let table = Text { data: table.as_ptr(), length: table.len() };
        Self(NonNull::new(unsafe { native_framework_sqlite_insert_helper_new(database.reference_data(), &table) })
            .expect("InsertHelper constructor allocation"))
    }
    fn call(&self, values: &native_content_values_client::ContentValues, replace: bool)
        -> Result<i64, DatabaseError> {
        let (mut rowid, mut error) = (0, std::ptr::null_mut());
        if unsafe { native_framework_sqlite_insert_helper_insert(self.0.as_ptr(),
            &values.as_reference(), replace, &mut rowid, &mut error) } { Ok(rowid) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Original SQL-only catch/log/-1; other failures escape and endTransaction still runs.
    pub fn insert(&self, values: &native_content_values_client::ContentValues) -> Result<i64, DatabaseError> {
        self.call(values, false)
    }
    /// Same original helper with INSERT OR REPLACE and the original shared bind-column cache.
    pub fn replace(&self, values: &native_content_values_client::ContentValues) -> Result<i64, DatabaseError> {
        self.call(values, true)
    }
}
impl Drop for InsertHelper {
    fn drop(&mut self) { unsafe { native_framework_sqlite_insert_helper_drop(self.0.as_ptr()); } }
}
