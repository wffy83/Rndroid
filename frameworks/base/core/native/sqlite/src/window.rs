// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CursorWindow lifetime and start position, backed by the original shared libandroidfw owner.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(target_os = "android")]
use native_core_libart::native_close_guard as guard;
use native_utf16::EncodeUtf16 as _;
use super::error::Error;
use std::ffi::{c_char, c_void, CStr};
use std::sync::{Arc, Mutex};
use super::statements::Failure;
use super::connection::write_error;

use super::resource_ids as ids;
// CursorWindow.sCursorWindowSize, not SQLiteGlobal state.
fn window_size() -> Result<i32, Error> {
    use std::sync::atomic::{AtomicI32, Ordering};
    static SIZE: AtomicI32 = AtomicI32::new(-1);
    let mut size = SIZE.load(Ordering::Relaxed);
    if size < 0 {
        size = native_system_resources_client::Resources::system()
            .integer(ids::CONFIG_CURSORWINDOWSIZE)
            .map_err(|failure| Error::Original(failure.into_callback_failure()))?.wrapping_mul(1024);
        SIZE.store(size, Ordering::Relaxed);
    }
    Ok(size)
}

extern "C" {
    fn native_cursor_window_type(window: *mut c_void, row: i32, column: i32) -> i32;
    fn native_cursor_window_blob(window: *mut c_void, row: i32, column: i32, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
        fail: unsafe extern "C" fn(*mut c_void, i32, *const c_char));
    fn native_cursor_window_string(window: *mut c_void, row: i32, column: i32, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize),
        fail: unsafe extern "C" fn(*mut c_void, i32, *const c_char));
    fn native_cursor_window_create(name: *const c_char, size: i32, context: *mut c_void,
        fail: unsafe extern "C" fn(*mut c_void, i32, *const c_char)) -> *mut c_void;
    fn native_cursor_window_delete(window: *mut c_void);
    fn native_cursor_window_rows(window: *mut c_void) -> u32;
    fn native_cursor_window_clear(window: *mut c_void);
    #[cfg(target_os = "android")]
    fn native_cursor_window_name(window: *mut c_void, output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize));
    #[cfg(target_os = "android")]
    fn native_cursor_window_read_parcel(parcel: *mut c_void, context: *mut c_void,
        fail: unsafe extern "C" fn(*mut c_void, i32, *const c_char)) -> *mut c_void;
    #[cfg(target_os = "android")]
    fn native_cursor_window_write_parcel(window: *mut c_void, parcel: *mut c_void,
        context: *mut c_void, fail: unsafe extern "C" fn(*mut c_void, i32, *const c_char));
    fn native_cursor_window_long(window: *mut c_void, row: i32, column: i32,
        context: *mut c_void, fail: unsafe extern "C" fn(*mut c_void, i32, *const c_char)) -> i64;
    #[cfg(target_os = "android")]
    fn native_cursor_window_double(window: *mut c_void, row: i32, column: i32,
        context: *mut c_void, fail: unsafe extern "C" fn(*mut c_void, i32, *const c_char)) -> f64;
    #[cfg(target_os = "android")]
    fn native_cursor_window_set_columns(window: *mut c_void, columns: i32) -> bool;
    #[cfg(target_os = "android")]
    fn native_cursor_window_alloc_row(window: *mut c_void) -> bool;
    #[cfg(target_os = "android")]
    fn native_cursor_window_free_last_row(window: *mut c_void);
    #[cfg(target_os = "android")]
    fn native_cursor_window_put_null(window: *mut c_void, row: i32, column: i32) -> bool;
    #[cfg(target_os = "android")]
    fn native_cursor_window_put_long(window: *mut c_void, value: i64, row: i32, column: i32) -> bool;
    #[cfg(target_os = "android")]
    fn native_cursor_window_put_double(window: *mut c_void, value: f64, row: i32, column: i32) -> bool;
    #[cfg(target_os = "android")]
    fn native_cursor_window_put_blob(window: *mut c_void, value: *const u8, length: usize, row: i32, column: i32) -> bool;
    #[cfg(target_os = "android")]
    fn native_cursor_window_put_string(window: *mut c_void, value: *const u16, length: usize, row: i32, column: i32) -> bool;
    fn native_sqlite_fill_window(db: *mut rusqlite::ffi::sqlite3,
        statement: *mut rusqlite::ffi::sqlite3_stmt, window: *mut c_void,
        start: i32, required: i32, count_all: bool, context: *mut c_void,
        fail: unsafe extern "C" fn(*mut c_void, i32, *const c_char, *const c_char)) -> i64;
}
struct WindowState { raw: *mut c_void, start: i32, references: i32, name: Vec<u16> }
struct WindowObject {
    state: Mutex<WindowState>,
    #[cfg(target_os = "android")]
    guard: guard::CloseGuard,
}
impl std::ops::Deref for WindowObject {
    type Target = Mutex<WindowState>;
    fn deref(&self) -> &Self::Target { &self.state }
}
struct Reference<'a>(&'a WindowObject);
impl Drop for Reference<'_> { fn drop(&mut self) { self.0.release_reference(); } }
// An original SQLiteQuery window-use reference, independent of the object's Arc.
// Owning the Arc allows the calling query to borrow its window mutably while executing.
pub(super) struct QueryReference(Arc<WindowObject>);
impl Drop for QueryReference { fn drop(&mut self) { self.0.release_reference(); } }
impl WindowObject {
    fn acquire_reference(&self) -> Result<Reference<'_>, Error> {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.references <= 0 {
            let mut message: Vec<u16> = "attempt to re-open an already-closed object: ".to_utf16_vec();
            message.extend_from_slice(&state.name);
            message.extend(format!(" {{{:x}}}", state.raw as usize).encode_utf16());
            return Err(Error::Original(native_throwable_sdk::illegal_state_message(Some(&message))));
        }
        state.references = state.references.wrapping_add(1);
        Ok(Reference(self))
    }
    fn release_reference(&self) {
        let zero = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.references = state.references.wrapping_sub(1);
            state.references == 0
        };
        if zero { self.dispose(); }
    }
    fn dispose(&self) {
        #[cfg(target_os = "android")]
        self.guard.close();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.raw.is_null() {
            unsafe { native_cursor_window_delete(state.raw); }
            state.raw = std::ptr::null_mut();
        }
    }
}
// CursorWindow has one native allocation, shared by the cursor and each acquired Binder-reply
// reference. Every peer borrow is synchronous and serialized on this same allocation's lock.
unsafe impl Send for WindowState {}
#[derive(Clone)]
pub(super) struct Window { inner: Arc<WindowObject> }
impl Window {
    pub(super) fn field_type(&self, row: i32, column: i32) -> Result<i32, Error> {
        let _reference = self.inner.acquire_reference()?;
        let state = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(unsafe { native_cursor_window_type(state.raw, row.wrapping_sub(state.start), column) })
    }
    pub(super) fn blob(&self, row: i32, column: i32) -> Result<Option<Vec<u8>>, Error> {
        let _reference = self.inner.acquire_reference()?;
        let mut output = Transfer::<u8> { value: None, error: None };
        unsafe extern "C" fn receive(raw: *mut c_void, data: *const u8, length: usize) {
            let output = &mut *raw.cast::<Transfer<u8>>();
            if output.error.is_some() || data.is_null() { return; }
            let mut bytes = Vec::new();
            if bytes.try_reserve_exact(length).is_err() {
                output.error = Some(Error::Sqlite { code: 0,
                    message: "Native could not create new byte[]".to_owned() });
                return;
            }
            bytes.extend_from_slice(std::slice::from_raw_parts(data, length));
            output.value = Some(bytes);
        }
        let state = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        unsafe { native_cursor_window_blob(state.raw, row.wrapping_sub(state.start), column,
            (&mut output as *mut Transfer<u8>).cast(), receive, transfer_failure::<u8>); }
        output.error.map_or(Ok(output.value), Err)
    }
    pub(super) fn string(&self, row: i32, column: i32) -> Result<Option<Vec<u16>>, Error> {
        let _reference = self.inner.acquire_reference()?;
        let mut output = Transfer::<u16> { value: None, error: None };
        unsafe extern "C" fn receive(raw: *mut c_void, data: *const u16, length: usize) {
            let output = &mut *raw.cast::<Transfer<u16>>();
            if output.error.is_none() && !data.is_null() {
                output.value = Some(std::slice::from_raw_parts(data, length).to_vec());
            }
        }
        let state = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        unsafe { native_cursor_window_string(state.raw, row.wrapping_sub(state.start), column,
            (&mut output as *mut Transfer<u16>).cast(), receive, transfer_failure::<u16>); }
        output.error.map_or(Ok(output.value), Err)
    }
    pub(super) fn new(units: &[u16]) -> Result<Self, Error> {
        let size = window_size()?;
        if size < 0 { return Err(Error::IllegalArgument("Window size cannot be less than 0".to_owned())); }
        let name_units = if units.is_empty() {
            &[60, 117, 110, 110, 97, 109, 101, 100, 62]
        } else { units };
        let name = super::connection::modified_utf8(name_units);
        #[cfg(target_os = "android")]
        let guard = guard::CloseGuard::get();
        let mut failure: Option<Error> = None;
        let raw = unsafe { native_cursor_window_create(name.as_ptr(), size,
            (&mut failure as *mut Option<Error>).cast(), window_failure) };
        if let Some(error) = failure { return Err(error); }
        assert!(!raw.is_null(), "CursorWindow native creation returned null without exception");
        Self::from_peer(raw, 0, name_units.to_vec(), #[cfg(target_os = "android")] guard)
    }
    fn from_peer(raw: *mut c_void, start: i32, name: Vec<u16>,
        #[cfg(target_os = "android")] guard: guard::CloseGuard) -> Result<Self, Error> {
        let object = Arc::new(WindowObject {
            state: Mutex::new(WindowState { raw, start, references: 1, name }),
            #[cfg(target_os = "android")]
            guard,
        });
        #[cfg(target_os = "android")]
        {
            if let Err(status) = object.guard.open_literal(guard::Closer::CursorWindowClose, None) {
                return Err(Error::Original(if status == -12 { native_throwable_sdk::out_of_memory_failure() }
                    else { native_handler_runtime::CallbackFailure::new(std::io::Error::from_raw_os_error(-status)) }));
            }
        }
        Ok(Self { inner: object })
    }
    pub(super) fn close(&self) { self.inner.release_reference(); }
    pub(super) fn acquire_for_query(&self) -> Result<QueryReference, Error> {
        let reference = self.inner.acquire_reference()?;
        std::mem::forget(reference);
        Ok(QueryReference(self.inner.clone()))
    }
    pub(super) fn clear(&self) -> Result<(), Error> {
        let _reference = self.inner.acquire_reference()?;
        let mut state = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.start = 0;
        unsafe { native_cursor_window_clear(state.raw); }
        Ok(())
    }
    pub(super) fn start_position(&self) -> i32 {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).start
    }
    pub(super) fn row_count(&self) -> Result<i32, Error> {
        let _reference = self.inner.acquire_reference()?;
        let state = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(unsafe { native_cursor_window_rows(state.raw) } as i32)
    }
    pub(super) fn bounds(&self) -> (i32, i32) {
        let state = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (state.start, unsafe { native_cursor_window_rows(state.raw) } as i32)
    }
    pub(super) fn long(&self, row: i32, column: i32) -> Result<i64, Error> {
        let _reference = self.inner.acquire_reference()?;
        let mut failure: Option<Error> = None;
        let state = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let result = unsafe { native_cursor_window_long(state.raw, row.wrapping_sub(state.start), column,
            (&mut failure as *mut Option<Error>).cast(), window_failure) };
        failure.map_or(Ok(result), Err)
    }
    #[cfg(target_os = "android")]
    pub(super) fn double(&self, row: i32, column: i32) -> Result<f64, Error> {
        let _reference = self.inner.acquire_reference()?;
        let mut failure = None;
        let state = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let value = unsafe { native_cursor_window_double(state.raw, row.wrapping_sub(state.start), column,
            (&mut failure as *mut Option<Error>).cast(), window_failure) };
        failure.map_or(Ok(value), Err)
    }
    #[cfg(target_os = "android")]
    pub(super) fn cell(&self, row: i32, column: i32)
        -> Result<crate::native_database_cursor::contract::Cell, Error> {
        use crate::native_database_cursor::contract::Cell;
        match self.field_type(row, column)? {
            0 => Ok(Cell::Null),
            1 => self.long(row, column).map(Cell::Long),
            2 => self.double(row, column).map(Cell::Double),
            4 => self.blob(row, column).map(Cell::Blob),
            _ => self.string(row, column).map(Cell::String),
        }
    }
    #[cfg(target_os = "android")]
    pub(super) fn read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>) -> Result<Self, Error> {
        use binder::unstable_api::AsNative;
        let start = native_binder_death::proxy::read_int(parcel);
        let guard = guard::CloseGuard::get();
        let mut failure = None;
        let raw = unsafe { native_cursor_window_read_parcel(parcel.as_native().cast_mut().cast(),
            (&mut failure as *mut Option<Error>).cast(), window_failure) };
        if let Some(failure) = failure { return Err(failure); }
        assert!(!raw.is_null(), "CursorWindow Parcel creation returned null without exception");
        // nativeGetName runs after constructing the original peer, before opening the guard.
        let mut name = Vec::new();
        // ABI-INTEROP: nativeGetName
        unsafe extern "C" fn receive_name(output: *mut c_void, units: *const u16, length: usize) {
            (*output.cast::<Vec<u16>>()).extend_from_slice(std::slice::from_raw_parts(units, length));
        }
        unsafe { native_cursor_window_name(raw, (&mut name as *mut Vec<u16>).cast(), receive_name); }
        Self::from_peer(raw, start, name, guard)
    }
    #[cfg(target_os = "android")]
    pub(super) fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>,
        return_value: bool) -> Result<(), Error> {
        use binder::unstable_api::AsNative;
        let _reference = self.inner.acquire_reference()?;
        let state = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        native_binder_death::proxy::write_int(parcel, state.start).map_err(|failure| Error::Original(
            native_binder_failure_sdk::status_to_callback_failure(failure)))?;
        let mut failure = None;
        unsafe { native_cursor_window_write_parcel(state.raw, parcel.as_native_mut().cast(),
            (&mut failure as *mut Option<Error>).cast(), window_failure); }
        drop(state);
        if let Some(failure) = failure { return Err(failure); }
        // Java's finally releases this temporary use before its flags-dependent normal tail.
        drop(_reference);
        // Parcelable.PARCELABLE_WRITE_RETURN_VALUE releases the descriptor's acquired
        // SQLiteClosable reference on the normal tail only.
        if return_value { self.inner.release_reference(); }
        Ok(())
    }
    #[cfg(target_os = "android")]
    pub(super) fn acquired_object(&self) -> Arc<dyn crate::native_database_cursor::contract::CursorWindow> {
        self.inner.clone()
    }
}
#[cfg(target_os = "android")]
impl WindowObject {
    fn borrowed_object(&self) -> Window {
        // WindowObject is constructed exclusively inside the original Window's Arc.
        // This synchronous sibling-owner borrow retains that SAME allocation, no new window.
        let pointer = self as *const Self;
        unsafe { Arc::increment_strong_count(pointer); Window { inner: Arc::from_raw(pointer) } }
    }
}
#[cfg(target_os = "android")]
impl crate::native_database_cursor::contract::CursorWindow for WindowObject {
    fn start_position(&self) -> i32 { self.borrowed_object().start_position() }
    fn row_count(&self) -> Result<i32, crate::native_database_cursor::contract::CursorFailure> {
        self.borrowed_object().row_count().map_err(Error::into_cursor_failure)
    }
    fn long(&self, row: i32, column: i32)
        -> Result<i64, crate::native_database_cursor::contract::CursorFailure> {
        self.borrowed_object().long(row, column).map_err(Error::into_cursor_failure)
    }
    fn string(&self, row: i32, column: i32)
        -> Result<Option<Vec<u16>>, crate::native_database_cursor::contract::CursorFailure> {
        self.borrowed_object().string(row, column).map_err(Error::into_cursor_failure)
    }
    fn double(&self, row: i32, column: i32)
        -> Result<f64, crate::native_database_cursor::contract::CursorFailure> {
        self.borrowed_object().double(row, column).map_err(Error::into_cursor_failure)
    }
    fn cell(&self, row: i32, column: i32)
        -> Result<crate::native_database_cursor::contract::Cell, crate::native_database_cursor::contract::CursorFailure> {
        self.borrowed_object().cell(row, column).map_err(Error::into_cursor_failure)
    }
    fn field_type(&self, row: i32, column: i32)
        -> Result<i32, crate::native_database_cursor::contract::CursorFailure> {
        self.borrowed_object().field_type(row, column).map_err(Error::into_cursor_failure)
    }
    fn blob(&self, row: i32, column: i32)
        -> Result<Option<Vec<u8>>, crate::native_database_cursor::contract::CursorFailure> {
        self.borrowed_object().blob(row, column).map_err(Error::into_cursor_failure)
    }
    fn write_to_parcel(&self, output: &mut binder::binder_impl::BorrowedParcel<'_>, return_value: bool)
        -> Result<(), crate::native_database_cursor::contract::CursorFailure> {
        self.borrowed_object().write_to_parcel(output, return_value).map_err(Error::into_cursor_failure)
    }
    fn acquire_reference(&self) -> Result<(), crate::native_database_cursor::contract::CursorFailure> {
        let reference = WindowObject::acquire_reference(self).map_err(Error::into_cursor_failure)?;
        // The original bulk descriptor owns this SQLiteClosable reference, not the Arc.
        std::mem::forget(reference);
        Ok(())
    }
    fn release_reference(&self) { WindowObject::release_reference(self); }
    fn clear(&self) -> Result<(), crate::native_database_cursor::contract::CursorFailure> {
        self.borrowed_object().clear().map_err(Error::into_cursor_failure)
    }
    fn set_start(&self, position: i32) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).start = position;
    }
    fn set_columns(&self, columns: i32) -> Result<bool, crate::native_database_cursor::contract::CursorFailure> {
        let _reference = WindowObject::acquire_reference(self).map_err(Error::into_cursor_failure)?;
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(unsafe { native_cursor_window_set_columns(state.raw, columns) })
    }
    fn alloc_row(&self) -> Result<bool, crate::native_database_cursor::contract::CursorFailure> {
        let _reference = WindowObject::acquire_reference(self).map_err(Error::into_cursor_failure)?;
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(unsafe { native_cursor_window_alloc_row(state.raw) })
    }
    fn free_last_row(&self) -> Result<(), crate::native_database_cursor::contract::CursorFailure> {
        let _reference = WindowObject::acquire_reference(self).map_err(Error::into_cursor_failure)?;
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        unsafe { native_cursor_window_free_last_row(state.raw); }
        Ok(())
    }
    fn put(&self, row: i32, column: i32, value: crate::native_database_cursor::contract::Cell)
        -> Result<bool, crate::native_database_cursor::contract::CursorFailure> {
        use crate::native_database_cursor::contract::Cell;
        let _reference = WindowObject::acquire_reference(self).map_err(Error::into_cursor_failure)?;
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let row = row.wrapping_sub(state.start);
        Ok(unsafe { match value {
            Cell::Null | Cell::Blob(None) | Cell::String(None) => native_cursor_window_put_null(state.raw, row, column),
            Cell::Long(value) => native_cursor_window_put_long(state.raw, value, row, column),
            Cell::Double(value) => native_cursor_window_put_double(state.raw, value, row, column),
            Cell::Blob(Some(value)) => native_cursor_window_put_blob(state.raw, value.as_ptr(), value.len(), row, column),
            Cell::String(Some(value)) => native_cursor_window_put_string(state.raw, value.as_ptr(), value.len(), row, column),
        } })
    }
}
impl Drop for WindowObject {
    fn drop(&mut self) {
        #[cfg(target_os = "android")]
        {
            use crate::native_database_cursor::abstract_cursor::{report_finalizer_failure, warn_close_guard};
            // Original CursorWindow.finalize: reporter failure prevents dispose. Its
            // Throwable escapes to Daemons; native cleanup must not silently replace it.
            report_finalizer_failure(warn_close_guard(&self.guard).map(|()| self.dispose()));
        }
        #[cfg(not(target_os = "android"))]
        self.dispose();
    }
}
struct Transfer<T> { value: Option<Vec<T>>, error: Option<Error> }
unsafe extern "C" fn transfer_failure<T>(raw: *mut c_void, kind: i32, message: *const c_char) {
    let output = &mut *raw.cast::<Transfer<T>>();
    window_failure((&mut output.error as *mut Option<Error>).cast(), kind, message);
}
pub(super) struct Fill<'a> {
    pub window: &'a mut Window,
    pub start: i32,
    pub required: i32,
    pub count_all: bool,
}
unsafe extern "C" fn window_failure(raw: *mut c_void, kind: i32, message: *const c_char) {
    let message = CStr::from_ptr(message).to_string_lossy().into_owned();
    // The original C++ throw sites supply the concrete constructor selection, not a
    // diagnostic class-name guess. Their ASCII/formatted error messages cross once.
    #[cfg(target_os = "android")]
    let failure = {
        let units: Vec<u16> = message.to_utf16_vec();
        match kind {
            0 => Error::Sqlite { code: 0, message },
            1 => Error::Original(native_throwable_sdk::illegal_state_message(Some(&units))),
            2 => Error::Original(crate::native_database_cursor::window_allocation(&units).original),
            3 => Error::Original(native_throwable_sdk::runtime_exception_message(Some(&units))),
            _ => unreachable!("original CursorWindow C++ constructor selection"),
        }
    };
    #[cfg(not(target_os = "android"))]
    let failure = match kind {
        0 => Error::Sqlite { code: 0, message },
        1 => Error::Invalid(message),
        _ => Error::Other(message),
    };
    *raw.cast::<Option<Error>>() = Some(failure);
}
unsafe extern "C" fn sql_failure(raw: *mut c_void, code: i32, message: *const c_char, detail: *const c_char) {
    let message = if message.is_null() { String::new() } else { CStr::from_ptr(message).to_string_lossy().into_owned() };
    let detail = if detail.is_null() { String::new() } else { CStr::from_ptr(detail).to_string_lossy().into_owned() };
    *raw.cast::<Option<Failure>>() = Some(Failure::Sqlite { code,
        message: format!("{detail} (code {code}) {message}") });
}
impl Fill<'_> {
    pub(super) fn execute(self, db: *mut rusqlite::ffi::sqlite3,
        statement: *mut rusqlite::ffi::sqlite3_stmt) -> Result<i32, Failure> {
        // Direct low-level fill callers also hold a peer use during the C++ operation;
        // SQLiteQuery already acquired its enclosing use before connection acquisition.
        let _reference = self.window.inner.acquire_reference()?;
        let mut failure: Option<Failure> = None;
        let mut state = self.window.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let result = unsafe { native_sqlite_fill_window(db, statement, state.raw,
            self.start, self.required, self.count_all,
            (&mut failure as *mut Option<Failure>).cast(), sql_failure) };
        if let Some(error) = failure { return Err(error); }
        state.start = (result >> 32) as i32;
        Ok(result as i32)
    }
}
/// # Safety
/// Borrowed UTF-16 name and writable error buffer; returns a unique window identity.
#[no_mangle]
pub unsafe extern "C" fn native_framework_cursor_window_create(name: *const u16, length: usize,
    error: *mut c_char, capacity: usize) -> *mut c_void {
    let units = if length == 0 { &[] } else { std::slice::from_raw_parts(name, length) };
    let result = Window::new(units).map(|window| Box::into_raw(Box::new(window)).cast());
    match result { Ok(raw) => raw, Err(e) => { write_error(error, capacity, &e); std::ptr::null_mut() } }
}
/// # Safety
/// Consumes the unique window after all synchronous borrows have ended.
#[no_mangle]
pub unsafe extern "C" fn native_framework_cursor_window_drop(raw: *mut c_void) {
    let window = Box::from_raw(raw.cast::<Window>());
    window.close();
    drop(window);
}
/// # Safety
/// Live window and writable start/rows outputs.
#[no_mangle]
pub unsafe extern "C" fn native_framework_cursor_window_bounds(raw: *const c_void, start: *mut i32, rows: *mut i32) {
    let window = &*raw.cast::<Window>();
    (*start, *rows) = window.bounds();
}
/// # Safety
/// Live window and writable result/error storage; row is an absolute cursor position.
#[no_mangle]
pub unsafe extern "C" fn native_framework_cursor_window_long(raw: *const c_void, row: i32, column: i32,
    value: *mut i64, error: *mut c_char, capacity: usize) -> bool {
    let window = &*raw.cast::<Window>();
    match window.long(row, column) {
        Ok(result) => { *value = result; true }
        Err(e) => { write_error(error, capacity, &e); false }
    }
}
