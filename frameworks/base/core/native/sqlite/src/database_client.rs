// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Thin database/cursor handles. Pools, per-thread sessions and cursor state stay in the owner.
use std::{ffi::c_void, ptr::NonNull, sync::atomic::{AtomicBool, Ordering}};
use crate::native_sqlite_runtime_client::{database_abi::Text, DatabaseError, WalMode};
use crate::native_sqlite_runtime_client::{BindValue, bind_abi::BindArg, bind_client::encode};
#[cfg(native_framework_libcore)]
use crate::native_sqlite_runtime::native_framework_sqlite_cursor_blob;
#[cfg(native_framework_libcore)]
use crate::native_sqlite_runtime::native_framework_sqlite_cursor_column;
#[cfg(native_framework_libcore)]
use crate::native_sqlite_runtime::native_framework_sqlite_cursor_count;
#[cfg(native_framework_libcore)]
use crate::native_sqlite_runtime::native_framework_sqlite_cursor_long;
#[cfg(native_framework_libcore)]
use crate::native_sqlite_runtime::native_framework_sqlite_cursor_type;
#[cfg(native_framework_libcore)]
use crate::native_sqlite_runtime::native_framework_sqlite_database_insert_ignore;
#[cfg(native_framework_libcore)]
use crate::native_sqlite_runtime::native_framework_sqlite_database_update;
extern "C" {
    fn native_framework_sqlite_database_exec_sql(raw: *const c_void, sql: *const Text,
        arguments: *const BindArg, count: usize, error: *mut *mut c_void) -> bool;
    #[cfg(target_os = "android")]
    fn native_framework_sqlite_database_raw_query_sdk(raw: *const c_void, query: *const Text,
        arguments: *const Text, count: usize, output: *mut native_database_cursor_abi::CursorReference)
        -> native_database_cursor_abi::Failure;
    fn native_framework_sqlite_database_long_for_query(raw: *const c_void, query: *const Text,
        arguments: *const Text, count: usize, output: *mut i64, error: *mut *mut c_void) -> bool;
    #[cfg(target_os = "android")]
    fn native_framework_sqlite_database_query_cursor_sdk(raw: *const c_void, distinct: bool,
        table: *const Text, columns: *const Text, column_count: usize, selection: *const Text,
        args: *const Text, arg_count: usize, order: *const Text,
        output: *mut native_database_cursor_abi::CursorReference) -> native_database_cursor_abi::Failure;
    fn native_framework_sqlite_database_begin_exclusive(raw: *const c_void, error: *mut *mut c_void) -> bool;
    fn native_framework_sqlite_database_transaction_successful(raw: *const c_void, error: *mut *mut c_void) -> bool;
    fn native_framework_sqlite_database_end_transaction(raw: *const c_void, error: *mut *mut c_void) -> bool;
    fn native_framework_sqlite_database_insert_text_integer(raw: *const c_void, table: *const Text,
        columns: *const Text, args: *const BindArg, count: usize, rowid: *mut i64,
        error: *mut *mut c_void) -> bool;
    #[cfg(not(native_framework_libcore))] fn native_framework_sqlite_cursor_type(raw: *mut c_void, column: i32, field_type: *mut i32,
        error: *mut *mut c_void) -> bool;
    #[cfg(not(native_framework_libcore))] fn native_framework_sqlite_cursor_blob(raw: *mut c_void, column: i32, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool, error: *mut *mut c_void) -> bool;
    fn native_framework_sqlite_cursor_string(raw: *mut c_void, column: i32, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize), error: *mut *mut c_void) -> bool;
    fn native_framework_sqlite_database_delete(raw: *const c_void, table: *const Text,
        selection: *const Text, args: *const Text, count: usize, changed: *mut i32,
        error: *mut *mut c_void) -> bool;
    #[cfg(not(native_framework_libcore))] fn native_framework_sqlite_database_insert_ignore(raw: *const c_void, table: *const Text,
        columns: *const Text, args: *const BindArg, count: usize, rowid: *mut i64,
        error: *mut *mut c_void) -> bool;
    #[cfg(not(native_framework_libcore))] fn native_framework_sqlite_database_update(raw: *const c_void, table: *const Text,
        columns: *const Text, args: *const BindArg, count: usize, selection: *const Text,
        where_args: *const Text, where_count: usize, changed: *mut i32,
        error: *mut *mut c_void) -> bool;
    fn native_framework_sqlite_database_open(path: *const u16, length: usize, wal: i32, idle_ms: i64,
        readonly: bool, error: *mut *mut c_void) -> *const c_void;
    fn native_framework_sqlite_database_readonly(raw: *const c_void) -> bool;
    fn native_framework_sqlite_database_is_open(raw: *const c_void) -> bool;
    fn native_framework_sqlite_database_get_path(raw: *const c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
        error: *mut *mut c_void) -> bool;
    fn native_framework_sqlite_database_version(raw: *const c_void, version: *mut i32,
        error: *mut *mut c_void) -> bool;
    fn native_framework_sqlite_database_close(raw: *const c_void);
    fn native_framework_sqlite_database_drop(raw: *const c_void);
    fn native_framework_sqlite_database_retain(raw: *const c_void);
    fn native_framework_sqlite_database_schema(raw: *const c_void, sql: *const u16, length: usize,
        error: *mut *mut c_void) -> bool;
    fn native_framework_sqlite_database_query(raw: *const c_void, table: *const Text,
        columns: *const Text, column_count: usize, selection: *const Text,
        args: *const Text, arg_count: usize, error: *mut *mut c_void) -> *mut c_void;
    #[cfg(not(native_framework_libcore))] fn native_framework_sqlite_cursor_count(raw: *mut c_void, count: *mut i32,
        error: *mut *mut c_void) -> bool;
    fn native_framework_sqlite_cursor_move(raw: *mut c_void, position: i32, next: bool,
        moved: *mut bool, error: *mut *mut c_void) -> bool;
    #[cfg(not(native_framework_libcore))] fn native_framework_sqlite_cursor_column(raw: *mut c_void, name: *const u16, length: usize,
        column: *mut i32, error: *mut *mut c_void) -> bool;
    #[cfg(not(native_framework_libcore))] fn native_framework_sqlite_cursor_long(raw: *mut c_void, column: i32,
        value: *mut i64, error: *mut *mut c_void) -> bool;
    fn native_framework_sqlite_cursor_close(raw: *mut c_void);
    fn native_framework_sqlite_cursor_drop(raw: *mut c_void);
}
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
#[path = "database_values_client.rs"]
mod database_values_client;

fn text(units: &[u16]) -> Text { Text { data: units.as_ptr(), length: units.len() } }
/// ContentValues kinds on the current SQLiteDatabase.insert consumer path. Other insert
/// overloads/kinds are not exposed by this constructor/storage path.
#[derive(Clone, Copy)]
pub enum InsertValue<'a> {
    /// SQL NULL.
    Null,
    /// Integer ContentValues field.
    Integer(i64),
    /// Original String units.
    Text(&'a [u16]),
}
/// Original SQLiteDatabase identity. This low-level opener does not replace SQLiteOpenHelper.
pub struct Database { raw: NonNull<c_void>, released: AtomicBool, close_on_drop: bool }
unsafe impl Send for Database {}
unsafe impl Sync for Database {}
impl Clone for Database {
    fn clone(&self) -> Self {
        // The alias owns one native retention, never an implicit close.
        // SQLiteOpenHelper/the original explicit close retain that authority.
        unsafe { Self::from_borrowed(self.raw.as_ptr()) }
    }
}
impl Database {
    pub(in crate::native_sqlite_runtime_client) fn transaction_reference(&self) -> *const c_void { self.raw.as_ptr() }
    /// Original execSQL(String,Object[]) with the real shared Session and bound values.
    /// The selected Provider publishes DML, not ATTACH or raw transaction statements.
    pub fn exec_sql(&self, sql: &[u16], arguments: &[BindValue<'_>]) -> Result<(), DatabaseError> {
        let arguments = encode(arguments);
        let mut error = std::ptr::null_mut();
        if unsafe { native_framework_sqlite_database_exec_sql(self.raw.as_ptr(), &text(sql),
            arguments.as_ptr(), arguments.len(), &mut error) } { Ok(()) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Original rawQuery -> default SQLiteCursor. Null versus empty bind Strings is retained.
    #[cfg(target_os = "android")]
    pub fn raw_query(&self, query: &[u16], arguments: Option<&[Option<&[u16]>]>)
        -> Result<native_database_cursor_client::Cursor, native_database_cursor_client::CursorError> {
        let arguments: Vec<_> = arguments.unwrap_or_default().iter().map(|value| value.map_or(
            Text { data: std::ptr::null(), length: 0 }, text)).collect();
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_framework_sqlite_database_raw_query_sdk(self.raw.as_ptr(), &text(query),
            arguments.as_ptr(), arguments.len(), output.as_mut_ptr()) };
        unsafe { native_database_cursor_client::CursorError::from_owned(failure)?;
            Ok(native_database_cursor_client::Cursor::from_owned(output.assume_init())) }
    }
    /// Original DatabaseUtils.longForQuery, including SQLiteDoneException on an empty result.
    pub fn long_for_query(&self, query: &[u16], arguments: &[Option<&[u16]>]) -> Result<i64, DatabaseError> {
        let arguments: Vec<_> = arguments.iter().map(|value| value.map_or(
            Text { data: std::ptr::null(), length: 0 }, text)).collect();
        let (mut output, mut error) = (0, std::ptr::null_mut());
        if unsafe { native_framework_sqlite_database_long_for_query(self.raw.as_ptr(), &text(query),
            arguments.as_ptr(), arguments.len(), &mut output, &mut error) } { Ok(output) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Original query with null groupBy/having, preserving sortOrder and the shared original
    /// Cursor allocation. No rows, private Rust object or SQL engine is copied to the APP.
    #[cfg(target_os = "android")]
    pub fn query_cursor(&self, table: &[u16], columns: &[Option<&[u16]>],
        selection: Option<&[u16]>, arguments: &[Option<&[u16]>], order: Option<&[u16]>)
        -> Result<native_database_cursor_client::Cursor, native_database_cursor_client::CursorError> {
        self.query_cursor_with_distinct(false, table, columns, selection, arguments, order)
    }
    /// Original distinct query overload, with null groupBy, having and limit.
    /// The same Database reference and original default SQLiteCursor factory are used.
    #[cfg(target_os = "android")]
    pub fn query_cursor_with_distinct(&self, distinct: bool, table: &[u16], columns: &[Option<&[u16]>],
        selection: Option<&[u16]>, arguments: &[Option<&[u16]>], order: Option<&[u16]>)
        -> Result<native_database_cursor_client::Cursor, native_database_cursor_client::CursorError> {
        let nullable = |value: Option<&[u16]>| value.map_or(
            Text { data: std::ptr::null(), length: 0 }, text);
        let table = text(table);
        let columns: Vec<_> = columns.iter().map(|value| nullable(*value)).collect();
        let selection = nullable(selection);
        let arguments: Vec<_> = arguments.iter().map(|value| nullable(*value)).collect();
        let order = nullable(order);
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_framework_sqlite_database_query_cursor_sdk(self.raw.as_ptr(), distinct,
            &table, columns.as_ptr(), columns.len(), &selection, arguments.as_ptr(), arguments.len(),
            &order, output.as_mut_ptr()) };
        unsafe { native_database_cursor_client::CursorError::from_owned(failure)?;
            Ok(native_database_cursor_client::Cursor::from_owned(output.assume_init())) }
    }
    /// Original seven-argument SQLiteDatabase.query, retaining ORDER BY in the SQL
    /// statement rather than sorting rows in an APP or constructing another Cursor.
    #[cfg(target_os = "android")]
    pub fn query_ordered(&self, table: &[u16], columns: &[Option<&[u16]>],
        selection: Option<&[u16]>, arguments: &[Option<&[u16]>], order: Option<&[u16]>)
        -> Result<native_database_cursor_client::Cursor, native_database_cursor_client::CursorError> {
        self.query_cursor(table, columns, selection, arguments, order)
    }
    fn transaction_call(&self, call: unsafe extern "C" fn(*const c_void, *mut *mut c_void) -> bool)
        -> Result<(), DatabaseError> {
        let mut error = std::ptr::null_mut();
        if unsafe { call(self.raw.as_ptr(), &mut error) } { Ok(()) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Original exclusive transaction, on the shared database's calling-thread session.
    pub fn begin_transaction(&self) -> Result<(), DatabaseError> {
        self.transaction_call(native_framework_sqlite_database_begin_exclusive)
    }
    /// Marks the current nested transaction successful; no commit occurs at this call.
    pub fn set_transaction_successful(&self) -> Result<(), DatabaseError> {
        self.transaction_call(native_framework_sqlite_database_transaction_successful)
    }
    /// Ends this thread's transaction, preserving nested failure and original release semantics.
    pub fn end_transaction(&self) -> Result<(), DatabaseError> {
        self.transaction_call(native_framework_sqlite_database_end_transaction)
    }
    /// Original insert(CONFLICT_NONE, nullColumnHack=null). SQLException is logged and returns
    /// -1 by the shared SQLite owner; non-SQL errors propagate without being swallowed.
    pub fn insert_text_integer(&self, table: &[u16], values: &[(&[u16], InsertValue<'_>)])
        -> Result<i64, DatabaseError> {
        let table = text(table);
        let columns: Vec<_> = values.iter().map(|entry| text(entry.0)).collect();
        let args = encode(&values.iter().map(|entry| match entry.1 {
            InsertValue::Null => BindValue::Null, InsertValue::Integer(v) => BindValue::Integer(v),
            InsertValue::Text(v) => BindValue::Text(v),
        }).collect::<Vec<_>>());
        let mut error = std::ptr::null_mut();
        let mut rowid = 0;
        if unsafe { native_framework_sqlite_database_insert_text_integer(self.raw.as_ptr(), &table,
            columns.as_ptr(), args.as_ptr(), args.len(), &mut rowid, &mut error) } { Ok(rowid) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Original DELETE builder, bound String/null arguments and changed-row count.
    pub fn delete(&self, table: &[u16], selection: Option<&[u16]>,
        arguments: &[Option<&[u16]>]) -> Result<i32, DatabaseError> {
        let table = text(table);
        let selection = selection.map_or(Text { data: std::ptr::null(), length: 0 }, text);
        let args: Vec<_> = arguments.iter().map(|value| value.map_or(
            Text { data: std::ptr::null(), length: 0 }, text)).collect();
        let mut error = std::ptr::null_mut();
        let mut changed = 0;
        if unsafe { native_framework_sqlite_database_delete(self.raw.as_ptr(), &table, &selection,
            args.as_ptr(), args.len(), &mut changed, &mut error) } { Ok(changed) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Original insertWithOnConflict(CONFLICT_IGNORE), with nullColumnHack=null.
    /// Values use ContentValues String-key order/replacement; ignored insert returns -1.
    pub fn insert_ignore(&self, table: &[u16], values: &[(&[u16], BindValue<'_>)]) -> Result<i64, DatabaseError> {
        let table = text(table);
        let columns: Vec<_> = values.iter().map(|entry| text(entry.0)).collect();
        let args = encode(&values.iter().map(|entry| entry.1).collect::<Vec<_>>());
        let mut error = std::ptr::null_mut();
        let mut rowid = 0;
        if unsafe { native_framework_sqlite_database_insert_ignore(self.raw.as_ptr(), &table,
            columns.as_ptr(), args.as_ptr(), args.len(), &mut rowid, &mut error) } { Ok(rowid) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Original update(CONFLICT_NONE): preserves untouched columns and returns the changed-row count.
    pub fn update(&self, table: &[u16], values: &[(&[u16], BindValue<'_>)], selection: Option<&[u16]>,
        where_args: &[Option<&[u16]>]) -> Result<i32, DatabaseError> {
        let table = text(table);
        let columns: Vec<_> = values.iter().map(|entry| text(entry.0)).collect();
        let args = encode(&values.iter().map(|entry| entry.1).collect::<Vec<_>>());
        let selection = selection.map_or(Text { data: std::ptr::null(), length: 0 }, text);
        let where_args: Vec<_> = where_args.iter().map(|value| value.map_or(
            Text { data: std::ptr::null(), length: 0 }, text)).collect();
        let mut error = std::ptr::null_mut();
        let mut changed = 0;
        if unsafe { native_framework_sqlite_database_update(self.raw.as_ptr(), &table,
            columns.as_ptr(), args.as_ptr(), args.len(), &selection, where_args.as_ptr(),
            where_args.len(), &mut changed, &mut error) } { Ok(changed) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Opens the original configured pool; helper schema/version and recovery are separate.
    pub fn open(path: &[u16], wal: WalMode, idle_ms: i64) -> Result<Self, DatabaseError> {
        Self::open_mode(path, wal, idle_ms, false)
    }
    /// Opens with OPEN_READONLY, preserving the same configuration and pool authority.
    pub fn open_readonly(path: &[u16], wal: WalMode, idle_ms: i64) -> Result<Self, DatabaseError> {
        Self::open_mode(path, wal, idle_ms, true)
    }
    fn open_mode(path: &[u16], wal: WalMode, idle_ms: i64, readonly: bool) -> Result<Self, DatabaseError> {
        let mut error = std::ptr::null_mut();
        let raw = unsafe { native_framework_sqlite_database_open(path.as_ptr(), path.len(),
            wal as i32, idle_ms, readonly, &mut error) };
        NonNull::new(raw.cast_mut()).map(|raw| Self { raw, released: AtomicBool::new(false), close_on_drop: true })
            .ok_or_else(|| unsafe { DatabaseError::from_owned(error) })
    }
    pub(crate) unsafe fn from_helper_owned(raw: *const c_void) -> Self {
        Self { raw: NonNull::new(raw.cast_mut()).expect("helper database"),
            released: AtomicBool::new(false), close_on_drop: false }
    }
    pub(in crate::native_sqlite_runtime_client) unsafe fn from_borrowed(raw: *const c_void) -> Self {
        native_framework_sqlite_database_retain(raw);
        Self::from_helper_owned(raw)
    }
    /// Runs the non-query DDL/PRAGMA and bootstrap DML of the current schema callbacks.
    /// Not the arbitrary execSQL surface (ATTACH/raw transactions are outside this entry).
    pub fn execute_schema(&self, sql: &[u16]) -> Result<(), DatabaseError> {
        let mut error = std::ptr::null_mut();
        if unsafe { native_framework_sqlite_database_schema(self.raw.as_ptr(), sql.as_ptr(),
            sql.len(), &mut error) } { Ok(()) } else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Original configured readonly flag, independent of whether the database is closed.
    pub fn is_readonly(&self) -> bool {
        unsafe { native_framework_sqlite_database_readonly(self.raw.as_ptr()) }
    }
    /// Tests the actual shared database pool, not the client's handle lifetime.
    pub fn is_open(&self) -> bool {
        unsafe { native_framework_sqlite_database_is_open(self.raw.as_ptr()) }
    }
    /// Original configured path as exact UTF-16, also available after the database is closed.
    pub fn path(&self) -> Result<Vec<u16>, DatabaseError> {
        // API: M:android.database.sqlite.SQLiteDatabase#getPath()
        unsafe extern "C" fn receive_path(context: *mut c_void, units: *const u16,
            length: usize) -> bool {
            let output = &mut *context.cast::<Vec<u16>>();
            if output.try_reserve_exact(length).is_err() { return false; }
            output.extend_from_slice(std::slice::from_raw_parts(units, length));
            true
        }
        let mut output = Vec::new();
        let mut error = std::ptr::null_mut();
        if unsafe { native_framework_sqlite_database_get_path(self.raw.as_ptr(),
            (&mut output as *mut Vec<u16>).cast(), receive_path, &mut error) } {
            Ok(output)
        } else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Reads user_version through the original prepared metadata and per-thread session path.
    pub fn version(&self) -> Result<i32, DatabaseError> {
        let mut error = std::ptr::null_mut();
        let mut version = 0;
        if unsafe { native_framework_sqlite_database_version(self.raw.as_ptr(), &mut version,
            &mut error) } { Ok(version) } else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Query-builder SELECT with projection/selection, no grouping/order/limit in this path.
    pub fn query(&self, table: &[u16], columns: &[&[u16]], selection: Option<&[u16]>,
        arguments: &[&[u16]]) -> Result<Cursor, DatabaseError> {
        self.query_with_nullable_arguments(table, columns, selection,
            &arguments.iter().map(|arg| Some(*arg)).collect::<Vec<_>>())
    }
    /// Original String[] arguments may contain null; the shared SQLiteProgram bindString
    /// boundary, not this client, rejects them if actually evaluated (cache hits do not query).
    pub fn query_with_nullable_arguments(&self, table: &[u16], columns: &[&[u16]],
        selection: Option<&[u16]>, arguments: &[Option<&[u16]>]) -> Result<Cursor, DatabaseError> {
        let mut error = std::ptr::null_mut();
        let table = text(table);
        let columns: Vec<_> = columns.iter().map(|v| text(v)).collect();
        let args: Vec<_> = arguments.iter().map(|v| v.map_or(
            Text { data: std::ptr::null(), length: 0 }, text)).collect();
        let selection = selection.map_or(Text { data: std::ptr::null(), length: 0 }, text);
        let raw = unsafe { native_framework_sqlite_database_query(self.raw.as_ptr(), &table,
            columns.as_ptr(), columns.len(), &selection, args.as_ptr(), args.len(),
            &mut error) };
        NonNull::new(raw).map(Cursor).ok_or_else(|| unsafe { DatabaseError::from_owned(error) })
    }
    /// Closes the database, while an in-use connection survives until its session releases it.
    pub fn close(&self) {
        // This handle owns exactly one SQLiteClosable reference; Drop must not release it twice.
        if !self.released.swap(true, Ordering::AcqRel) {
            unsafe { native_framework_sqlite_database_close(self.raw.as_ptr()); }
        }
    }
}
impl Drop for Database {
    fn drop(&mut self) {
        if self.close_on_drop { self.close(); }
        unsafe { native_framework_sqlite_database_drop(self.raw.as_ptr()); }
    }
}
/// Exclusive SQLiteCursor handle. Moving between threads is allowed, concurrent use is not.
/// Each query operation obtains the destination thread's session from the database owner.
pub struct Cursor(NonNull<c_void>);
unsafe impl Send for Cursor {}
impl Cursor {
    /// Original getType, including the legacy NULL result for an invalid column.
    pub fn field_type(&mut self, column: i32) -> Result<i32, DatabaseError> {
        let mut error = std::ptr::null_mut();
        let mut value = 0;
        if unsafe { native_framework_sqlite_cursor_type(self.0.as_ptr(), column, &mut value,
            &mut error) } { Ok(value) } else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Tests the actual window field type after checking cursor position.
    pub fn is_null(&mut self, column: i32) -> Result<bool, DatabaseError> {
        self.field_type(column).map(|value| value == 0)
    }
    /// Original blob/string-as-blob bytes; SQL NULL differs from a zero-length blob.
    pub fn blob(&mut self, column: i32) -> Result<Option<Vec<u8>>, DatabaseError> {
        let mut value: Option<Vec<u8>> = None;
        let mut error = std::ptr::null_mut();
        unsafe extern "C" fn receive(raw: *mut c_void, data: *const u8, length: usize) -> bool {
            if !data.is_null() {
                let mut bytes = Vec::new();
                if bytes.try_reserve_exact(length).is_err() { return false; }
                bytes.extend_from_slice(std::slice::from_raw_parts(data, length));
                *raw.cast::<Option<Vec<u8>>>() = Some(bytes);
            }
            true
        }
        if unsafe { native_framework_sqlite_cursor_blob(self.0.as_ptr(), column,
            (&mut value as *mut Option<Vec<u8>>).cast(), receive, &mut error) } { Ok(value) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Original String16 conversion or native numeric formatting; no lossy Rust UTF-8 decoding.
    pub fn string(&mut self, column: i32) -> Result<Option<Vec<u16>>, DatabaseError> {
        let mut value: Option<Vec<u16>> = None;
        let mut error = std::ptr::null_mut();
        unsafe extern "C" fn receive(raw: *mut c_void, data: *const u16, length: usize) {
            if !data.is_null() {
                *raw.cast::<Option<Vec<u16>>>() = Some(std::slice::from_raw_parts(data, length).to_vec());
            }
        }
        if unsafe { native_framework_sqlite_cursor_string(self.0.as_ptr(), column,
            (&mut value as *mut Option<Vec<u16>>).cast(), receive, &mut error) } { Ok(value) }
        else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Lazily counts all rows through the original CursorWindow fill operation.
    pub fn count(&mut self) -> Result<i32, DatabaseError> {
        let mut error = std::ptr::null_mut();
        let mut count = 0;
        if unsafe { native_framework_sqlite_cursor_count(self.0.as_ptr(), &mut count,
            &mut error) } { Ok(count) } else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    fn move_impl(&mut self, position: i32, next: bool) -> Result<bool, DatabaseError> {
        let mut error = std::ptr::null_mut();
        let mut moved = false;
        if unsafe { native_framework_sqlite_cursor_move(self.0.as_ptr(), position, next, &mut moved,
            &mut error) } { Ok(moved) } else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Original before-first/after-last and window refill behavior.
    pub fn move_to(&mut self, position: i32) -> Result<bool, DatabaseError> { self.move_impl(position, false) }
    /// Advances one position without retaining a database connection between calls.
    pub fn move_next(&mut self) -> Result<bool, DatabaseError> { self.move_impl(0, true) }
    /// Original getColumnIndexOrThrow; duplicate names resolve to the last column.
    pub fn column_index(&mut self, name: &[u16]) -> Result<i32, DatabaseError> {
        let mut error = std::ptr::null_mut();
        let mut column = 0;
        if unsafe { native_framework_sqlite_cursor_column(self.0.as_ptr(), name.as_ptr(), name.len(),
            &mut column, &mut error) } { Ok(column) } else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Checks the cursor position before the original window long conversion.
    pub fn long(&mut self, column: i32) -> Result<i64, DatabaseError> {
        let mut error = std::ptr::null_mut();
        let mut value = 0;
        if unsafe { native_framework_sqlite_cursor_long(self.0.as_ptr(), column, &mut value,
            &mut error) } { Ok(value) } else { Err(unsafe { DatabaseError::from_owned(error) }) }
    }
    /// Original getInt narrows getLong, rather than rejecting values outside i32.
    pub fn int(&mut self, column: i32) -> Result<i32, DatabaseError> { self.long(column).map(|v| v as i32) }
    /// Releases the window and query bindings; does not close the database.
    pub fn close(&mut self) { unsafe { native_framework_sqlite_cursor_close(self.0.as_ptr()); } }
}
impl Drop for Cursor {
    fn drop(&mut self) { unsafe { native_framework_sqlite_cursor_drop(self.0.as_ptr()); } }
}
