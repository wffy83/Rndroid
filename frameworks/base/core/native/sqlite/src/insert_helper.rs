// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DatabaseUtils.InsertHelper, owned once by Framework, not by a Provider APP.
//! Only the actually published ContentValues value kinds are admitted by this SDK.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{cursor::Cursor, database::Database, database_abi::Text, error::Error,
    statement::{Argument, Statement}};
use crate::native_content_values::{ContentValues, Value};
use std::{ffi::c_void, sync::{Arc, Mutex}};

#[derive(Default)]
struct Fields {
    columns: Option<Vec<(Option<Vec<u16>>, i32)>>,
    insert_sql: Option<Vec<u16>>,
    insert: Option<Arc<Statement>>,
    replace: Option<Arc<Statement>>,
}
struct InsertHelper { fields: Mutex<Fields>, table: Vec<u16>, database: Arc<Database> }
fn append(output: &mut Vec<u16>, input: Option<&[u16]>) {
    match input { Some(input) => output.extend_from_slice(input), None => output.extend("null".encode_utf16()) }
}
impl InsertHelper {
    fn build_sql(&self) -> Result<(), Error> {
        let mut sql: Vec<u16> = "INSERT INTO ".to_utf16_vec();
        sql.extend_from_slice(&self.table);
        sql.extend(" (".encode_utf16());
        let mut values: Vec<u16> = "VALUES (".to_utf16_vec();
        let mut query: Vec<u16> = "PRAGMA table_info(".to_utf16_vec();
        query.extend_from_slice(&self.table);
        query.push(41);
        let mut cursor = Cursor::raw_query(self.database.clone(), &query, &[])?;
        let result = (|| -> Result<(), Error> {
            let capacity = cursor.count()?;
            let mut columns = Vec::new();
            columns.try_reserve(capacity.max(0) as usize).map_err(|_| Error::Original(
                native_throwable_sdk::out_of_memory_failure()))?;
            let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .columns.replace(columns);
            drop(old);
            let mut index = 1i32;
            while cursor.next()? {
                let name = cursor.string(1)?;
                let default = cursor.string(4)?;
                {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let columns = fields.columns.as_mut().expect("columns published before cursor loop");
                    if let Some(entry) = columns.iter_mut().find(|entry| entry.0 == name) { entry.1 = index; }
                    else { columns.push((name.clone(), index)); }
                }
                sql.push(39);
                append(&mut sql, name.as_deref());
                sql.push(39);
                if let Some(default) = default {
                    values.extend("COALESCE(?, ".encode_utf16());
                    values.extend(default);
                    values.push(41);
                } else { values.push(63); }
                sql.extend(if index == cursor.count()? { ") " } else { ", " }.encode_utf16());
                values.extend(if index == cursor.count()? { ");" } else { ", " }.encode_utf16());
                index = index.wrapping_add(1);
            }
            Ok(())
        })();
        cursor.close();
        result?;
        sql.extend(values);
        let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert_sql.replace(sql);
        drop(old);
        Ok(())
    }
    fn statement(&self, replace: bool) -> Result<Arc<Statement>, Error> {
        let statement = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if replace { fields.replace.clone() } else { fields.insert.clone() }
        };
        if let Some(statement) = statement { return Ok(statement); }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert_sql.is_none() {
            self.build_sql()?;
        }
        let sql = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert_sql.clone().expect("buildSQL completed");
        let sql = if replace {
            let mut replacement: Vec<u16> = "INSERT OR REPLACE".to_utf16_vec();
            replacement.extend_from_slice(&sql[6..]);
            replacement
        } else { sql };
        let statement = self.database.with_reference(|| Statement::compile(self.database.clone(), &sql))?;
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if replace { fields.replace.replace(statement.clone()) } else { fields.insert.replace(statement.clone()) }
        };
        drop(old);
        Ok(statement)
    }
    fn column_index(&self, key: Option<&[u16]>) -> Result<i32, Error> {
        // getColumnIndex always gets the INSERT statement, including on the replace path.
        self.statement(false)?;
        let index = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .columns.as_ref().and_then(|columns| columns.iter().find(|entry| entry.0.as_deref() == key))
            .map(|entry| entry.1);
        index.ok_or_else(|| {
            let mut message: Vec<u16> = "column '".to_utf16_vec();
            append(&mut message, key);
            message.extend("' is invalid".encode_utf16());
            Error::Original(native_throwable_sdk::illegal_argument_message(Some(&message)))
        })
    }
    fn insert(&self, input: &ContentValues, replace: bool) -> Result<i64, Error> {
        self.database.begin_non_exclusive()?;
        let result = (|| -> Result<i64, Error> {
            let statement = self.statement(replace)?;
            statement.clear();
            for (key, value) in input.entries() {
                let index = self.column_index(key.as_deref())?;
                let value = match value { Value::Null => Argument::Null, Value::String(value) => Argument::Text(Arc::new(value)),
                    Value::Integer(value) => Argument::Integer(i64::from(value)), Value::Long(value) => Argument::Integer(value),
                    Value::Boolean(value) => Argument::Integer(i64::from(value)),
                    Value::Blob(value) => Argument::Blob(value) };
                statement.bind(index, value)?;
            }
            let rowid = statement.insert()?;
            self.database.successful()?;
            Ok(rowid)
        })();
        let result = match result {
            Err(error) if error.is_sqlite() => {
                let mut message: Vec<u16> = "Error inserting ".to_utf16_vec();
                message.extend(input.string_representation().map_err(Error::Original)?);
                message.extend(" into table  ".encode_utf16());
                message.extend_from_slice(&self.table);
                log_sql_exception(error, &message).map(|()| -1)
            },
            result => result,
        };
        // Original Java finally: failure ending the transaction replaces any prior result.
        self.database.end()?;
        result
    }
}
fn log_sql_exception(error: Error, message: &[u16]) -> Result<(), Error> {
    let original = error.into_cursor_failure().original;
    let readout = native_throwable_sdk::borrowed_readout(&original)
        .ok_or_else(|| Error::Original(original.clone()))?;
    unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
        &"DatabaseUtils".to_utf16_vec(), message, readout) }
        .map_err(|error| Error::Original(crate::native_log_output::LogPrintFailure::into_callback_failure(error)))?;
    Ok(())
}
/// Original lazy InsertHelper constructor. No SQL or transaction executes here.
/// # Safety
/// Live same-owner Database and borrowed nonnull table String; transfers one helper handle.
// API: C:android.database.DatabaseUtils.InsertHelper#<init>(android.database.sqlite.SQLiteDatabase,String)
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_insert_helper_new(database: *const c_void,
    table: *const Text) -> *mut c_void {
    Arc::increment_strong_count(database.cast::<Database>());
    let database = Arc::from_raw(database.cast::<Database>());
    let table = std::slice::from_raw_parts((*table).data, (*table).length).to_vec();
    Box::into_raw(Box::new(InsertHelper { fields: Mutex::new(Fields::default()), table, database })).cast()
}
/// Original insert/replace, with unchanged SQL-only catch and transaction finally.
/// # Safety
/// Live helper and owner-issued ContentValues capability; synchronous writable outputs.
// API: M:android.database.DatabaseUtils.InsertHelper#insert(android.content.ContentValues)
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_insert_helper_insert(helper: *mut c_void,
    values: *const native_content_values_abi::Reference, replace: bool,
    rowid: *mut i64, error: *mut *mut c_void) -> bool {
    let input = ContentValues::from_reference(&*values);
    match (*helper.cast::<InsertHelper>()).insert(&input, replace) {
        Ok(value) => { *rowid = value; true }, Err(failure) => { *error = failure.into_handle(); false },
    }
}
/// Retires this language handle. Original helper fields/statement bindings retire before Database.
/// # Safety
/// Exactly one helper handle from the matching constructor, no concurrent SDK call.
// API: C:android.database.DatabaseUtils.InsertHelper#<init>(android.database.sqlite.SQLiteDatabase,String)
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_insert_helper_drop(helper: *mut c_void) {
    drop(Box::from_raw(helper.cast::<InsertHelper>()));
}
