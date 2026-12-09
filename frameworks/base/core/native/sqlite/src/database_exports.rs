// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow owner-specific database and cursor ABI; state never crosses the DSO boundary.
use std::{ffi::c_void, sync::Arc};
use super::{cursor::Cursor, database::Database, database_abi::Text};
use super::{bind_abi::BindArg, statements::{self, Value}};
unsafe fn text<'a>(value: &Text) -> Option<&'a [u16]> {
    if value.data.is_null() { None } else { Some(std::slice::from_raw_parts(value.data, value.length)) }
}
unsafe fn texts<'a>(raw: *const Text, count: usize) -> Vec<Option<&'a [u16]>> {
    if count == 0 { Vec::new() } else { std::slice::from_raw_parts(raw, count).iter().map(|s| text(s)).collect() }
}
/// # Safety
/// Live database, non-null table/column names and borrowed values of kind null/integer/text only.
/// All arrays and writable result/error outputs live through this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_insert_text_integer(raw: *const c_void,
    table: *const Text, columns: *const Text, args: *const BindArg, count: usize,
    rowid: *mut i64, error: *mut *mut c_void) -> bool {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    let result = statements::decode(args, count).and_then(|args| database.insert_text_integer(
        text(&*table).unwrap(), texts(columns, count).into_iter().map(Option::unwrap).zip(args).collect()));
    match result { Ok(value) => { *rowid = value; true }, Err(e) => { *error = e.into_handle(); false } }
}
// These are the original Database methods, with the same shared per-thread SQLiteSession.
// No transaction state or raw BEGIN/COMMIT SQL is moved into a client or business owner.
macro_rules! transaction_export {
    ($name:ident, $method:ident) => {
        /// # Safety
        /// Live database and writable error output, called on the transaction's owning thread.
        #[no_mangle]
        pub unsafe extern "C" fn $name(raw: *const c_void, error: *mut *mut c_void) -> bool {
            Arc::increment_strong_count(raw.cast::<Database>());
            let database = Arc::from_raw(raw.cast::<Database>());
            match database.$method() { Ok(()) => true, Err(e) => { *error = e.into_handle(); false } }
        }
    };
}
transaction_export!(native_framework_sqlite_database_begin_exclusive, begin_exclusive);
transaction_export!(native_framework_sqlite_database_transaction_successful, successful);
transaction_export!(native_framework_sqlite_database_end_transaction, end);
/// Original execSQL(String,Object[]) for the admitted Provider bound DML statements.
/// # Safety
/// Same live Database and borrowed sql/value payloads, no ATTACH/raw transaction SQL.
// API: M:android.database.sqlite.SQLiteDatabase#execSQL(String,Object[])
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_exec_sql(raw: *const c_void,
    sql: *const Text, arguments: *const BindArg, count: usize, error: *mut *mut c_void) -> bool {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    let result = statements::decode(arguments, count)
        .and_then(|arguments| database.exec_sql(text(&*sql).expect("actual nonnull SQL"), &arguments));
    match result { Ok(()) => true, Err(failure) => { *error = failure.into_handle(); false } }
}
/// DatabaseUtils.longForQuery: compile, bind strings backwards, execute and close in finally.
/// # Safety
/// Same live Database, borrowed query/nullable String array and synchronous writable outputs.
// API: M:android.database.DatabaseUtils#longForQuery(android.database.sqlite.SQLiteDatabase,String,String[])
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_long_for_query(raw: *const c_void,
    query: *const Text, arguments: *const Text, count: usize, output: *mut i64,
    error: *mut *mut c_void) -> bool {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    match database.long_for_query(text(&*query).expect("actual nonnull query"), &texts(arguments, count)) {
        Ok(value) => { *output = value; true }, Err(failure) => { *error = failure.into_handle(); false },
    }
}
/// # Safety
/// Live database, non-null table and borrowed selection/nullable string argument array.
/// The changed-row/error outputs are writable for this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_delete(raw: *const c_void,
    table: *const Text, selection: *const Text, args: *const Text, count: usize,
    changed: *mut i32, error: *mut *mut c_void) -> bool {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    let args: Vec<_> = texts(args, count).into_iter()
        .map(|value| value.map_or(Value::Null, Value::Text)).collect();
    match database.delete(text(&*table).unwrap(), text(&*selection), &args) {
        Ok(value) => { *changed = value; true }, Err(e) => { *error = e.into_handle(); false }
    }
}
/// # Safety
/// Live database, non-null table/column names and equal-sized borrowed column/value arrays.
/// Outputs are writable; values and bind payloads live until this synchronous call returns.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_framework_sqlite_database_insert_ignore(raw: *const c_void,
    table: *const Text, columns: *const Text, args: *const BindArg, count: usize,
    rowid: *mut i64, error: *mut *mut c_void) -> bool {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    let result = statements::decode(args, count).and_then(|args| database.insert_ignore(
        text(&*table).unwrap(), texts(columns, count).into_iter().map(Option::unwrap).zip(args).collect()));
    match result { Ok(value) => { *rowid = value; true }, Err(e) => { *error = e.into_handle(); false } }
}
/// # Safety
/// Live database and synchronous table/column/value/selection arrays. No null column names.
/// Selection arguments are nullable UTF-16 strings. Writable changed/error outputs.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_framework_sqlite_database_update(raw: *const c_void,
    table: *const Text, columns: *const Text, args: *const BindArg, count: usize,
    selection: *const Text, where_args: *const Text, where_count: usize,
    changed: *mut i32, error: *mut *mut c_void) -> bool {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    let result = statements::decode(args, count).and_then(|args| database.update(
        text(&*table).unwrap(), texts(columns, count).into_iter().map(Option::unwrap).zip(args).collect(),
        text(&*selection), texts(where_args, where_count).into_iter()
            .map(|value| value.map_or(Value::Null, Value::Text)).collect()));
    match result { Ok(value) => { *changed = value; true }, Err(e) => { *error = e.into_handle(); false } }
}
/// # Safety
/// Borrowed path and error storage; returns an owned database reference, not an OpenHelper.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_open(path: *const u16, length: usize,
    wal: i32, idle_ms: i64, readonly: bool, error: *mut *mut c_void) -> *const c_void {
    match Database::open(std::slice::from_raw_parts(path, length), wal, idle_ms, readonly) {
        Ok(value) => Arc::into_raw(value).cast(),
        Err(e) => { *error = e.into_handle(); std::ptr::null() }
    }
}
/// # Safety
/// Live database object, including an explicitly closed object.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_readonly(raw: *const c_void) -> bool {
    (*raw.cast::<Database>()).is_readonly()
}
/// # Safety
/// Live database object; reads the original pool field under its database lock.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_is_open(raw: *const c_void) -> bool {
    (*raw.cast::<Database>()).is_open()
}
/// Original getPath reads the same configuration under mLock, including after close.
/// # Safety
/// The owner-issued Database, writable error output and sink context live through RETURN.
/// The synchronous sink copies all borrowed UTF-16 units; false means allocation failure.
// API: M:android.database.sqlite.SQLiteDatabase#getPath()
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_get_path(raw: *const c_void,
    context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
    error: *mut *mut c_void) -> bool {
    // Native object retention does not acquire a SQLiteClosable reference or require open.
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    let result = database.path().and_then(|path| {
        if receive(context, path.as_ptr(), path.len()) { Ok(()) }
        else { Err(super::error::Error::Original(native_throwable_sdk::out_of_memory_failure())) }
    });
    match result {
        Ok(()) => true,
        Err(original) => { error.write(original.into_handle()); false },
    }
}
/// # Safety
/// Live database and writable version/error storage.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_version(raw: *const c_void, version: *mut i32,
    error: *mut *mut c_void) -> bool {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    match database.version() {
        Ok(value) => { *version = value; true }, Err(e) => { *error = e.into_handle(); false }
    }
}
/// # Safety
/// Live database reference. Close affects future acquisition; active leases survive to release.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_close(raw: *const c_void) {
    (*raw.cast::<Database>()).close();
}
/// # Safety
/// Consumes one database reference.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_drop(raw: *const c_void) {
    drop(Arc::from_raw(raw.cast::<Database>()));
}
/// # Safety
/// Live borrowed database; returns another object-lifetime reference, not a SQLiteClosable use.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_retain(raw: *const c_void) {
    Arc::increment_strong_count(raw.cast::<Database>());
}
/// # Safety
/// Live database and borrowed helper CREATE/DROP/ALTER/PRAGMA SQL, with writable error storage.
/// This is the admitted schema callback path, not an arbitrary execSQL/ATTACH interface.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_schema(raw: *const c_void,
    sql: *const u16, length: usize, error: *mut *mut c_void) -> bool {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    match database.execute_schema(std::slice::from_raw_parts(sql, length)) {
        Ok(()) => true, Err(e) => { *error = e.into_handle(); false }
    }
}
/// # Safety
/// Live database, non-null table, borrowed text arrays/selection and error storage.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_query(raw: *const c_void,
    table: *const Text, columns: *const Text, column_count: usize, selection: *const Text,
    args: *const Text, arg_count: usize, error: *mut *mut c_void) -> *mut c_void {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    let result = database.with_reference(|| Cursor::query(database.clone(), text(&*table).unwrap(),
        &texts(columns, column_count), text(&*selection), &texts(args, arg_count)));
    match result { Ok(cursor) => Box::into_raw(Box::new(cursor)).cast(),
        Err(e) => { *error = e.into_handle(); std::ptr::null_mut() } }
}
/// The selected original query overload with null groupBy/having and its original sortOrder.
/// # Safety
/// Live original Database and synchronous borrowed UTF-16 inputs; output receives one owned
/// original Cursor SDK reference. The failure return transfers its original Throwable.
#[cfg(target_os = "android")]
// API: M:android.database.sqlite.SQLiteDatabase#query(String,String[],String,String[],String,String,String), M:android.database.sqlite.SQLiteDatabase#query(boolean,String,String[],String,String[],String,String,String,String)
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_query_cursor_sdk(raw: *const c_void, distinct: bool,
    table: *const Text, columns: *const Text, column_count: usize, selection: *const Text,
    args: *const Text, arg_count: usize, order: *const Text,
    output: *mut native_database_cursor_abi::CursorReference) -> native_database_cursor_abi::Failure {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    let result = super::public_cursor::SqlCursor::query_distinct(database, distinct, text(&*table).unwrap(),
        &texts(columns, column_count), text(&*selection), &texts(args, arg_count), text(&*order));
    match result {
        Ok(cursor) => { *output = crate::native_database_cursor::sdk_reference(cursor);
            native_database_cursor_abi::Failure::success() },
        Err(error) => crate::native_database_cursor::sdk_failure(error),
    }
}
/// Original rawQuery with its default SQLiteCursor, not a materialized row vector.
/// # Safety
/// Live Database, nonnull query and borrowed argument Strings. Output transfers a Cursor lease.
// API: M:android.database.sqlite.SQLiteDatabase#rawQuery(String,String[])
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_raw_query_sdk(raw: *const c_void,
    query: *const Text, arguments: *const Text, count: usize,
    output: *mut native_database_cursor_abi::CursorReference) -> native_database_cursor_abi::Failure {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    match super::public_cursor::SqlCursor::raw_query(database, text(&*query).expect("actual nonnull query"),
        &texts(arguments, count)) {
        Ok(cursor) => { *output = crate::native_database_cursor::sdk_reference(cursor);
            native_database_cursor_abi::Failure::success() },
        Err(error) => crate::native_database_cursor::sdk_failure(error),
    }
}
/// # Safety
/// Unique cursor and writable count/error storage.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_framework_sqlite_cursor_count(raw: *mut c_void, count: *mut i32,
    error: *mut *mut c_void) -> bool {
    match (*raw.cast::<Cursor>()).count() {
        Ok(value) => { *count = value; true }, Err(e) => { *error = e.into_handle(); false }
    }
}
/// # Safety
/// Unique cursor, writable moved/error storage; next=true uses the original moveToNext.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_cursor_move(raw: *mut c_void, position: i32, next: bool,
    moved: *mut bool, error: *mut *mut c_void) -> bool {
    let cursor = &mut *raw.cast::<Cursor>();
    match if next { cursor.next() } else { cursor.move_to(position) } {
        Ok(value) => { *moved = value; true }, Err(e) => { *error = e.into_handle(); false }
    }
}
/// # Safety
/// Unique cursor, borrowed UTF-16 column name and writable result/error storage.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_framework_sqlite_cursor_column(raw: *mut c_void, name: *const u16,
    length: usize, column: *mut i32, error: *mut *mut c_void) -> bool {
    match (*raw.cast::<Cursor>()).column_index(std::slice::from_raw_parts(name, length)) {
        Ok(value) => { *column = value; true }, Err(e) => { *error = e.into_handle(); false }
    }
}
/// # Safety
/// Unique cursor and writable value/error storage.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_framework_sqlite_cursor_long(raw: *mut c_void, column: i32,
    value: *mut i64, error: *mut *mut c_void) -> bool {
    match (*raw.cast::<Cursor>()).long(column) {
        Ok(result) => { *value = result; true }, Err(e) => { *error = e.into_handle(); false }
    }
}
/// # Safety
/// Exclusive live cursor and writable outputs; invalid column retains CursorWindow's NULL type.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_framework_sqlite_cursor_type(raw: *mut c_void, column: i32,
    field_type: *mut i32, error: *mut *mut c_void) -> bool {
    match (*raw.cast::<Cursor>()).field_type(column) {
        Ok(value) => { *field_type = value; true }, Err(e) => { *error = e.into_handle(); false }
    }
}
/// # Safety
/// Exclusive cursor, writable error output and synchronous byte sink. Null means SQL NULL.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_framework_sqlite_cursor_blob(raw: *mut c_void, column: i32,
    context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool,
    error: *mut *mut c_void) -> bool {
    match (*raw.cast::<Cursor>()).blob(column) {
        Ok(value) => {
            let (data, length) = value.as_ref().map_or((std::ptr::null(), 0), |v| (v.as_ptr(), v.len()));
            if receive(context, data, length) { true } else {
                *error = super::error::Error::Sqlite { code: 0,
                    message: "Native could not create new byte[]".to_owned() }.into_handle();
                false
            }
        }
        Err(e) => { *error = e.into_handle(); false }
    }
}
/// # Safety
/// Exclusive cursor, writable error output and synchronous UTF-16 sink. Null means SQL NULL.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_cursor_string(raw: *mut c_void, column: i32,
    context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u16, usize),
    error: *mut *mut c_void) -> bool {
    match (*raw.cast::<Cursor>()).string(column) {
        Ok(value) => {
            let (data, length) = value.as_ref().map_or((std::ptr::null(), 0), |v| (v.as_ptr(), v.len()));
            receive(context, data, length);
            true
        }
        Err(e) => { *error = e.into_handle(); false }
    }
}
/// # Safety
/// Unique live cursor; leaves the closed object's metadata available.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_cursor_close(raw: *mut c_void) {
    (*raw.cast::<Cursor>()).close();
}
/// # Safety
/// Consumes the unique cursor.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_cursor_drop(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<Cursor>()));
}
