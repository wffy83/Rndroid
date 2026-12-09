// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLiteDatabase's real ContentValues overloads. The map stays in Framework;
//! APPs pass its opaque reference, not a selected-column replacement.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{database::{Database, flags}, database_abi::Text, error::Error, statements::Value};
use crate::native_content_values::{ContentValues, Value as Boxed};
use std::{ffi::c_void, sync::Arc};

fn append(output: &mut Vec<u16>, input: Option<&[u16]>) {
    match input { Some(input) => output.extend_from_slice(input),
        None => output.extend("null".encode_utf16()) }
}
fn bound(value: &Boxed) -> Value<'_> {
    match value { Boxed::Null => Value::Null, Boxed::String(value) => Value::Text(value),
        Boxed::Integer(value) => Value::Integer(i64::from(*value)),
        Boxed::Long(value) => Value::Integer(*value),
        Boxed::Boolean(value) => Value::Integer(i64::from(*value)),
        Boxed::Blob(value) => Value::Blob(value) }
}
impl Database {
    fn insert_content_values(self: &Arc<Self>, table: &[u16], input: &ContentValues)
        -> Result<i64, Error> {
        self.insert_values(table, None, input, 0, true)
    }
    fn insert_values(self: &Arc<Self>, table: &[u16], null_column_hack: Option<&[u16]>,
        input: &ContentValues, conflict: i32, catch_sql: bool) -> Result<i64, Error> {
        let result = self.with_reference(|| {
            let entries = input.entries();
            let conflicts = ["", " OR ROLLBACK ", " OR ABORT ", " OR FAIL ", " OR IGNORE ", " OR REPLACE "];
            let clause = conflicts.get(conflict as usize).ok_or_else(||
                Error::Original(native_throwable_sdk::array_index_out_of_bounds(conflict)))?;
            let mut sql: Vec<u16> = "INSERT".to_utf16_vec();
            sql.extend(clause.encode_utf16());
            sql.extend(" INTO ".encode_utf16());
            sql.extend_from_slice(table);
            sql.push(40);
            let mut args = Vec::new();
            for (index, (name, value)) in entries.iter().enumerate() {
                if index != 0 { sql.push(44); }
                append(&mut sql, name.as_deref());
                args.push(bound(value));
            }
            if args.is_empty() {
                append(&mut sql, null_column_hack);
                sql.extend(") VALUES (NULL".encode_utf16());
            } else {
                sql.extend(") VALUES (".encode_utf16());
                for index in 0..args.len() { if index != 0 { sql.push(44); } sql.push(63); }
            }
            sql.push(41);
            let info = self.session()?.prepare(&sql, flags(false))?;
            self.session()?.inserted_id(&sql, &args, flags(info.readonly))
        });
        match result {
            Err(error) if catch_sql && error.is_sqlite() => {
                // Log.e happens inside SQLiteDatabase.insert's SQLException-only catch.
                // Construct/retain the same SQL Throwable at this real exception boundary;
                // formatter failure propagates, and is never converted into rowId=-1.
                let original = error.into_cursor_failure().original;
                let mut message: Vec<u16> = "Error inserting ".to_utf16_vec();
                message.extend(input.string_representation().map_err(Error::Original)?);
                let readout = native_throwable_sdk::borrowed_readout(&original).ok_or_else(||
                    Error::Original(original.clone()))?;
                unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
                    &"SQLiteDatabase".to_utf16_vec(), &message, readout) }
                    .map_err(|failure| Error::Original(
                        crate::native_log_output::LogPrintFailure::into_callback_failure(failure)))?;
                Ok(-1)
            },
            result => result,
        }
    }
    fn update_content_values(self: &Arc<Self>, table: &[u16], input: &ContentValues,
        selection: Option<&[u16]>, where_args: &[Value<'_>]) -> Result<i32, Error> {
        let entries = input.entries();
        if entries.is_empty() {
            return Err(Error::Original(native_throwable_sdk::illegal_argument_message(
                Some(&"Empty values".to_utf16_vec()))));
        }
        self.with_reference(|| {
            let mut sql: Vec<u16> = "UPDATE ".to_utf16_vec();
            sql.extend_from_slice(table);
            sql.extend(" SET ".encode_utf16());
            let mut args = Vec::new();
            for (index, (name, value)) in entries.iter().enumerate() {
                if index != 0 { sql.push(44); }
                append(&mut sql, name.as_deref());
                sql.extend("=?".encode_utf16());
                args.push(bound(value));
            }
            args.extend_from_slice(where_args);
            if let Some(selection) = selection.filter(|selection| !selection.is_empty()) {
                sql.extend(" WHERE ".encode_utf16());
                sql.extend_from_slice(selection);
            }
            while sql.last().map_or(false, |unit| *unit <= 32) { sql.pop(); }
            let info = self.session()?.prepare(&sql, flags(false))?;
            self.session()?.changed_rows(&sql, &args, flags(info.readonly))
        })
    }
}
unsafe fn text<'a>(value: &Text) -> Option<&'a [u16]> {
    if value.data.is_null() { None } else {
        Some(std::slice::from_raw_parts(value.data, value.length))
    }
}
/// Original insert/replace including its nullable empty-map column hack.
/// # Safety
/// Same live Database and ContentValues owner capabilities, borrowed strings and writable outputs.
// API: M:android.database.sqlite.SQLiteDatabase#replace(String,String,android.content.ContentValues), M:android.database.sqlite.SQLiteDatabase#insertWithOnConflict(String,String,android.content.ContentValues,int)
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_database_insert_values(raw: *const c_void,
    table: *const Text, null_column_hack: *const Text, values: *const native_content_values_abi::Reference,
    conflict: i32, catch_sql: bool, rowid: *mut i64, error: *mut *mut c_void) -> bool {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    let values = ContentValues::from_reference(&*values);
    match database.insert_values(text(&*table).expect("actual nonnull table"),
        text(&*null_column_hack), &values, conflict, catch_sql) {
        Ok(value) => { *rowid = value; true }, Err(failure) => { *error = failure.into_handle(); false },
    }
}
/// Original insert(table,null,ContentValues), adopting the same owner-issued map.
/// # Safety
/// Database, map capability, table units and writable outputs remain live synchronously.
// API: M:android.database.sqlite.SQLiteDatabase#insert(String,String,android.content.ContentValues)
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_database_insert_content_values(raw: *const c_void,
    table: *const Text, values: *const native_content_values_abi::Reference,
    rowid: *mut i64, error: *mut *mut c_void) -> bool {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    let values = ContentValues::from_reference(&*values);
    match database.insert_content_values(text(&*table).expect("actual nonnull table"), &values) {
        Ok(value) => { *rowid = value; true },
        Err(failure) => { *error = failure.into_handle(); false },
    }
}
/// Original update(table,ContentValues,where,args), keeping all map entries and bind order.
/// # Safety
/// Same live capability contract; nullable argument Strings are borrowed until return.
// API: M:android.database.sqlite.SQLiteDatabase#update(String,android.content.ContentValues,String,String[])
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_database_update_content_values(raw: *const c_void,
    table: *const Text, values: *const native_content_values_abi::Reference, selection: *const Text,
    arguments: *const Text, count: usize, changed: *mut i32, error: *mut *mut c_void) -> bool {
    Arc::increment_strong_count(raw.cast::<Database>());
    let database = Arc::from_raw(raw.cast::<Database>());
    let values = ContentValues::from_reference(&*values);
    let arguments = if count == 0 { &[] } else { std::slice::from_raw_parts(arguments, count) };
    let arguments: Vec<_> = arguments.iter().map(|argument|
        text(argument).map_or(Value::Null, Value::Text)).collect();
    match database.update_content_values(text(&*table).expect("actual nonnull table"), &values,
        text(&*selection), &arguments) {
        Ok(value) => { *changed = value; true },
        Err(failure) => { *error = failure.into_handle(); false },
    }
}
