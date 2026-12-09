// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK of the same shared SQLiteStatement and bind-array allocation.
use crate::native_sqlite_runtime_client::{database_abi::Text, Database, DatabaseError};
use std::{ffi::c_void, ptr::NonNull, sync::atomic::{AtomicBool, Ordering}};

/// An original compiled SQLiteStatement; never an APP-local prepared SQLite engine.
pub struct Statement { raw: NonNull<c_void>, closed: AtomicBool }
// Only the allocating owner dereferences/mutates the original synchronized Statement state.
unsafe impl Send for Statement {}
unsafe impl Sync for Statement {}
impl Database {
    /// Original compileStatement, retaining its original default Session/connection policy.
    pub fn compile_statement(&self, sql: &[u16]) -> Result<Statement, DatabaseError> {
        let sql = Text { data: sql.as_ptr(), length: sql.len() };
        let mut error = std::ptr::null_mut();
        let raw = unsafe { native_sqlite_database_compile_statement(self.transaction_reference(), &sql, &mut error) };
        NonNull::new(raw.cast_mut()).map(|raw| Statement { raw, closed: AtomicBool::new(false) })
            .ok_or_else(|| unsafe { DatabaseError::from_owned(error) })
    }
}
impl Statement {
    fn bind(&self, index: i32, kind: i32, number: i64, value: Option<&[u16]>) -> Result<(), DatabaseError> {
        let text = Text { data: value.map_or(std::ptr::null(), |value| value.as_ptr()),
            length: value.map_or(0, |value| value.len()) };
        let mut error = std::ptr::null_mut();
        if unsafe { native_sqlite_statement_bind(self.raw.as_ptr(), index, kind, number, &text, &mut error) } { Ok(()) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Original bindNull; parameter range is checked by the shared SQLiteProgram.
    pub fn bind_null(&self, index: i32) -> Result<(), DatabaseError> { self.bind(index, 0, 0, None) }
    /// Original bindLong.
    pub fn bind_long(&self, index: i32, value: i64) -> Result<(), DatabaseError> { self.bind(index, 1, value, None) }
    /// Original bindString, including its null-before-index error order.
    pub fn bind_string(&self, index: i32, value: Option<&[u16]>) -> Result<(), DatabaseError> { self.bind(index, 2, 0, value) }
    fn execute(&self, insert: bool) -> Result<i64, DatabaseError> {
        let (mut value, mut error) = (0, std::ptr::null_mut());
        if unsafe { native_sqlite_statement_execute_long(self.raw.as_ptr(), insert, &mut value, &mut error) } { Ok(value) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Original simpleQueryForLong; SQLiteDoneException remains its real owner error.
    pub fn simple_query_for_long(&self) -> Result<i64, DatabaseError> { self.execute(false) }
    /// Original executeInsert; constraint failures propagate without insert's catch/log/-1.
    pub fn execute_insert(&self) -> Result<i64, DatabaseError> { self.execute(true) }
    /// Original close, idempotently retiring this SDK-owned reference exactly once.
    pub fn close(&self) {
        if !self.closed.swap(true, Ordering::AcqRel) { unsafe {
            native_sqlite_statement_close_owned(self.raw.as_ptr(), false);
        } }
    }
}
impl Drop for Statement { fn drop(&mut self) {
    self.close();
    unsafe { native_sqlite_statement_close_owned(self.raw.as_ptr(), true); }
} }
extern "C" {
    fn native_sqlite_database_compile_statement(database: *const c_void, sql: *const Text,
        error: *mut *mut c_void) -> *const c_void;
    fn native_sqlite_statement_bind(statement: *const c_void, index: i32, kind: i32,
        number: i64, value: *const Text, error: *mut *mut c_void) -> bool;
    fn native_sqlite_statement_execute_long(statement: *const c_void, insert: bool,
        output: *mut i64, error: *mut *mut c_void) -> bool;
    fn native_sqlite_statement_close_owned(statement: *const c_void, release_only: bool);
}
