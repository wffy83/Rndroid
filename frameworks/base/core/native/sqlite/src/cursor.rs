// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLiteProgram/SQLiteQuery/SQLiteCursor for the current query-builder SELECT consumer.
//! No pinned connection, row-vector substitute, transaction API or Java cursor fallback.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::error::Error;
use super::{database::{Database, flags}, statements::Value, window::{Fill, Window}};
use std::{collections::BTreeMap, sync::{Arc, atomic::{AtomicI32, Ordering}}};

struct Query {
    database: Arc<Database>,
    sql: Vec<u16>,
    args: Vec<Option<Vec<u16>>>,
    readonly: bool,
    closed: bool,
}
pub(super) struct Cursor {
    query: Query,
    columns: Vec<Option<Vec<u16>>>,
    column_map: Option<BTreeMap<Vec<u16>, i32>>,
    window: Option<Window>,
    count: i32,
    capacity: i32,
    position: Arc<AtomicI32>,
    close_on_drop: bool,
}
#[cfg(not(target_os = "android"))]
fn append(sql: &mut Vec<u16>, text: &str) { sql.extend(text.encode_utf16()); }
impl Cursor {
    pub(super) fn query(database: Arc<Database>, table: &[u16], columns: &[Option<&[u16]>],
        selection: Option<&[u16]>, arguments: &[Option<&[u16]>]) -> Result<Self, Error> {
        Self::query_ordered(database, table, columns, selection, arguments, None)
    }
    pub(super) fn query_ordered(database: Arc<Database>, table: &[u16], columns: &[Option<&[u16]>],
        selection: Option<&[u16]>, arguments: &[Option<&[u16]>], order: Option<&[u16]>)
        -> Result<Self, Error> {
        Self::query_distinct(database, false, table, columns, selection, arguments, order)
    }
    pub(super) fn query_distinct(database: Arc<Database>, distinct: bool,
        table: &[u16], columns: &[Option<&[u16]>], selection: Option<&[u16]>,
        arguments: &[Option<&[u16]>], order: Option<&[u16]>) -> Result<Self, Error> {
        // Original SQLiteQueryBuilder.buildQueryString; old readers still pass null orderBy.
        #[cfg(target_os = "android")]
        let mut sql = super::query_builder::build_query_distinct(distinct, table, columns, selection, order);
        #[cfg(not(target_os = "android"))]
        let mut sql = {
            let mut sql = Vec::new();
        append(&mut sql, "SELECT ");
        if distinct { append(&mut sql, "DISTINCT "); }
        if columns.is_empty() { append(&mut sql, "* "); }
        else {
            for (index, column) in columns.iter().enumerate() {
                if let Some(column) = column {
                    if index > 0 { append(&mut sql, ", "); }
                    sql.extend_from_slice(column);
                }
            }
            sql.push(32);
        }
        append(&mut sql, "FROM ");
        sql.extend_from_slice(table);
        if let Some(selection) = selection.filter(|s| !s.is_empty()) {
            append(&mut sql, " WHERE ");
            sql.extend_from_slice(selection);
        }
        if let Some(order) = order.filter(|value| !value.is_empty()) {
            append(&mut sql, " ORDER BY ");
            sql.extend_from_slice(order);
        }
            sql
        };
        // SQLiteProgram trims SQL before preparation.
        while sql.last().map_or(false, |unit| *unit <= 32) { sql.pop(); }
        if table.is_empty() {
            #[cfg(target_os = "android")]
            return Err(Error::Original(native_throwable_sdk::illegal_state_message(
                Some(&"Invalid tables".to_utf16_vec()))));
            #[cfg(not(target_os = "android"))]
            return Err(Error::Invalid("Invalid tables".to_owned()));
        }
        Self::raw_query(database, &sql, arguments)
    }
    pub(super) fn raw_query(database: Arc<Database>, sql: &[u16], arguments: &[Option<&[u16]>])
        -> Result<Self, Error> {
        let start = sql.iter().position(|unit| *unit > 32).unwrap_or(sql.len());
        let end = sql.iter().rposition(|unit| *unit > 32).map_or(start, |index| index + 1);
        let sql = sql[start..end].to_vec();
        // queryWithFactory and rawQueryWithFactory each hold their original SQLiteClosable ref.
        database.with_reference(|| {
        let info = database.session()?.prepare(&sql, flags(true))?;
        let mut args = vec![None; info.parameters];
        // SQLiteDirectCursorDriver constructs with null bindings, then binds strings backwards.
        for index in (1..=arguments.len()).rev() {
            let argument = arguments[index - 1]
                .ok_or_else(|| Error::IllegalArgument(format!("the bind value at index {index} is null")))?;
            if index > info.parameters {
                return Err(Error::IllegalArgument(format!("Cannot bind argument at index {index} because the index is out of range.  The statement has {} parameters.", info.parameters)));
            }
            args[index - 1] = Some(argument.to_vec());
        }
        Ok(Self { query: Query { database: database.clone(), sql, args, readonly: info.readonly, closed: false },
            columns: info.columns, column_map: None, window: None, count: -1, capacity: 0,
            position: Arc::new(AtomicI32::new(-1)),
            close_on_drop: true })
        })
    }
    fn fill(&mut self, required: i32) -> Result<(), Error> {
        if let Some(window) = self.window.as_ref() { window.clear()?; }
        else { self.window = Some(Window::new(&self.query.database.path)?); }
        let result = (|| {
            if required < 0 { return Err(Error::IllegalArgument("requiredPos cannot be negative".to_owned())); }
            if self.query.closed {
                #[cfg(target_os = "android")]
                {
                    let mut message: Vec<u16> = "attempt to re-open an already-closed object: SQLiteQuery: ".to_utf16_vec();
                    message.extend_from_slice(&self.query.sql);
                    return Err(Error::Original(native_throwable_sdk::illegal_state_message(Some(&message))));
                }
                #[cfg(not(target_os = "android"))]
                return Err(Error::Invalid(format!("attempt to re-open an already-closed object: SQLiteQuery: {}",
                    String::from_utf16_lossy(&self.query.sql))));
            }
            let first = self.count == -1;
            let start = if first { required } else { required.wrapping_sub(self.capacity / 3).max(0) };
            let args: Vec<_> = self.query.args.iter().map(|value|
                value.as_ref().map_or(Value::Null, |units| Value::Text(units))).collect();
            let window = self.window.as_mut().unwrap();
            let count = {
                let _window_reference = window.acquire_for_query()?;
                self.query.database.session()?.fill(&self.query.sql, &args,
                    flags(self.query.readonly), Fill { window, start, required, count_all: first })?
            };
            if first {
                self.count = count;
                self.capacity = window.row_count()?;
            }
            Ok(())
        })();
        // Original SQLiteCursor catches RuntimeException only, not Error or opaque
        // non-Throwable failures. closeWindow follows the failed query's finally.
        if result.as_ref().err().map_or(false, Error::is_runtime_exception) { self.close_window(); }
        result
    }
    pub(super) fn count(&mut self) -> Result<i32, Error> {
        if self.count == -1 { self.fill(0)?; }
        Ok(self.count)
    }
    pub(super) fn move_to(&mut self, position: i32) -> Result<bool, Error> {
        let count = self.count()?;
        if position >= count { self.position.store(count, Ordering::SeqCst); return Ok(false); }
        if position < 0 { self.position.store(-1, Ordering::SeqCst); return Ok(false); }
        if position == self.position() { return Ok(true); }
        let needed = match self.window.as_ref() {
            None => true,
            Some(window) => position < window.start_position()
                || position >= window.start_position().wrapping_add(window.row_count()?),
        };
        if needed { self.fill(position)?; }
        self.position.store(position, Ordering::SeqCst);
        Ok(true)
    }
    pub(super) fn next(&mut self) -> Result<bool, Error> {
        self.move_to(self.position().wrapping_add(1))
    }
    pub(super) fn position(&self) -> i32 { self.position.load(Ordering::SeqCst) }
    #[cfg(target_os = "android")]
    pub(super) fn position_slot(&self) -> Arc<AtomicI32> { self.position.clone() }
    pub(super) fn finalize_in_public_owner(&mut self) { self.close_on_drop = false; }
    pub(super) fn has_window(&self) -> bool { self.window.is_some() }
    pub(super) fn leaked_description(&self, table: Option<&[u16]>) -> Vec<u16> {
        let mut text: Vec<u16> = "Finalizing a Cursor that has not been deactivated or closed. database = ".to_utf16_vec();
        text.extend_from_slice(&self.query.database.path);
        text.extend(", table = ".encode_utf16());
        match table { Some(table) => text.extend_from_slice(table), None => text.extend("null".encode_utf16()) }
        text.extend(", query = ".encode_utf16());
        text.extend_from_slice(&self.query.sql[..self.query.sql.len().min(1000)]);
        text
    }
    pub(super) fn columns(&self) -> Vec<Option<Vec<u16>>> { self.columns.clone() }
    pub(super) fn acquired_window(&self) -> Option<Window> { self.window.clone() }
    pub(super) fn on_move(&mut self, _old_position: i32, new_position: i32) -> Result<bool, Error> {
        // CrossProcessCursor.onMove alone does not assign AbstractCursor.mPos.
        let needed = match self.window.as_ref() {
            None => true,
            Some(window) => new_position < window.start_position()
                || new_position >= window.start_position().wrapping_add(window.row_count()?),
        };
        if needed { self.fill(new_position)?; }
        Ok(true)
    }
    pub(super) fn column_index_or_missing(&mut self, name: &[u16]) -> i32 {
        let map = self.column_map.get_or_insert_with(|| self.columns.iter().enumerate()
            .filter_map(|(i, column)| column.clone().map(|column| (column, i as i32))).collect());
        let column = if let Some(index) = name.iter().rposition(|unit| *unit == 46) {
            log::error!(target: "SQLiteCursor", "requesting column name with table name -- {}",
                String::from_utf16_lossy(name));
            &name[index + 1..]
        } else { name };
        map.get(column).copied().unwrap_or(-1)
    }
    pub(super) fn column_index(&mut self, name: &[u16]) -> Result<i32, Error> {
        let index = self.column_index_or_missing(name);
        if index >= 0 { Ok(index) } else {
            let available = self.columns.iter().map(|value| value.as_ref()
                .map_or("null".to_owned(), |units| String::from_utf16_lossy(units))).collect::<Vec<_>>().join(", ");
            Err(Error::Invalid(format!("column '{}' does not exist. Available columns: [{available}]", String::from_utf16_lossy(name))))
        }
    }
    fn checked_window(&mut self) -> Result<&Window, Error> {
        let count = self.count()?;
        let position = self.position();
        if position == -1 || position == count {
            #[cfg(target_os = "android")]
            return Err(Error::Original(crate::native_database_cursor::cursor_index_failure(position, count).original));
            #[cfg(not(target_os = "android"))]
            return Err(Error::Invalid(format!("Index {position} requested, with a size of {count}")));
        }
        self.window.as_ref().ok_or_else(|| {
            #[cfg(target_os = "android")]
            { Error::Original(crate::native_database_cursor::closed_window().original) }
            #[cfg(not(target_os = "android"))]
            { Error::Other("Attempting to access a closed CursorWindow.Most probable cause: cursor is deactivated prior to calling this method.".to_owned()) }
        })
    }
    pub(super) fn long(&mut self, column: i32) -> Result<i64, Error> {
        let row = self.position();
        self.checked_window()?.long(row, column)
    }
    pub(super) fn field_type(&mut self, column: i32) -> Result<i32, Error> {
        let row = self.position();
        self.checked_window()?.field_type(row, column)
    }
    #[cfg(target_os = "android")]
    pub(super) fn double(&mut self, column: i32) -> Result<f64, Error> {
        let row = self.position();
        self.checked_window()?.double(row, column)
    }
    pub(super) fn blob(&mut self, column: i32) -> Result<Option<Vec<u8>>, Error> {
        let row = self.position();
        self.checked_window()?.blob(row, column)
    }
    pub(super) fn string(&mut self, column: i32) -> Result<Option<Vec<u16>>, Error> {
        let row = self.position();
        self.checked_window()?.string(row, column)
    }
    #[cfg(target_os = "android")]
    pub(super) fn cell(&mut self, column: i32) -> Result<crate::native_database_cursor::contract::Cell, Error> {
        let row = self.position();
        self.checked_window()?.cell(row, column)
    }
    pub(super) fn close_window(&mut self) {
        if let Some(window) = &self.window { window.close(); }
        self.window.take();
    }
    pub(super) fn close_query(&mut self) {
        self.query.closed = true;
        self.query.args.fill(None);
        // SQLiteDirectCursorDriver.cursorClosed is deliberately a no-op in AOSP.
    }
    pub(super) fn close(&mut self) { self.close_window(); self.close_query(); }
}
impl Drop for Cursor { fn drop(&mut self) { if self.close_on_drop { self.close(); } } }
