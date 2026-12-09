// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original APP AbstractCursor subclass binding. Framework alone owns inherited state;
//! the APP supplies its actual immutable fields/virtuals and its published image code root.
use crate::native_database_cursor::{abstract_cursor::{AbstractCursor, report_finalizer_failure},
    contract::{Cell, CrossProcessCursor, CursorFailure, CursorNotificationResolver, CursorObserver, CursorWindow}};
use native_database_cursor_abi as abi;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_sqlite_error_class::DatabaseExceptionClass;
use std::{ffi::c_void, sync::Arc};

struct ForeignCursor {
    superclass: Arc<AbstractCursor>,
    dispatch: abi::CursorDispatch,
    // Last: the APP object's release must return into resident Framework before code unload.
    source: Option<Reference>,
}
// The constructor contract requires immutable/thread-safe actual APP fields. Each virtual
// receives a value read from Framework's one inherited position; no private Rust layout is read.
unsafe impl Send for ForeignCursor {}
unsafe impl Sync for ForeignCursor {}

fn checked(failure: abi::Failure) -> Result<(), CursorFailure> {
    if failure.original.is_null() { return Ok(()); }
    let original = unsafe { CallbackFailure::from_owned_handle(failure.original) };
    let declared = DatabaseExceptionClass::from_abi(failure.class);
    let mut result = CursorFailure::original(original);
    if declared != DatabaseExceptionClass::Unknown { result.class = declared; }
    Err(result)
}
// API: F:android.database.AbstractCursor#mPos
unsafe extern "C" fn retain_position(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<AbstractCursor>());
}
// API: F:android.database.AbstractCursor#mPos
unsafe extern "C" fn release_position(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<AbstractCursor>()));
}
// API: F:android.database.AbstractCursor#mPos
unsafe extern "C" fn get_position(data: *const c_void) -> i32 {
    (*data.cast::<AbstractCursor>()).position()
}
// API: F:android.database.AbstractCursor#mPos
unsafe extern "C" fn set_position(data: *const c_void, value: i32) {
    (*data.cast::<AbstractCursor>()).set_position_field(value);
}

// API: C:android.database.AbstractCursor#<init>()
/// Constructs the one original superclass, then executes the actual subclass body.
/// A failed body keeps its primary Throwable and its supplying image through release;
/// the superclass finalizer's secondary failure is logged at the original Daemons boundary.
/// # Safety
/// Constructor/context/source stay live for the call. construct cannot unwind and success
/// initializes exactly one owned, thread-safe dispatch; failure does not initialize output.
/// APP callbacks supply their actual Application Reference; null source is resident code only.
#[no_mangle]
pub unsafe extern "C" fn native_abstract_cursor_sdk_new(constructor: *const abi::AbstractCursorConstructor,
    source: *const Reference, output: *mut abi::CursorReference) -> abi::Failure {
    // Clone before the first APP entry, not in an APP object's eventual destructor.
    let source = unsafe { source.as_ref() }.cloned();
    let superclass = match AbstractCursor::new() {
        Ok(value) => value,
        Err(error) => return crate::native_database_cursor::sdk_failure(error),
    };
    let position = abi::PositionReference { data: Arc::as_ptr(&superclass).cast(),
        retain: retain_position, release: release_position, get: get_position, set: set_position };
    let mut dispatch = std::mem::MaybeUninit::uninit();
    let failure = unsafe { ((*constructor).construct)((*constructor).context, &position, dispatch.as_mut_ptr()) };
    if let Err(error) = checked(failure) {
        // ResourcePathCursor inherits close(), including for an incompletely initialized body.
        report_finalizer_failure(superclass.finalize(|| superclass.close()));
        return crate::native_database_cursor::sdk_failure(error);
    }
    let cursor = Arc::new(ForeignCursor { superclass, dispatch: unsafe { dispatch.assume_init() }, source });
    unsafe { output.write(crate::native_database_cursor::sdk_reference(cursor)); }
    abi::Failure::success()
}

impl ForeignCursor {
    fn number<T: Default>(&self, column: i32,
        call: unsafe extern "C" fn(*const c_void, i32, i32, *mut T) -> abi::Failure)
        -> Result<T, CursorFailure> {
        let mut value = T::default();
        checked(unsafe { call(self.dispatch.context, self.superclass.position(), column, &mut value) })?;
        Ok(value)
    }
}
impl CrossProcessCursor for ForeignCursor {
    fn extras(&self) -> Result<Option<crate::native_bundle_object::BundleReference>, CursorFailure> {
        Ok(Some(self.superclass.extras()))
    }
    fn set_extras(&self, extras: Option<crate::native_bundle_object::BundleReference>) -> Result<(), CursorFailure> {
        self.superclass.set_extras(extras); Ok(())
    }
    fn count(&self) -> Result<i32, CursorFailure> {
        let mut value = 0;
        checked(unsafe { (self.dispatch.count)(self.dispatch.context, &mut value) })?;
        Ok(value)
    }
    fn position(&self) -> i32 { self.superclass.position() }
    fn move_to(&self, position: i32) -> Result<bool, CursorFailure> {
        self.superclass.move_to(position, || self.count(), |old, new| self.on_move(old, new))
    }
    fn columns(&self) -> Result<Vec<Option<Vec<u16>>>, CursorFailure> {
        // API: M:android.database.Cursor#getColumnNames()
        unsafe extern "C" fn receive(data: *mut c_void, values: *const abi::Text, count: usize) {
            let values = if count == 0 { &[] } else { std::slice::from_raw_parts(values, count) };
            *data.cast::<Vec<Option<Vec<u16>>>>() = values.iter().map(|value| {
                if value.data.is_null() { None } else {
                    Some(std::slice::from_raw_parts(value.data, value.length).to_vec())
                }
            }).collect();
        }
        let mut value = Vec::new();
        checked(unsafe { (self.dispatch.columns)(self.dispatch.context,
            (&mut value as *mut Vec<Option<Vec<u16>>>).cast(), receive) })?;
        Ok(value)
    }
    fn column_index(&self, name: &[u16]) -> Result<i32, CursorFailure> {
        crate::native_database_cursor::abstract_cursor::column_index(&self.columns()?, name)
    }
    fn long(&self, column: i32) -> Result<i64, CursorFailure> { self.number(column, self.dispatch.long) }
    fn int(&self, column: i32) -> Result<i32, CursorFailure> { self.number(column, self.dispatch.int) }
    fn short(&self, column: i32) -> Result<i16, CursorFailure> { self.number(column, self.dispatch.short) }
    fn double(&self, column: i32) -> Result<f64, CursorFailure> { self.number(column, self.dispatch.double) }
    fn float(&self, column: i32) -> Result<f32, CursorFailure> { self.number(column, self.dispatch.float) }
    fn is_null(&self, column: i32) -> Result<bool, CursorFailure> { self.number(column, self.dispatch.is_null) }
    fn string(&self, column: i32) -> Result<Option<Vec<u16>>, CursorFailure> {
        // API: M:android.database.Cursor#getString(int)
        unsafe extern "C" fn receive(data: *mut c_void, value: abi::Text) {
            *data.cast::<Option<Vec<u16>>>() = if value.data.is_null() { None } else {
                Some(std::slice::from_raw_parts(value.data, value.length).to_vec())
            };
        }
        let mut value = None;
        checked(unsafe { (self.dispatch.string)(self.dispatch.context, self.position(), column,
            (&mut value as *mut Option<Vec<u16>>).cast(), receive) })?;
        Ok(value)
    }
    fn cell(&self, column: i32) -> Result<Cell, CursorFailure> {
        // Original AbstractCursor.getType always returns FIELD_TYPE_STRING. In particular,
        // do not call an APP isNull override before DatabaseUtils selects getString.
        self.string(column).map(Cell::String)
    }
    fn window(&self) -> Result<Option<Arc<dyn CursorWindow>>, CursorFailure> { Ok(None) }
    fn wants_all_on_move(&self) -> bool { false }
    fn on_move(&self, _: i32, _: i32) -> Result<bool, CursorFailure> { Ok(true) }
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
impl Drop for ForeignCursor {
    fn drop(&mut self) {
        report_finalizer_failure(self.superclass.finalize(|| self.close()));
        // This callback may reenter and releases the actual APP subclass, not copied rows.
        // No Rust cursor mutex is held. source remains resident through its RETURN.
        unsafe { (self.dispatch.release)(self.dispatch.context); }
    }
}
