// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Public Cursor capability issued by its sole Framework owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_database_cursor::contract::{CrossProcessCursor, CursorFailure};
use native_database_cursor_abi as abi;
use std::{ffi::c_void, sync::Arc};

struct CursorRoot(Arc<dyn CrossProcessCursor>);
/// Transfers the same owner exception and its declared catch facts to an SDK reader.
pub fn failed(failure: CursorFailure) -> abi::Failure {
    let remote_exception = failure.is_remote();
    let java_exception = failure.is_exception();
    abi::Failure { original: failure.original.into_owned_handle(), class: failure.class as i32,
        remote_exception, java_exception }
}
unsafe fn cursor<'a>(data: *const c_void) -> &'a dyn CrossProcessCursor {
    (*data.cast::<CursorRoot>()).0.as_ref()
}
// API: M:android.database.Cursor#close()
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<CursorRoot>()); }
// API: M:android.database.Cursor#close()
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<CursorRoot>())); }
// API: M:android.database.Cursor#getCount()
unsafe extern "C" fn count(data: *const c_void, output: *mut i32) -> abi::Failure {
    match cursor(data).count() {
        Ok(value) => { *output = value; abi::Failure::success() }, Err(error) => failed(error),
    }
}
// API: M:android.database.Cursor#getPosition()
unsafe extern "C" fn position(data: *const c_void) -> i32 { cursor(data).position() }
// API: M:android.database.Cursor#moveToPosition(int)
unsafe extern "C" fn move_to(data: *const c_void, position: i32, output: *mut bool) -> abi::Failure {
    match cursor(data).move_to(position) {
        Ok(value) => { *output = value; abi::Failure::success() }, Err(error) => failed(error),
    }
}
// API: M:android.database.Cursor#getColumnNames()
unsafe extern "C" fn columns(data: *const c_void, output: *mut c_void,
    receive: abi::TextArrayReceiver) -> abi::Failure {
    match cursor(data).columns() {
        Ok(values) => {
            let view: Vec<_> = values.iter().map(|value| value.as_ref().map_or(
                abi::Text { data: std::ptr::null(), length: 0 }, |value|
                    abi::Text { data: value.as_ptr(), length: value.len() })).collect();
            receive(output, view.as_ptr(), view.len());
            abi::Failure::success()
        }, Err(error) => failed(error),
    }
}
// API: M:android.database.Cursor#getColumnIndex(String)
unsafe extern "C" fn column_index(data: *const c_void, name: abi::Text,
    output: *mut i32) -> abi::Failure {
    if name.data.is_null() {
        return match cursor(data).null_column_index() {
            Ok(value) => { *output = value; abi::Failure::success() }, Err(error) => failed(error),
        };
    }
    match cursor(data).column_index(std::slice::from_raw_parts(name.data, name.length)) {
        Ok(value) => { *output = value; abi::Failure::success() }, Err(error) => failed(error),
    }
}
// API: M:android.database.Cursor#getColumnIndexOrThrow(String)
unsafe extern "C" fn column_index_or_throw(data: *const c_void, name: abi::Text,
    output: *mut i32) -> abi::Failure {
    if name.data.is_null() {
        return match cursor(data).null_column_index() {
            Ok(value) => { *output = value; abi::Failure::success() }, Err(error) => failed(error),
        };
    }
    match cursor(data).column_index_or_throw(std::slice::from_raw_parts(name.data, name.length)) {
        Ok(value) => { *output = value; abi::Failure::success() }, Err(error) => failed(error),
    }
}
// API: M:android.database.Cursor#getExtras()
unsafe extern "C" fn extras(data: *const c_void, output: *mut *const c_void) -> abi::Failure {
    match cursor(data).extras() {
        Ok(value) => {
            output.write(value.map_or(std::ptr::null(), |bundle| bundle.into_owned_handle()));
            abi::Failure::success()
        }, Err(error) => failed(error),
    }
}
// API: M:android.database.Cursor#setExtras(android.os.Bundle)
unsafe extern "C" fn set_extras(data: *const c_void, value: *const c_void) -> abi::Failure {
    let value = (!value.is_null()).then(|| crate::native_bundle_object::BundleReference::from_owner_reference(value));
    match cursor(data).set_extras(value) {
        Ok(()) => abi::Failure::success(), Err(error) => failed(error),
    }
}
// API: M:android.database.Cursor#getLong(int)
unsafe extern "C" fn long(data: *const c_void, column: i32, output: *mut i64) -> abi::Failure {
    match cursor(data).long(column) {
        Ok(value) => { *output = value; abi::Failure::success() }, Err(error) => failed(error),
    }
}
// API: M:android.database.Cursor#getInt(int)
unsafe extern "C" fn int(data: *const c_void, column: i32, output: *mut i32) -> abi::Failure {
    match cursor(data).int(column) {
        Ok(value) => { *output = value; abi::Failure::success() }, Err(error) => failed(error),
    }
}
// API: M:android.database.Cursor#getShort(int)
unsafe extern "C" fn short(data: *const c_void, column: i32, output: *mut i16) -> abi::Failure {
    match cursor(data).short(column) {
        Ok(value) => { *output = value; abi::Failure::success() }, Err(error) => failed(error),
    }
}
// API: M:android.database.Cursor#getDouble(int)
unsafe extern "C" fn double(data: *const c_void, column: i32, output: *mut f64) -> abi::Failure {
    match cursor(data).double(column) {
        Ok(value) => { *output = value; abi::Failure::success() }, Err(error) => failed(error),
    }
}
// API: M:android.database.Cursor#getFloat(int)
unsafe extern "C" fn float(data: *const c_void, column: i32, output: *mut f32) -> abi::Failure {
    match cursor(data).float(column) {
        Ok(value) => { *output = value; abi::Failure::success() }, Err(error) => failed(error),
    }
}
// API: M:android.database.Cursor#isNull(int)
unsafe extern "C" fn is_null(data: *const c_void, column: i32, output: *mut bool) -> abi::Failure {
    match cursor(data).is_null(column) {
        Ok(value) => { *output = value; abi::Failure::success() }, Err(error) => failed(error),
    }
}
// API: M:android.database.Cursor#getString(int)
unsafe extern "C" fn string(data: *const c_void, column: i32, output: *mut c_void,
    receive: abi::TextReceiver) -> abi::Failure {
    match cursor(data).string(column) {
        Ok(value) => {
            let view = value.as_ref().map_or(abi::Text { data: std::ptr::null(), length: 0 },
                |value| abi::Text { data: value.as_ptr(), length: value.len() });
            receive(output, view);
            abi::Failure::success()
        }, Err(error) => failed(error),
    }
}
// API: M:android.database.Cursor#close()
unsafe extern "C" fn close(data: *const c_void) -> abi::Failure {
    match cursor(data).close() { Ok(()) => abi::Failure::success(), Err(error) => failed(error) }
}
/// Issues one public SDK reference to the same original cursor object.
pub fn sdk_reference(cursor: Arc<dyn CrossProcessCursor>) -> abi::CursorReference {
    abi::CursorReference { issuer: std::ptr::from_ref(&ISSUER).cast(), data: Arc::into_raw(Arc::new(CursorRoot(cursor))).cast(),
        retain, release, count, position, move_to, columns, column_index,
        long, int, short, double, float, is_null, string, close, column_index_or_throw, extras, set_extras }
}
/// Borrows a capability issued by this same Framework owner, retaining its original cursor.
/// The comparison checks the issuer's layout identity before interpreting the object;
/// this is not an APP object-layout ABI or a second cursor registry.
///
/// # Safety
/// The complete borrowed capability is live for this synchronous call.
pub unsafe fn from_sdk_reference(reference: abi::CursorReference)
    -> Result<Arc<dyn CrossProcessCursor>, CursorFailure> {
    if reference.data.is_null() || !std::ptr::eq(reference.issuer, std::ptr::from_ref(&ISSUER).cast()) {
        return Err(CursorFailure::original(native_throwable_sdk::illegal_argument_message(
            Some(&"Cursor SDK reference is not issued by its Framework owner".to_utf16_vec()))));
    }
    Ok((*reference.data.cast::<CursorRoot>()).0.clone())
}

/// Original Cursor.getType on the same owner-issued cursor.
/// # Safety
/// The complete cursor reference stays live and output is writable for this call.
// API: M:android.database.Cursor#getType(int)
#[no_mangle]
pub unsafe extern "C" fn native_database_cursor_sdk_field_type(reference: *const abi::CursorReference,
    column: i32, output: *mut i32) -> abi::Failure {
    match from_sdk_reference(*reference).and_then(|cursor| cursor.field_type(column)) {
        Ok(value) => { *output = value; abi::Failure::success() }, Err(error) => failed(error),
    }
}

/// Original nullable Cursor.getBlob; no cell/type snapshot replaces the virtual call.
/// # Safety
/// Cursor, output and synchronous receiver stay live; receiver does not unwind.
// API: M:android.database.Cursor#getBlob(int)
#[no_mangle]
pub unsafe extern "C" fn native_database_cursor_sdk_blob(reference: *const abi::CursorReference,
    column: i32, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u8, usize)) -> abi::Failure {
    match from_sdk_reference(*reference).and_then(|cursor| cursor.blob(column)) {
        Ok(value) => {
            receive(output, value.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
                value.as_ref().map_or(0, Vec::len));
            abi::Failure::success()
        }, Err(error) => failed(error),
    }
}

static ISSUER: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
