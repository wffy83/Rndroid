// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless APP public Cursor SDK. All operations target the original Framework cursor.
use native_database_cursor_abi as abi;
use native_handler_runtime::CallbackFailure;
use native_sqlite_error_class::DatabaseExceptionClass;
use std::ffi::c_void;
pub use native_database_cursor_abi::{AbstractCursorConstructor, CursorDispatch, PositionReference, Text,
    TextReceiver, TextArrayReceiver, Failure};

extern "C" {
    fn native_matrix_cursor_sdk_new(columns: *const Text, count: usize, present: bool,
        capacity: i32, output: *mut abi::CursorReference) -> abi::Failure;
    fn native_matrix_cursor_sdk_add_row(cursor: *const abi::CursorReference, values: *const Text,
        count: usize, present: bool) -> abi::Failure;
    fn native_abstract_cursor_sdk_new(constructor: *const AbstractCursorConstructor,
        source: *const native_application_abi::Reference, output: *mut abi::CursorReference) -> abi::Failure;
}

/// A retained original failure, with producer-declared SQLite catch membership.
pub struct CursorError {
    class: DatabaseExceptionClass,
    remote_exception: bool,
    java_exception: bool,
    original: CallbackFailure,
}
impl CursorError {
    /// Matches only an original declared SQLiteException/subclass.
    pub fn is_sqlite_exception(&self) -> bool { self.class.is_sqlite_exception() }
    /// Matches only the original Binder producer's RemoteException fact.
    pub fn is_remote_exception(&self) -> bool { self.remote_exception }
    /// Matches the original catch(Exception); opaque Native failures and Error remain false.
    pub fn is_java_exception(&self) -> bool { self.java_exception }
    /// Transfers the same failure to the caller's uncaught boundary.
    pub fn into_callback_failure(self) -> CallbackFailure { self.original }
    /// Transfers this same SQL/Remote failure to an actual subclass/Provider API result.
    /// The resident Framework then retains the supplying APP code root, without rebuilding it.
    pub fn into_failure(self) -> Failure {
        Failure { original: self.original.into_owned_handle(), class: self.class as i32,
            remote_exception: self.remote_exception, java_exception: self.java_exception }
    }
}
/// Transfers an actual subclass callback's Throwable without guessing its SQL/Remote type.
/// The resident issuer reads the original producer facts and adds its outer Application root.
pub fn dispatch_failure(original: CallbackFailure) -> Failure {
    Failure { original: original.into_owned_handle(), class: DatabaseExceptionClass::Unknown as i32,
        remote_exception: false, java_exception: false }
}
impl std::fmt::Debug for CursorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CursorError").field("class", &self.class)
            .field("original", &self.original).finish()
    }
}
impl std::fmt::Display for CursorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.original, f)
    }
}
impl std::error::Error for CursorError {}
fn checked(failure: abi::Failure) -> Result<(), CursorError> {
    if failure.original.is_null() { Ok(()) } else {
        Err(CursorError { class: DatabaseExceptionClass::from_abi(failure.class),
            remote_exception: failure.remote_exception, java_exception: failure.java_exception,
            original: unsafe { CallbackFailure::from_owned_handle(failure.original) } })
    }
}
impl CursorError {
    /// Adopts the original shared owner's failure and declared SQL exception class.
    /// # Safety
    /// A non-null failure transfers exactly one live shared Runtime failure lease.
    pub unsafe fn from_owned(failure: abi::Failure) -> Result<(), Self> { checked(failure) }
}

/// Opaque original Cursor, retained independently of its explicit close state.
pub struct Cursor(abi::CursorReference);
// The issuing Framework cursor serializes its original mutable state. Callback code and
// data remain rooted by that issued capability through each call and its release return.
unsafe impl Send for Cursor {}
unsafe impl Sync for Cursor {}
impl Clone for Cursor {
    fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data); } Self(self.0) }
}
impl Drop for Cursor {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data); } }
}
impl Cursor {
    /// Original getExtras, retaining the same nullable Bundle returned by this cursor.
    pub fn extras(&self) -> Result<Option<native_bundle_object_client::Bundle>, CursorError> {
        let mut output = std::mem::MaybeUninit::uninit();
        checked(unsafe { (self.0.extras)(self.0.data, output.as_mut_ptr()) })?;
        let value: *const c_void = unsafe { output.assume_init() };
        Ok(if value.is_null() { None } else {
            Some(unsafe { native_bundle_object_client::Bundle::from_owned(value) })
        })
    }
    /// Original setExtras borrows the same Bundle; null restores the local superclass EMPTY.
    pub fn set_extras(&self, extras: Option<&native_bundle_object_client::Bundle>) -> Result<(), CursorError> {
        checked(unsafe { (self.0.set_extras)(self.0.data,
            extras.map_or(std::ptr::null(), |bundle| bundle.as_owner_reference())) })
    }
    /// Original virtual lookup, including the missing-column diagnostic and original exception.
    pub fn column_index_or_throw(&self, name: &[u16]) -> Result<i32, CursorError> {
        let mut output = 0;
        checked(unsafe { (self.0.column_index_or_throw)(self.0.data,
            Text { data: name.as_ptr(), length: name.len() }, &mut output) })?;
        Ok(output)
    }
    /// Original setNotificationUri on this same cursor and original resolver.
    /// The ABI loans avoid a ResolverSDK -> CursorClient -> ResolverSDK dependency cycle;
    /// they are issued by the SAME retained SDK objects, never reconstituted private state.
    pub fn set_notification_uri(&self, resolver: &native_content_resolver_abi::Resolver,
        uri: &native_uri_abi::UriReference) -> Result<(), CursorError> {
        extern "C" {
            fn native_database_cursor_sdk_set_notification_uri(cursor: *const abi::CursorReference,
                resolver: *const native_content_resolver_abi::Resolver,
                uri: *const native_uri_abi::UriReference) -> abi::Failure;
        }
        checked(unsafe { native_database_cursor_sdk_set_notification_uri(&self.0, resolver, uri) })
    }
    /// Constructs the original empty MatrixCursor on Framework's inherited state.
    /// Nullable projection entries remain nullable; initial capacity uses the original
    /// minimum-one rule. This selected capability does not expose row mutation methods.
    pub fn new_matrix_cursor(columns: Option<&[Option<&[u16]>]>, capacity: i32)
        -> Result<Self, CursorError> {
        let views = columns.map(|columns| columns.iter().map(|column| column.map_or(
            Text { data: std::ptr::null(), length: 0 },
            |column| Text { data: column.as_ptr(), length: column.len() })).collect::<Vec<_>>());
        let mut output = std::mem::MaybeUninit::uninit();
        checked(unsafe { native_matrix_cursor_sdk_new(
            views.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
            views.as_ref().map_or(0, Vec::len), views.is_some(), capacity, output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned(output.assume_init()) })
    }
    /// Original MatrixCursor.addRow(Object[]) for the actual Settings String/null cells.
    /// Values are stored by the original Framework MatrixCursor, not an APP row facade.
    pub fn add_matrix_row(&self, values: Option<&[Option<&[u16]>]>) -> Result<(), CursorError> {
        let views = values.map(|values| values.iter().map(|value| value.map_or(
            Text { data: std::ptr::null(), length: 0 },
            |value| Text { data: value.as_ptr(), length: value.len() })).collect::<Vec<_>>());
        checked(unsafe { native_matrix_cursor_sdk_add_row(&self.0,
            views.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
            views.as_ref().map_or(0, Vec::len), views.is_some()) })
    }

    /// Runs the original AbstractCursor superclass constructor, then this actual
    /// APP subclass body. Framework retains its single inherited state and the supplying
    /// Application image until after every APP callback/reference release returns.
    /// # Safety
    /// Constructor arguments live for the synchronous call. Success transfers one valid,
    /// thread-safe CursorDispatch; callbacks cannot unwind. source is the actual supplying
    /// Application for an APP callback; None is only for permanently resident code.
    pub unsafe fn new_abstract_cursor(constructor: &AbstractCursorConstructor,
        source: Option<&native_application_abi::Reference>) -> Result<Self, CursorError> {
        let mut output = std::mem::MaybeUninit::uninit();
        checked(unsafe { native_abstract_cursor_sdk_new(constructor,
            source.map_or(std::ptr::null(), |source| source), output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned(output.assume_init()) })
    }
    /// Adopts one original owner-issued reference, without querying or copying its state.
    ///
    /// # Safety
    /// The complete capability is live and transfers exactly one owned reference.
    pub unsafe fn from_owned(reference: abi::CursorReference) -> Self { Self(reference) }
    /// Borrows this same SDK capability for one synchronous API call.
    pub fn as_c_reference(&self) -> abi::CursorReference { self.0 }
    /// Transfers this same owned SDK reference to a public API result receiver.
    pub fn into_c_reference(self) -> abi::CursorReference {
        let value = self.0;
        std::mem::forget(self);
        value
    }
    /// Original Cursor.getCount, including lazy SQL execution and failures.
    pub fn count(&self) -> Result<i32, CursorError> {
        let mut count = 0;
        checked(unsafe { (self.0.count)(self.0.data, &mut count) })?;
        Ok(count)
    }
    /// Original Cursor.getPosition.
    pub fn position(&self) -> i32 { unsafe { (self.0.position)(self.0.data) } }
    /// Original AbstractCursor.isLast: one virtual getCount, then the live position.
    pub fn is_last(&self) -> Result<bool, CursorError> {
        let count = self.count()?;
        Ok(self.position() == count.wrapping_sub(1) && count != 0)
    }
    /// Original nullable column-name entries from the same cursor's virtual array.
    pub fn column_names(&self) -> Result<Vec<Option<Vec<u16>>>, CursorError> {
        // API: M:android.database.Cursor#getColumnNames()
        unsafe extern "C" fn receive(output: *mut c_void, values: *const Text, count: usize) {
            let values = if count == 0 { &[] } else { std::slice::from_raw_parts(values, count) };
            *output.cast::<Vec<Option<Vec<u16>>>>() = values.iter().map(|value| {
                if value.data.is_null() { None } else {
                    Some(std::slice::from_raw_parts(value.data, value.length).to_vec())
                }
            }).collect();
        }
        let mut values = Vec::new();
        checked(unsafe { (self.0.columns)(self.0.data,
            (&mut values as *mut Vec<Option<Vec<u16>>>).cast(), receive) })?;
        Ok(values)
    }
    /// Original virtual getType, not a type inferred from getString or copied SQL.
    pub fn field_type(&self, column: i32) -> Result<i32, CursorError> {
        extern "C" { fn native_database_cursor_sdk_field_type(reference: *const abi::CursorReference,
            column: i32, output: *mut i32) -> Failure; }
        let mut value = 0;
        checked(unsafe { native_database_cursor_sdk_field_type(&self.0, column, &mut value) })?;
        Ok(value)
    }
    /// Original nullable getBlob, preserving the window's conversion/error behavior.
    pub fn blob(&self, column: i32) -> Result<Option<Vec<u8>>, CursorError> {
        extern "C" { fn native_database_cursor_sdk_blob(reference: *const abi::CursorReference,
            column: i32, output: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const u8, usize)) -> Failure; }
        unsafe extern "C" fn receive(output: *mut c_void, data: *const u8, length: usize) {
            *output.cast::<Option<Vec<u8>>>() = if data.is_null() { None }
                else { Some(std::slice::from_raw_parts(data, length).to_vec()) };
        }
        let mut value = None;
        checked(unsafe { native_database_cursor_sdk_blob(&self.0, column,
            (&mut value as *mut Option<Vec<u8>>).cast(), receive) })?;
        Ok(value)
    }
    /// Original Cursor.moveToPosition.
    pub fn move_to_position(&self, position: i32) -> Result<bool, CursorError> {
        let mut moved = false;
        checked(unsafe { (self.0.move_to)(self.0.data, position, &mut moved) })?;
        Ok(moved)
    }
    /// Original Cursor.moveToFirst, not a count-based empty-result substitute.
    pub fn move_to_first(&self) -> Result<bool, CursorError> { self.move_to_position(0) }
    /// Original Cursor.moveToNext uses the same cursor's current mPos.
    pub fn move_to_next(&self) -> Result<bool, CursorError> {
        self.move_to_position(self.position().wrapping_add(1))
    }
    /// Original AbstractCursor.isAfterLast, including its count-zero special case.
    pub fn is_after_last(&self) -> Result<bool, CursorError> {
        if self.count()? == 0 { return Ok(true); }
        // Preserve the original second virtual getCount after the field read;
        // neither an APP override nor its failure is elided by a cached result.
        let position = self.position();
        Ok(position == self.count()?)
    }
    /// Original getColumnIndex returns -1 when the name is missing.
    pub fn column_index(&self, name: &[u16]) -> Result<i32, CursorError> {
        let mut column = -1;
        checked(unsafe { (self.0.column_index)(self.0.data,
            abi::Text { data: name.as_ptr(), length: name.len() }, &mut column) })?;
        Ok(column)
    }
    /// Original getLong's window conversion at the current row.
    pub fn long(&self, column: i32) -> Result<i64, CursorError> {
        let mut value = 0;
        checked(unsafe { (self.0.long)(self.0.data, column, &mut value) })?;
        Ok(value)
    }
    /// Original virtual getInt, including an APP cursor's concrete override.
    pub fn int(&self, column: i32) -> Result<i32, CursorError> {
        let mut value = 0;
        checked(unsafe { (self.0.int)(self.0.data, column, &mut value) })?;
        Ok(value)
    }
    /// Original virtual getShort.
    pub fn short(&self, column: i32) -> Result<i16, CursorError> {
        let mut value = 0;
        checked(unsafe { (self.0.short)(self.0.data, column, &mut value) })?;
        Ok(value)
    }
    /// Original virtual getDouble.
    pub fn double(&self, column: i32) -> Result<f64, CursorError> {
        let mut value = 0.;
        checked(unsafe { (self.0.double)(self.0.data, column, &mut value) })?;
        Ok(value)
    }
    /// Original virtual getFloat.
    pub fn float(&self, column: i32) -> Result<f32, CursorError> {
        let mut value = 0.;
        checked(unsafe { (self.0.float)(self.0.data, column, &mut value) })?;
        Ok(value)
    }
    /// Original virtual isNull.
    pub fn is_null(&self, column: i32) -> Result<bool, CursorError> {
        let mut value = false;
        checked(unsafe { (self.0.is_null)(self.0.data, column, &mut value) })?;
        Ok(value)
    }
    /// Original nullable getString, preserving its UTF-16 units.
    pub fn string(&self, column: i32) -> Result<Option<Vec<u16>>, CursorError> {
        // API: M:android.database.Cursor#getString(int)
        unsafe extern "C" fn receive(output: *mut c_void, value: abi::Text) {
            *output.cast::<Option<Vec<u16>>>() = if value.data.is_null() { None } else {
                Some(std::slice::from_raw_parts(value.data, value.length).to_vec())
            };
        }
        let mut value = None;
        checked(unsafe { (self.0.string)(self.0.data, column,
            (&mut value as *mut Option<Vec<u16>>).cast(), receive) })?;
        Ok(value)
    }
    /// Original close, distinct from releasing the opaque SDK reference.
    pub fn close(&self) -> Result<(), CursorError> { checked(unsafe { (self.0.close)(self.0.data) }) }
}
