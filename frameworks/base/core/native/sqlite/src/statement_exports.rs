// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SQLiteStatement API over the existing shared SQLiteProgram owner.
use super::{database::Database, database_abi::Text, error::Error, statement::{Argument, Statement}};
use std::{ffi::c_void, sync::Arc};

/// Original compileStatement with the database's real per-thread Session.
/// # Safety
/// Database is live, SQL is a borrowed non-null String and error output is writable.
// API: M:android.database.sqlite.SQLiteDatabase#compileStatement(String)
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_database_compile_statement(raw: *const c_void,
    sql: *const Text, error: *mut *mut c_void) -> *const c_void {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    let sql = &*sql;
    let result = database.with_reference(|| Statement::compile(database.clone(),
        std::slice::from_raw_parts(sql.data, sql.length)));
    match result { Ok(statement) => Arc::into_raw(statement).cast(),
        Err(original) => { error.write(original.into_handle()); std::ptr::null() }, }
}
/// Original bindNull/bindLong/bindString on the same Statement argument array.
/// # Safety
/// Statement is live; kind is 0=null/1=long/2=String. Borrowed text and error live until return.
// API: M:android.database.sqlite.SQLiteProgram#bindNull(int), M:android.database.sqlite.SQLiteProgram#bindLong(int,long), M:android.database.sqlite.SQLiteProgram#bindString(int,String)
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_statement_bind(raw: *const c_void, index: i32,
    kind: i32, number: i64, text: *const Text, error: *mut *mut c_void) -> bool {
    let value = (|| {
        match kind {
            0 => Ok(Argument::Null), 1 => Ok(Argument::Integer(number)),
            2 => {
                let text = &*text;
                if text.data.is_null() {
                    return Err(Error::Original(native_throwable_sdk::illegal_argument_message(Some(
                        &"the bind value at index ".encode_utf16().chain(index.to_string().encode_utf16())
                            .chain(" is null".encode_utf16()).collect::<Vec<_>>()))));
                }
                let mut value = Vec::new();
                value.try_reserve_exact(text.length).map_err(|_| Error::Original(
                    native_throwable_sdk::out_of_memory_failure()))?;
                value.extend_from_slice(std::slice::from_raw_parts(text.data, text.length));
                Ok(Argument::Text(Arc::new(value)))
            }
            _ => unreachable!("paired SQLiteProgram bind kind"),
        }
    })().and_then(|value| (*raw.cast::<Statement>()).bind(index, value));
    match value { Ok(()) => true, Err(original) => { error.write(original.into_handle()); false } }
}
/// Original simpleQueryForLong/executeInsert with original Done/Constraint errors.
/// # Safety
/// Statement and writable output/error are live throughout the synchronous execution.
// API: M:android.database.sqlite.SQLiteStatement#simpleQueryForLong(), M:android.database.sqlite.SQLiteStatement#executeInsert()
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_statement_execute_long(raw: *const c_void,
    insert: bool, output: *mut i64, error: *mut *mut c_void) -> bool {
    let statement = &*raw.cast::<Statement>();
    match if insert { statement.insert() } else { statement.integer() } {
        Ok(value) => { output.write(value); true },
        Err(original) => { error.write(original.into_handle()); false },
    }
}
/// Original SQLiteClosable.close, followed separately by final SDK object retirement.
/// # Safety
/// Statement is an owned compileStatement result. release_only transfers its final object
/// reference once; ordinary close keeps that allocation alive for subsequent API errors.
// API: M:android.database.sqlite.SQLiteClosable#close()
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_statement_close_owned(raw: *const c_void, release_only: bool) {
    if release_only { drop(Arc::from_raw(raw.cast::<Statement>())); }
    else { (*raw.cast::<Statement>()).close(); }
}
