// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/database/MatrixCursor.java
// Copyright (C) 2007 The Android Open Source Project

//! Original MatrixCursor constructor/addRow for actual UserDictionary and Settings queries.
//! The row vector, inherited position/closed/observers all remain in the Framework owner.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_database_cursor::{abstract_cursor::{self, AbstractCursor}, contract::{
    Cell, CrossProcessCursor, CursorFailure, CursorNotificationResolver, CursorObserver, CursorWindow}};
use native_database_cursor_abi as abi;
use std::sync::{Arc, Mutex};

struct Rows { data: Vec<Option<Vec<u16>>>, count: i32 }
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
fn number_format(input: &[u16]) -> CursorFailure {
    let mut message: Vec<u16> = "For input string: \"".to_utf16_vec();
    message.extend_from_slice(input); message.push(34);
    CursorFailure::original(native_throwable_sdk::number_format_message(Some(&message)))
}

struct MatrixCursor {
    superclass: Arc<AbstractCursor>,
    column_names: Vec<Option<Vec<u16>>>,
    // The original constructor allocates at least one row even when initialCapacity=0.
    // The admitted Settings Object[] cells are String/null. They occupy the original
    // MatrixCursor data array; no APP Cursor/BulkCursor/window copy is linked.
    rows: Mutex<Rows>,
}
/// Same original MatrixCursor(String[],int) constructor for Framework Transport.
/// It does not pass an internal Framework call through its APP C facade.
pub fn new_matrix_cursor(columns: Option<Vec<Option<Vec<u16>>>>, capacity: i32)
    -> Result<Arc<dyn CrossProcessCursor>, CursorFailure> {
    MatrixCursor::new(columns, capacity).map(|cursor| cursor as Arc<dyn CrossProcessCursor>)
}
impl MatrixCursor {
    fn new(column_names: Option<Vec<Option<Vec<u16>>>>, initial_capacity: i32)
        -> Result<Arc<Self>, CursorFailure> {
        // Implicit superclass construction precedes the body/null-array dereference.
        let superclass = AbstractCursor::new()?;
        let result = (|| {
            let column_names = column_names.ok_or_else(|| CursorFailure::original(
                native_throwable_sdk::null_pointer_failure()))?;
            let capacity = initial_capacity.max(1);
            let length = (column_names.len() as i32).wrapping_mul(capacity);
            if length < 0 {
                return Err(crate::native_database_cursor::failure::runtime("java.lang.NegativeArraySizeException",
                    Some(&length.to_string().to_utf16_vec())));
            }
            let mut data = Vec::new();
            data.try_reserve_exact(length as usize).map_err(|_| CursorFailure::original(
                native_throwable_sdk::out_of_memory_failure()))?;
            data.extend((0..length).map(|_| None));
            Ok(Arc::new(Self { superclass: superclass.clone(),
                column_names, rows: Mutex::new(Rows { data, count: 0 }) }))
        })();
        if result.is_err() {
            abstract_cursor::report_finalizer_failure(superclass.finalize(|| superclass.close()));
        }
        result
    }
    fn get(&self, column: i32) -> Result<Option<Vec<u16>>, CursorFailure> {
        let position = self.position();
        let rows = lock(&self.rows);
        if column >= 0 && column < self.column_names.len() as i32
            && position >= 0 && position < rows.count {
            let index = position.wrapping_mul(self.column_names.len() as i32).wrapping_add(column);
            return rows.data.get(index as usize).cloned().ok_or_else(||
                crate::native_database_cursor::failure::runtime("java.lang.ArrayIndexOutOfBoundsException",
                    Some(&format!("Index {index} out of bounds for length {}", rows.data.len())
                        .to_utf16_vec())));
        }
        let message = if column < 0 || column >= self.column_names.len() as i32 {
            format!("Requested column: {column}, # of columns: {}", self.column_names.len())
        } else if position < 0 {
            "Before first row.".to_owned()
        } else {
            "After last row.".to_owned()
        };
        Err(crate::native_database_cursor::failure::cursor_index_message(&message.to_utf16_vec()))
    }
}
impl Drop for MatrixCursor {
    fn drop(&mut self) {
        abstract_cursor::report_finalizer_failure(self.superclass.finalize(|| self.close()));
    }
}
impl CrossProcessCursor for MatrixCursor {
    fn extras(&self) -> Result<Option<crate::native_bundle_object::BundleReference>, CursorFailure> {
        Ok(Some(self.superclass.extras()))
    }
    fn set_extras(&self, extras: Option<crate::native_bundle_object::BundleReference>) -> Result<(), CursorFailure> {
        self.superclass.set_extras(extras); Ok(())
    }
    fn add_matrix_row(&self, values: Option<Vec<Option<Vec<u16>>>>) -> Result<(), CursorFailure> {
        let values = values.ok_or_else(|| CursorFailure::original(native_throwable_sdk::null_pointer_failure()))?;
        let columns = self.column_names.len() as i32;
        if values.len() != self.column_names.len() {
            return Err(CursorFailure::original(native_throwable_sdk::illegal_argument_message(Some(
                &format!("columnNames.length = {columns}, columnValues.length = {}", values.len())
                    .to_utf16_vec()))));
        }
        let mut rows = lock(&self.rows);
        let start = rows.count.wrapping_mul(columns);
        // Original post-increment is committed BEFORE ensureCapacity, including OOME.
        rows.count = rows.count.wrapping_add(1);
        let end = start.wrapping_add(columns);
        if end > rows.data.len() as i32 {
            let size = (rows.data.len() as i32).wrapping_mul(2).max(end);
            if size < 0 {
                return Err(crate::native_database_cursor::failure::runtime("java.lang.NegativeArraySizeException",
                    Some(&size.to_string().to_utf16_vec())));
            }
            let old_len = rows.data.len();
            rows.data.try_reserve_exact(size as usize - old_len).map_err(|_|
                CursorFailure::original(native_throwable_sdk::out_of_memory_failure()))?;
            rows.data.resize(size as usize, None);
        }
        let target = rows.data.get_mut(start as usize..end as usize).ok_or_else(||
            crate::native_database_cursor::failure::runtime("java.lang.ArrayIndexOutOfBoundsException", None))?;
        target.clone_from_slice(&values);
        Ok(())
    }
    fn count(&self) -> Result<i32, CursorFailure> { Ok(lock(&self.rows).count) }
    fn position(&self) -> i32 { self.superclass.position() }
    fn move_to(&self, position: i32) -> Result<bool, CursorFailure> {
        self.superclass.move_to(position, || self.count(), |_, _| Ok(true))
    }
    fn columns(&self) -> Result<Vec<Option<Vec<u16>>>, CursorFailure> { Ok(self.column_names.clone()) }
    fn column_index(&self, name: &[u16]) -> Result<i32, CursorFailure> {
        abstract_cursor::column_index(&self.column_names, name)
    }
    fn long(&self, column: i32) -> Result<i64, CursorFailure> {
        let Some(value) = self.get(column)? else { return Ok(0); };
        native_core_oj::native_decimal_parse::i64_from_utf16(&value).ok_or_else(|| number_format(&value))
    }
    fn int(&self, column: i32) -> Result<i32, CursorFailure> {
        let Some(value) = self.get(column)? else { return Ok(0); };
        native_core_oj::native_integer_sdk_owner::parse_int(Some(&value)).map_err(CursorFailure::original)
    }
    fn short(&self, column: i32) -> Result<i16, CursorFailure> {
        let Some(value) = self.get(column)? else { return Ok(0); };
        let parsed = native_core_oj::native_integer_sdk_owner::parse_int(Some(&value))
            .map_err(CursorFailure::original)?;
        i16::try_from(parsed).map_err(|_| {
            let mut message: Vec<u16> = "Value out of range. Value:\"".to_utf16_vec();
            message.extend_from_slice(&value); message.extend("\" Radix:10".encode_utf16());
            CursorFailure::original(native_throwable_sdk::number_format_message(Some(&message)))
        })
    }
    fn double(&self, column: i32) -> Result<f64, CursorFailure> {
        let Some(value) = self.get(column)? else { return Ok(0.0); };
        native_core_oj::native_floating_decimal::parse_double_utf16(&value).map_err(|message|
            CursorFailure::original(native_throwable_sdk::number_format_message(Some(&message))))
    }
    fn float(&self, column: i32) -> Result<f32, CursorFailure> {
        let Some(value) = self.get(column)? else { return Ok(0.0); };
        native_core_oj::native_float_parse_sdk_owner::parse_float(Some(&value)).map_err(CursorFailure::original)
    }
    fn string(&self, column: i32) -> Result<Option<Vec<u16>>, CursorFailure> {
        self.get(column)
    }
    fn cell(&self, column: i32) -> Result<Cell, CursorFailure> {
        self.get(column).map(|value| value.map_or(Cell::Null, |value| Cell::String(Some(value))))
    }
    fn field_type(&self, column: i32) -> Result<i32, CursorFailure> {
        self.get(column).map(|value| if value.is_some() { 3 } else { 0 })
    }
    fn blob(&self, column: i32) -> Result<Option<Vec<u8>>, CursorFailure> {
        match self.get(column)? {
            None => Ok(None),
            Some(_) => Err(CursorFailure::original(native_throwable_sdk::class_cast_message(
                Some(&"java.lang.String cannot be cast to byte[]".to_utf16_vec())))),
        }
    }
    fn window(&self) -> Result<Option<Arc<dyn CursorWindow>>, CursorFailure> { Ok(None) }
    fn wants_all_on_move(&self) -> bool { false }
    fn on_move(&self, _old: i32, _new: i32) -> Result<bool, CursorFailure> { Ok(true) }
    fn close(&self) -> Result<(), CursorFailure> { self.superclass.close() }
    fn register_observer(&self, observer: Arc<dyn CursorObserver>) -> Result<(), CursorFailure> {
        self.superclass.register_observer(observer)
    }
    fn unregister_observer(&self, observer: &Arc<dyn CursorObserver>) -> Result<(), CursorFailure> {
        self.superclass.unregister_observer(observer)
    }
    fn set_notification_uri(&self, resolver: Arc<dyn CursorNotificationResolver>, uri: native_uri_abi::UriReference)
        -> Result<(), CursorFailure> { self.superclass.set_notification_uri(resolver, uri) }
}

/// Original MatrixCursor(String[],int) returning its one Framework Cursor capability.
///
/// # Safety
/// A present array and its nullable Strings are borrowed for this synchronous constructor.
/// Output is writable; on success it owns the one SDK reference. Failure transfers its
/// original CallbackFailure and writes no reference.
// API: C:android.database.MatrixCursor#<init>(String[],int)
#[no_mangle]
pub unsafe extern "C" fn native_matrix_cursor_sdk_new(columns: *const abi::Text, count: usize,
    present: bool, initial_capacity: i32, output: *mut abi::CursorReference) -> abi::Failure {
    let columns = if present {
        let columns = if count == 0 { &[] } else { std::slice::from_raw_parts(columns, count) };
        Some(columns.iter().map(|column| if column.data.is_null() { None }
            else { Some(std::slice::from_raw_parts(column.data, column.length).to_vec()) }).collect())
    } else { None };
    match MatrixCursor::new(columns, initial_capacity) {
        Ok(cursor) => { output.write(crate::native_database_cursor::sdk_reference(cursor)); abi::Failure::success() },
        Err(failure) => crate::native_database_cursor::sdk_failure(failure),
    }
}

/// Original addRow(Object[]) on the same Framework MatrixCursor, for the String/null
/// objects returned by the actual Settings query body.
///
/// # Safety
/// A present array and its nullable Strings are borrowed through this call. reference
/// is a live issuer-owned Cursor reference; failure transfers one original Throwable.
// API: M:android.database.MatrixCursor#addRow(Object[])
#[no_mangle]
pub unsafe extern "C" fn native_matrix_cursor_sdk_add_row(reference: *const abi::CursorReference,
    values: *const abi::Text, count: usize, present: bool) -> abi::Failure {
    let result = (|| {
        let reference = reference.as_ref().ok_or_else(|| CursorFailure::original(
            native_throwable_sdk::null_pointer_failure()))?;
        let cursor = crate::native_database_cursor::from_sdk_reference(*reference)?;
        let values = if !present { None } else {
            let values = if count == 0 { &[] } else { std::slice::from_raw_parts(values, count) };
            Some(values.iter().map(|value| if value.data.is_null() { None }
                else { Some(std::slice::from_raw_parts(value.data, value.length).to_vec()) }).collect())
        };
        cursor.add_matrix_row(values)
    })();
    match result { Ok(()) => abi::Failure::success(), Err(failure) => crate::native_database_cursor::sdk_failure(failure) }
}
