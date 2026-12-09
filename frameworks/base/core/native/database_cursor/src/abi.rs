// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless public Cursor SDK capability. No private Rust layout or SQL state crosses an APP.
use std::ffi::c_void;

/// Borrowed nullable UTF-16 String, used for synchronous Cursor calls.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    /// Null means the original null String, not an empty String.
    pub data: *const u16,
    /// Number of UTF-16 units.
    pub length: usize,
}
/// Owned original failure with its concrete SQLite classification, if available.
#[repr(C)]
pub struct Failure {
    /// Same shared Runtime CallbackFailure; null denotes success.
    pub original: *mut c_void,
    /// Original DatabaseExceptionClass discriminant, never a class-name heuristic.
    pub class: i32,
    /// Membership declared by the actual Binder failure producer, not diagnostic text.
    pub remote_exception: bool,
    /// Actual Exception membership supplied by the Framework Throwable/database producer.
    pub java_exception: bool,
}
impl Failure {
    /// Successful synchronous API completion.
    pub const fn success() -> Self {
        Self { original: std::ptr::null_mut(), class: 0, remote_exception: false, java_exception: false }
    }
}
/// Borrowed String array sink for Cursor.getColumnNames.
pub type TextArrayReceiver = unsafe extern "C" fn(*mut c_void, *const Text, usize);
/// Borrowed nullable String sink for Cursor.getString.
pub type TextReceiver = unsafe extern "C" fn(*mut c_void, Text);

/// One owner-issued opaque Cursor reference and its public API operations.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CursorReference {
    /// Static identity of the issuing object layout.
    pub issuer: *const c_void,
    /// Opaque owner-issued object identity.
    pub data: *const c_void,
    /// Retains this same SDK object, without calling close.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Releases one SDK object reference; explicit close is a distinct operation.
    pub release: unsafe extern "C" fn(*const c_void),
    /// Original getCount.
    pub count: unsafe extern "C" fn(*const c_void, *mut i32) -> Failure,
    /// Original getPosition.
    pub position: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original moveToPosition.
    pub move_to: unsafe extern "C" fn(*const c_void, i32, *mut bool) -> Failure,
    /// Original getColumnNames.
    pub columns: unsafe extern "C" fn(*const c_void, *mut c_void, TextArrayReceiver) -> Failure,
    /// Original getColumnIndex.
    pub column_index: unsafe extern "C" fn(*const c_void, Text, *mut i32) -> Failure,
    /// Original virtual getLong.
    pub long: unsafe extern "C" fn(*const c_void, i32, *mut i64) -> Failure,
    /// Original virtual getInt on this same cursor subclass.
    pub int: unsafe extern "C" fn(*const c_void, i32, *mut i32) -> Failure,
    /// Original virtual getShort.
    pub short: unsafe extern "C" fn(*const c_void, i32, *mut i16) -> Failure,
    /// Original virtual getDouble.
    pub double: unsafe extern "C" fn(*const c_void, i32, *mut f64) -> Failure,
    /// Original virtual getFloat.
    pub float: unsafe extern "C" fn(*const c_void, i32, *mut f32) -> Failure,
    /// Original virtual isNull.
    pub is_null: unsafe extern "C" fn(*const c_void, i32, *mut bool) -> Failure,
    /// Original nullable getString.
    pub string: unsafe extern "C" fn(*const c_void, i32, *mut c_void, TextReceiver) -> Failure,
    /// Original close.
    pub close: unsafe extern "C" fn(*const c_void) -> Failure,
    /// Original virtual getColumnIndexOrThrow, using the same cursor allocation.
    pub column_index_or_throw: unsafe extern "C" fn(*const c_void, Text, *mut i32) -> Failure,
    /// Original getExtras; success transfers one nullable Bundle owner handle.
    pub extras: unsafe extern "C" fn(*const c_void, *mut *const c_void) -> Failure,
    /// Original setExtras; the nullable Bundle owner handle is borrowed synchronously.
    pub set_extras: unsafe extern "C" fn(*const c_void, *const c_void) -> Failure,
}

/// The original protected AbstractCursor.mPos field on its one Framework superclass.
/// Construction supplies this borrowed capability after the superclass constructor.
#[repr(C)]
pub struct PositionReference {
    /// Same superclass allocation; this constructor view is borrowed.
    pub data: *const c_void,
    /// Retains this identical field capability when an actual subclass stores it.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Releases one retained field capability, not the cursor's explicit close.
    pub release: unsafe extern "C" fn(*const c_void),
    /// Field read without a row access or bounds check.
    pub get: unsafe extern "C" fn(*const c_void) -> i32,
    /// Field assignment without calling moveToPosition or onMove.
    pub set: unsafe extern "C" fn(*const c_void, i32),
}

/// Concrete original AbstractCursor subclass virtuals. The APP keeps its immutable
/// row-description fields only; mPos, close state and observer lists stay in Framework.
#[repr(C)]
pub struct CursorDispatch {
    /// Exactly one owned actual subclass allocation, transferred only on successful construction.
    pub context: *const c_void,
    /// Releases that owned subclass after the last resident cursor reference. Framework
    /// keeps the separately supplied Application code root until this callback returns.
    pub release: unsafe extern "C" fn(*const c_void),
    /// Original getCount virtual.
    pub count: unsafe extern "C" fn(*const c_void, *mut i32) -> Failure,
    /// Original getColumnNames virtual, borrowing its actual array for this synchronous call.
    pub columns: unsafe extern "C" fn(*const c_void, *mut c_void, TextArrayReceiver) -> Failure,
    /// Original getLong virtual with the live inherited position.
    pub long: unsafe extern "C" fn(*const c_void, i32, i32, *mut i64) -> Failure,
    /// Original getInt virtual with the live inherited position.
    pub int: unsafe extern "C" fn(*const c_void, i32, i32, *mut i32) -> Failure,
    /// Original getShort virtual with the live inherited position.
    pub short: unsafe extern "C" fn(*const c_void, i32, i32, *mut i16) -> Failure,
    /// Original getDouble virtual with the live inherited position.
    pub double: unsafe extern "C" fn(*const c_void, i32, i32, *mut f64) -> Failure,
    /// Original getFloat virtual with the live inherited position.
    pub float: unsafe extern "C" fn(*const c_void, i32, i32, *mut f32) -> Failure,
    /// Original isNull virtual; the owner does not add checkPosition before dispatch.
    pub is_null: unsafe extern "C" fn(*const c_void, i32, i32, *mut bool) -> Failure,
    /// Original nullable getString virtual; column and position reach the APP unchanged.
    pub string: unsafe extern "C" fn(*const c_void, i32, i32, *mut c_void, TextReceiver) -> Failure,
}

/// Synchronous original subclass constructor body, entered only after AbstractCursor's
/// field initialization and CloseGuard.open. The caller's borrowed collection/context
/// lives through construct; success writes one owned dispatch, failure writes none.
#[repr(C)]
pub struct AbstractCursorConstructor {
    /// Borrowed constructor arguments, not a retained callback or another cursor owner.
    pub context: *mut c_void,
    /// The original body may assign mPos (ResourcePathCursor assigns 0) through this
    /// borrowed protected-field capability. It must not unwind across the language boundary.
    pub construct: unsafe extern "C" fn(*mut c_void, *const PositionReference,
        *mut CursorDispatch) -> Failure,
}
