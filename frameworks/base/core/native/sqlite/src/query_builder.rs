// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SQLiteQueryBuilder state for UserProvider and CalendarProvider queries.
//! The aggregation Pattern stays one Frame class field; Regex peers stay in core-oj.
#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use crate::native_build_time;

#[cfg(native_framework_libcore)]
use crate::native_core_oj;
#[cfg(not(native_framework_libcore))]
use native_framework::native_core_oj;
use native_core_oj::native_regex_sdk_owner::CompiledPattern;
use native_utf16::EncodeUtf16 as _;
use super::{database::{Database, flags}, public_cursor::SqlCursor};
use crate::native_database_cursor::contract::{CrossProcessCursor, CursorFailure};
use native_handler_runtime::CallbackFailure;
use crate::native_sqlite_query_builder_abi as abi;
use once_cell::sync::Lazy;
use std::{ffi::c_void, sync::Arc};

static AGGREGATION: Lazy<Result<Arc<CompiledPattern>, CallbackFailure>> = Lazy::new(|| {
    let value: Vec<u16> = "(?i)(AVG|COUNT|MAX|MIN|SUM|TOTAL|GROUP_CONCAT)\\((.+)\\)".to_utf16_vec();
    CompiledPattern::compile(Some(&value)).map_err(|(_, failure)| failure)
});
struct Builder {
    tables: Option<Vec<u16>>,
    projection: Option<Vec<(Option<Vec<u16>>, Option<Vec<u16>>)>>,
    where_clause: Option<Vec<u16>>,
    strict: bool,
    strict_columns: bool,
    strict_grammar: bool,
}
fn append(output: &mut Vec<u16>, value: &str) { output.extend(value.encode_utf16()); }
fn nullable(output: &mut Vec<u16>, value: Option<&[u16]>) {
    match value { Some(value) => output.extend_from_slice(value), None => append(output, "null") }
}
fn invalid_column(value: Option<&[u16]>) -> CallbackFailure {
    let mut message: Vec<u16> = "Invalid column ".to_utf16_vec();
    nullable(&mut message, value);
    native_throwable_sdk::illegal_argument_message(Some(&message))
}
impl Builder {
    fn delete(&self, database: Option<Arc<Database>>, selection: Option<&[u16]>,
        arguments: Option<&[Option<Vec<u16>>]>) -> Result<i32, CursorFailure> {
        let table = self.tables.as_deref().ok_or_else(|| CursorFailure::original(
            native_throwable_sdk::null_pointer_message(Some(&"No tables defined".to_utf16_vec()))))?;
        let database = database.ok_or_else(|| CursorFailure::original(
            native_throwable_sdk::null_pointer_message(Some(&"No database defined".to_utf16_vec()))))?;
        // SQLiteDatabase.findEditTable retains its original space/comma precedence.
        if table.is_empty() { return Err(CursorFailure::original(native_throwable_sdk::illegal_state_message(
            Some(&"Invalid tables".to_utf16_vec())))); }
        let space = table.iter().position(|unit| *unit == 32);
        let comma = table.iter().position(|unit| *unit == 44);
        let end = if space.map_or(false, |space| space > 0 && comma.map_or(true, |comma| space < comma)) {
            space.unwrap()
        } else if comma.map_or(false, |comma| comma > 0 && space.map_or(true, |space| comma < space)) {
            comma.unwrap()
        } else { table.len() };
        let build = |selection| {
            let mut sql: Vec<u16> = "DELETE FROM ".to_utf16_vec();
            sql.extend_from_slice(&table[..end]);
            if let Some(selection) = self.where_clause(selection).filter(|value| !value.is_empty()) {
                append(&mut sql, " WHERE "); sql.extend(selection);
            }
            sql
        };
        let unwrapped = build(selection);
        if self.strict_grammar && selection.map_or(false, |selection| !selection.is_empty()) {
            return Err(CursorFailure::original(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "SQLiteQueryBuilder strict delete grammar is not paired"))));
        }
        let sql = if self.strict {
            database.session().and_then(|session| session.prepare(&unwrapped, flags(true)))
                .map_err(super::error::Error::into_cursor_failure)?;
            let wrapped = selection.map(|selection| if selection.is_empty() { Vec::new() } else {
                let mut value = vec![40]; value.extend_from_slice(selection); value.push(41); value });
            build(wrapped.as_deref())
        } else { unwrapped };
        if crate::native_log_output::is_loggable("SQLiteQueryBuilder", 3) {
            let mut message = sql.clone();
            if native_build_time::is_debuggable().map_err(|error| CursorFailure::original(CallbackFailure::new(error)))? {
                append(&mut message, " with args ");
                if let Some(arguments) = arguments {
                    message.push(91);
                    for (index, value) in arguments.iter().enumerate() {
                        if index != 0 { append(&mut message, ", "); } nullable(&mut message, value.as_deref());
                    }
                    message.push(93);
                } else { append(&mut message, "null"); }
            }
            crate::native_log_output::record_utf16(crate::native_log_output::MAIN, 3,
                &"SQLiteQueryBuilder".to_utf16_vec(), &message);
        }
        // DatabaseUtils.executeUpdateDelete compiles, binds in ascending order (null is
        // bindNull, unlike bindAllArgsAsStrings), executes and closes in finally.
        let statement = database.with_reference(|| super::statement::Statement::compile(database.clone(), &sql))
            .map_err(super::error::Error::into_cursor_failure)?;
        let result = (|| {
            for (index, value) in arguments.unwrap_or(&[]).iter().enumerate() {
                statement.bind(index as i32 + 1, value.as_ref().map_or(super::statement::Argument::Null,
                    |value| super::statement::Argument::Text(Arc::new(value.clone()))))?;
            }
            statement.changed_rows()
        })();
        statement.close();
        result.map_err(super::error::Error::into_cursor_failure)
    }
    fn new() -> Result<Self, CallbackFailure> {
        AGGREGATION.as_ref().map_err(Clone::clone)?;
        Ok(Self { tables: Some(Vec::new()), projection: None, where_clause: None,
            strict: false, strict_columns: false, strict_grammar: false })
    }
    fn column(&self, input: Option<&[u16]>) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let Some(map) = &self.projection else { return Ok(input.map(<[u16]>::to_vec)); };
        let mut column = map.iter().find(|entry| entry.0.as_deref() == input)
            .and_then(|entry| entry.1.clone());
        let mut user_column = input.map(<[u16]>::to_vec);
        let mut operator = None;
        if column.is_none() {
            let pattern = AGGREGATION.as_ref().map_err(Clone::clone)?;
            let matcher = pattern.matcher(user_column.as_deref())?;
            if matcher.matches() {
                operator = matcher.group(1)?;
                user_column = matcher.group(2)?;
                column = map.iter().find(|entry| entry.0 == user_column)
                    .and_then(|entry| entry.1.clone());
            }
        }
        if column.is_none() && !self.strict && !self.strict_columns && !self.strict_grammar {
            // Original alias escape is permitted only when mStrictFlags == 0.
            // Projection greylist is still null in all issued Builders.
            let value = user_column.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let alias = |needle: &[u16]| value.windows(needle.len()).any(|window| window == needle);
            if alias(&[32, 65, 83, 32]) || alias(&[32, 97, 115, 32]) { column = user_column; }
        }
        Ok(column.map(|column| if let Some(operator) = operator {
            let mut result = operator; result.push(40); result.extend(column); result.push(41); result
        } else { column }))
    }
    fn columns(&self, input: Option<&[Option<Vec<u16>>]>) -> Result<Vec<Option<Vec<u16>>>, CallbackFailure> {
        if let Some(input) = input.filter(|input| !input.is_empty()) {
            input.iter().map(|input| {
                self.column(input.as_deref())?.map(Some).ok_or_else(|| invalid_column(input.as_deref()))
            }).collect()
        } else if let Some(map) = &self.projection {
            // Original ArrayMap entry iteration. _count is skipped without shrinking the array.
            let mut output = vec![None; map.len()];
            let mut index = 0;
            for (key, value) in map {
                let key = key.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if key == [95, 99, 111, 117, 110, 116] { continue; }
                output[index] = value.clone(); index += 1;
            }
            Ok(output)
        } else { Ok(Vec::new()) }
    }
    fn where_clause(&self, selection: Option<&[u16]>) -> Option<Vec<u16>> {
        let internal = self.where_clause.as_deref().filter(|value| !value.is_empty());
        let external = selection.filter(|value| !value.is_empty());
        if internal.is_none() && external.is_none() { return None; }
        let mut output = Vec::new();
        if let Some(internal) = internal { output.push(40); output.extend_from_slice(internal); output.push(41); }
        if internal.is_some() && external.is_some() { append(&mut output, " AND "); }
        if let Some(external) = external { output.push(40); output.extend_from_slice(external); output.push(41); }
        Some(output)
    }
    fn query(&self, database: Option<Arc<Database>>, projection: Option<&[Option<Vec<u16>>]>,
        selection: Option<&[u16]>, arguments: &[Option<&[u16]>], arguments_present: bool,
        order: Option<&[u16]>)
        -> Result<Option<Arc<dyn CrossProcessCursor>>, CursorFailure> {
        let Some(table) = &self.tables else { return Ok(None); };
        let mut projected = self.columns(projection).map_err(CursorFailure::original)?;
        let mut selected = self.where_clause(selection);
        if self.strict_columns {
            if self.projection.is_none() {
                return Err(CursorFailure::original(native_throwable_sdk::null_pointer_message(Some(
                    &"No projection map defined".to_utf16_vec()))));
            }
            // enforceStrictColumns recomputes the selected projection after the
            // unwrapped query was built; it is not a second APP-local whitelist.
            self.columns(projection).map_err(CursorFailure::original)?;
        }
        if self.strict_grammar && (selection.map_or(false, |value| !value.is_empty())
            || order.map_or(false, |value| !value.is_empty())) {
            // The actual regenerateInstancesTable call has null external
            // selection/group/having/order/limit; only trusted appendWhere
            // contributes a condition. Do not silently accept an unimplemented
            // positive SQLiteTokenizer input as grammar-validated SQL.
            return Err(CursorFailure::original(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "SQLiteQueryBuilder strict grammar nonempty external clauses are not implemented"))));
        }
        if self.strict {
            let database = database.as_ref().ok_or_else(|| CursorFailure::original(
                native_throwable_sdk::null_pointer_failure()))?;
            let columns: Vec<_> = projected.iter().map(Option::as_deref).collect();
            let sql = build_query(table, &columns, selected.as_deref(), order);
            // validateSql uses the actual calling-thread Session with readonly=true,
            // before rebuilding/executing the wrapped query, even with no selection.
            database.session().and_then(|session| session.prepare(&sql, flags(true)))
                .map_err(super::error::Error::into_cursor_failure)?;
            let wrapped = selection.map(|value| if value.is_empty() { Vec::new() } else {
                let mut wrapped = Vec::with_capacity(value.len() + 2);
                wrapped.push(40); wrapped.extend_from_slice(value); wrapped.push(41); wrapped
            });
            // Original buildQuery recomputes projection after validateSql; it does not
            // reuse the pre-validation projection result or omit the second build.
            projected = self.columns(projection).map_err(CursorFailure::original)?;
            selected = self.where_clause(wrapped.as_deref());
        }
        let columns: Vec<_> = projected.iter().map(Option::as_deref).collect();
        if crate::native_log_output::is_loggable("SQLiteQueryBuilder", 3) {
            let mut sql = build_query(table, &columns, selected.as_deref(), order);
            if native_build_time::is_debuggable().map_err(|error|
                CursorFailure::original(CallbackFailure::new(error)))? {
                append(&mut sql, " with args ");
                // Arrays.toString: null and null elements remain distinct.
                if arguments_present {
                    append(&mut sql, "[");
                    for (index, argument) in arguments.iter().enumerate() {
                        if index != 0 { append(&mut sql, ", "); }
                        nullable(&mut sql, *argument);
                    }
                    append(&mut sql, "]");
                } else { append(&mut sql, "null"); }
            }
            crate::native_log_output::record_utf16(crate::native_log_output::MAIN, 3,
                &"SQLiteQueryBuilder".to_utf16_vec(), &sql);
        }
        let database = database.ok_or_else(|| CursorFailure::original(
            native_throwable_sdk::null_pointer_failure()))?;
        SqlCursor::query(database, table, &columns, selected.as_deref(), arguments, order)
            .map(|cursor| Some(cursor as Arc<dyn CrossProcessCursor>))
    }
}
/// Original buildQueryString for non-distinct/null groupBy/having/limit calls.
pub(super) fn build_query(table: &[u16], columns: &[Option<&[u16]>],
    selection: Option<&[u16]>, order: Option<&[u16]>) -> Vec<u16> {
    build_query_distinct(false, table, columns, selection, order)
}
pub(super) fn build_query_distinct(distinct: bool, table: &[u16], columns: &[Option<&[u16]>],
    selection: Option<&[u16]>, order: Option<&[u16]>) -> Vec<u16> {
    let mut sql = Vec::new(); append(&mut sql, "SELECT ");
    if distinct { append(&mut sql, "DISTINCT "); }
    if columns.is_empty() { append(&mut sql, "* "); }
    else {
        for (index, column) in columns.iter().enumerate() {
            if let Some(column) = column {
                if index > 0 { append(&mut sql, ", "); } sql.extend_from_slice(column);
            }
        }
        sql.push(32);
    }
    append(&mut sql, "FROM "); sql.extend_from_slice(table);
    if let Some(selection) = selection.filter(|value| !value.is_empty()) {
        append(&mut sql, " WHERE "); sql.extend_from_slice(selection);
    }
    if let Some(order) = order.filter(|value| !value.is_empty()) {
        append(&mut sql, " ORDER BY "); sql.extend_from_slice(order);
    }
    sql
}
unsafe fn text<'a>(value: abi::Text) -> Option<&'a [u16]> {
    if value.data.is_null() { None } else if value.length == 0 { Some(&[]) }
    else { Some(std::slice::from_raw_parts(value.data, value.length)) }
}
unsafe fn strings(value: &abi::Strings) -> Option<Vec<Option<Vec<u16>>>> {
    value.present.then(|| if value.length == 0 { Vec::new() }
        else { std::slice::from_raw_parts(value.values, value.length).iter()
            .map(|value| text(*value).map(<[u16]>::to_vec)).collect() })
}
// API: C:android.database.sqlite.SQLiteQueryBuilder#<init>()
unsafe extern "C" fn release(data: *mut c_void) { drop(Box::from_raw(data.cast::<Builder>())); }
// API: M:android.database.sqlite.SQLiteQueryBuilder#setTables(String)
unsafe extern "C" fn tables(data: *mut c_void, value: abi::Text) {
    (*data.cast::<Builder>()).tables = text(value).map(<[u16]>::to_vec);
}
// API: M:android.database.sqlite.SQLiteQueryBuilder#setProjectionMap(java.util.Map<java.lang.String,java.lang.String>)
unsafe extern "C" fn projection(data: *mut c_void, value: *const abi::Projection) {
    let builder = &mut *data.cast::<Builder>();
    builder.projection = value.as_ref().map(|value| {
        strings(&value.names).unwrap().into_iter().zip(strings(&value.values).unwrap()).collect()
    });
}
// API: M:android.database.sqlite.SQLiteQueryBuilder#appendWhere(CharSequence)
unsafe extern "C" fn append_where(data: *mut c_void, value: abi::Text) -> abi::Failure {
    let result = (|| {
        let builder = &mut *data.cast::<Builder>();
        let value = text(value);
        if builder.where_clause.is_none() && value.is_none() {
            return Err(native_throwable_sdk::null_pointer_failure());
        }
        nullable(builder.where_clause.get_or_insert_with(Vec::new), value);
        Ok::<_, CallbackFailure>(())
    })();
    match result { Ok(()) => abi::Failure::success(),
        Err(failure) => crate::native_database_cursor::sdk_failure(CursorFailure::original(failure)) }
}
/// Original setStrict changes only STRICT_PARENTHESES; strict columns/grammar are separate APIs.
/// # Safety
/// data is the same uniquely borrowed Builder capability issued by the constructor.
// API: M:android.database.sqlite.SQLiteQueryBuilder#setStrict(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_query_builder_sdk_set_strict(data: *mut c_void, strict: bool) {
    (*data.cast::<Builder>()).strict = strict;
}
/// Original STRICT_COLUMNS flag on this same QueryBuilder.
/// # Safety
/// data is its live uniquely mutable constructor-issued capability.
// API: M:android.database.sqlite.SQLiteQueryBuilder#setStrictColumns(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_query_builder_sdk_set_strict_columns(data: *mut c_void, strict: bool) {
    (*data.cast::<Builder>()).strict_columns = strict;
}
/// Original STRICT_GRAMMAR flag, separate from parentheses and columns.
/// # Safety
/// data is its live uniquely mutable constructor-issued capability.
// API: M:android.database.sqlite.SQLiteQueryBuilder#setStrictGrammar(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_query_builder_sdk_set_strict_grammar(data: *mut c_void, strict: bool) {
    (*data.cast::<Builder>()).strict_grammar = strict;
}

/// # Safety
/// Builder/database are borrowed from their paired SDK owners; text/output live until return.
// API: M:android.database.sqlite.SQLiteQueryBuilder#delete(android.database.sqlite.SQLiteDatabase,String,String[])
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_query_builder_sdk_delete(data: *mut c_void,
    database: *const c_void, selection: abi::Text, arguments: abi::Strings, output: *mut i32) -> abi::Failure {
    let database = if database.is_null() { None } else {
        Arc::increment_strong_count(database.cast::<Database>());
        Some(Arc::from_raw(database.cast::<Database>())) };
    match (*data.cast::<Builder>()).delete(database, text(selection), strings(&arguments).as_deref()) {
        Ok(count) => { output.write(count); abi::Failure::success() },
        Err(error) => crate::native_database_cursor::sdk_failure(error),
    }
}
// API: M:android.database.sqlite.SQLiteQueryBuilder#query(android.database.sqlite.SQLiteDatabase,String[],String,String[],String,String,String)
unsafe extern "C" fn query(data: *const c_void, input: *const abi::Query,
    output: *mut c_void, receive: abi::CursorReceiver) -> abi::Failure {
    let input = &*input;
    let builder = &*data.cast::<Builder>();
    let result = (|| {
        if builder.tables.is_none() { return Ok(None); }
        let projection = strings(&input.projection);
        let arguments = strings(&input.arguments).unwrap_or_default();
        let arguments: Vec<_> = arguments.iter().map(Option::as_deref).collect();
        let database = if input.database.is_null() { None } else {
            Arc::increment_strong_count(input.database.cast::<Database>());
            Some(Arc::from_raw(input.database.cast::<Database>()))
        };
        builder.query(database, projection.as_deref(), text(input.selection), &arguments,
            input.arguments.present, text(input.order))
    })();
    match result {
        Ok(cursor) => {
            let reference = cursor.map(crate::native_database_cursor::sdk_reference);
            receive(output, reference.as_ref().map_or(std::ptr::null(), |reference| reference));
            abi::Failure::success()
        }
        Err(failure) => crate::native_database_cursor::sdk_failure(failure),
    }
}
// API: C:android.database.sqlite.SQLiteQueryBuilder#<init>()
/// Allocates the original QueryBuilder with its default non-strict fields.
/// # Safety
/// output is writable for one uniquely owned Builder capability.
#[no_mangle]
pub unsafe extern "C" fn native_sqlite_query_builder_sdk_new(output: *mut abi::Reference) -> abi::Failure {
    match Builder::new() {
        Ok(value) => {
            output.write(abi::Reference { data: Box::into_raw(Box::new(value)).cast(),
                release, tables, projection, append_where, query }); abi::Failure::success()
        }
        Err(failure) => crate::native_database_cursor::sdk_failure(CursorFailure::original(failure)),
    }
}
