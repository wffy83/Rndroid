// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original SQLiteQueryBuilder API client.
use crate::native_sqlite_runtime_client::Database;
use crate::native_sqlite_query_builder_abi as abi;
use native_database_cursor_client::{Cursor, CursorError};
use std::ffi::c_void;
extern "C" {
    fn native_sqlite_query_builder_sdk_new(output: *mut abi::Reference) -> abi::Failure;
    fn native_sqlite_query_builder_sdk_set_strict(data: *mut c_void, strict: bool);
    fn native_sqlite_query_builder_sdk_set_strict_columns(data: *mut c_void, strict: bool);
    fn native_sqlite_query_builder_sdk_set_strict_grammar(data: *mut c_void, strict: bool);
}
fn text(value: Option<&[u16]>) -> abi::Text {
    value.map_or(abi::Text { data: std::ptr::null(), length: 0 },
        |value| abi::Text { data: value.as_ptr(), length: value.len() })
}
fn strings(values: &[abi::Text], present: bool) -> abi::Strings {
    abi::Strings { values: values.as_ptr(), length: values.len(), present }
}
/// Unique mutable capability of the original Framework QueryBuilder.
pub struct QueryBuilder(abi::Reference);
impl QueryBuilder {
    /// Original buildDelete/strict validation/DatabaseUtils statement execution in Frame.
    pub fn delete(&self, database: &Database, selection: Option<&[u16]>,
        arguments: Option<&[Option<&[u16]>]>) -> Result<i32, CursorError> {
        extern "C" { fn native_sqlite_query_builder_sdk_delete(data: *mut c_void,
            database: *const c_void, selection: abi::Text, arguments: abi::Strings,
            output: *mut i32) -> abi::Failure; }
        let values: Vec<_> = arguments.unwrap_or(&[]).iter().map(|value| text(*value)).collect();
        let mut output = 0;
        unsafe { CursorError::from_owned(native_sqlite_query_builder_sdk_delete(self.0.data,
            database.reference_data(), text(selection), strings(&values, arguments.is_some()), &mut output))?; }
        Ok(output)
    }
    /// Original setStrict(boolean), not setStrictColumns or setStrictGrammar.
    /// The existing capability layout is unchanged; the actual Framework Builder owns the bit.
    pub fn set_strict(&mut self, strict: bool) {
        unsafe { native_sqlite_query_builder_sdk_set_strict(self.0.data, strict); }
    }
    /// Original independent STRICT_COLUMNS flag; projection validation stays in Frame.
    pub fn set_strict_columns(&mut self, strict: bool) {
        unsafe { native_sqlite_query_builder_sdk_set_strict_columns(self.0.data, strict); }
    }
    /// Original independent STRICT_GRAMMAR flag; no APP-local SQL validation.
    pub fn set_strict_grammar(&mut self, strict: bool) {
        unsafe { native_sqlite_query_builder_sdk_set_strict_grammar(self.0.data, strict); }
    }
    /// Original no-argument constructor; this is not an APP-local SQL builder.
    pub fn new() -> Result<Self, CursorError> {
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe {
            CursorError::from_owned(native_sqlite_query_builder_sdk_new(output.as_mut_ptr()))?;
            Ok(Self(output.assume_init()))
        }
    }
    /// Original nullable tables assignment.
    pub fn set_tables(&mut self, value: Option<&[u16]>) {
        unsafe { (self.0.tables)(self.0.data, text(value)); }
    }
    /// Same selected immutable projection-map entry order, including nullable values.
    /// The original UserProvider supplies its original process-static ArrayMap.
    pub fn set_projection_map(&mut self, value: Option<&[(Option<&[u16]>, Option<&[u16]>) ]>) {
        let names: Vec<_> = value.unwrap_or_default().iter().map(|value| text(value.0)).collect();
        let values: Vec<_> = value.unwrap_or_default().iter().map(|value| text(value.1)).collect();
        let projection = abi::Projection { names: strings(&names, true), values: strings(&values, true) };
        unsafe { (self.0.projection)(self.0.data, value.map_or(std::ptr::null(), |_| &projection)); }
    }
    /// Original appendWhere(CharSequence), with its real null failure.
    pub fn append_where(&mut self, value: Option<&[u16]>) -> Result<(), CursorError> {
        unsafe { CursorError::from_owned((self.0.append_where)(self.0.data, text(value))) }
    }
    /// Original seven-argument query with groupBy/having=null, no custom factory,
    /// and no CancellationSignal. Returns the original live SQLiteCursor.
    pub fn query(&self, database: Option<&Database>, projection: Option<&[Option<&[u16]>]>,
        selection: Option<&[u16]>, arguments: Option<&[Option<&[u16]>]>, order: Option<&[u16]>)
        -> Result<Option<Cursor>, CursorError> {
        let projection_values: Vec<_> = projection.unwrap_or_default().iter().map(|value| text(*value)).collect();
        let argument_values: Vec<_> = arguments.unwrap_or_default().iter().map(|value| text(*value)).collect();
        let query = abi::Query { database: database.map_or(std::ptr::null(), |database| database.reference_data()),
            projection: strings(&projection_values, projection.is_some()), selection: text(selection),
            arguments: strings(&argument_values, arguments.is_some()), order: text(order) };
        // API: M:android.database.sqlite.SQLiteQueryBuilder#query(android.database.sqlite.SQLiteDatabase,String[],String,String[],String,String,String)
        unsafe extern "C" fn receive(output: *mut c_void, cursor: *const abi::CursorReference) {
            *output.cast::<Option<Option<Cursor>>>() =
                Some(cursor.as_ref().map(|cursor| Cursor::from_owned(*cursor)));
        }
        let mut output: Option<Option<Cursor>> = None;
        unsafe {
            CursorError::from_owned((self.0.query)(self.0.data, &query,
                (&mut output as *mut Option<Option<Cursor>>).cast(), receive))?;
        }
        Ok(output.expect("same QueryBuilder synchronous completion"))
    }
}
