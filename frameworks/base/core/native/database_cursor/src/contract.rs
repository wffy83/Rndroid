// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.database Cursor/CrossProcessCursor and CursorWindow contracts.
//! Concrete SQL state remains in SQLiteCursor; bulk adaptors retain the same cursor/window.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(native_framework_libcore)]
use crate::native_log_output::write_exception_callback_failure as write_exception_utf16;
#[cfg(not(native_framework_libcore))]
use native_log_output::write_exception_utf16;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::sync::Arc;
use binder::binder_impl::BorrowedParcel;
use native_handler_runtime::CallbackFailure;
use native_sqlite_error_class::DatabaseExceptionClass;
use std::any::Any;

/// Original producer failure and, when supplied by SQLite, its exact catch/Parcel class.
pub struct CursorFailure {
    /// Concrete original SQLite class, or Unknown for an unclassified callback.
    pub class: DatabaseExceptionClass,
    /// Original nullable message used by DatabaseUtils, not a formatted Throwable.
    pub message: Option<Vec<u16>>,
    /// The same owned producer failure.
    pub original: CallbackFailure,
}
impl CursorFailure {
    /// Re-reads only a concrete producer's declared class and retained getMessage.
    /// APP callback carriers may omit the redundant SQL class; the same Throwable is
    /// still authoritative. Undeclared Native failures remain Unknown.
    pub fn original(original: CallbackFailure) -> Self {
        let class = match native_throwable_sdk::catch_membership(&original) {
            Some(native_throwable_sdk::CatchMembership::DatabaseException(class)) =>
                DatabaseExceptionClass::from_abi(i32::from(class)),
            Some(native_throwable_sdk::CatchMembership::IllegalArgument |
                native_throwable_sdk::CatchMembership::NumberFormat) =>
                DatabaseExceptionClass::IllegalArgument,
            _ => DatabaseExceptionClass::Unknown,
        };
        let message = native_throwable_sdk::borrowed_readout(&original)
            .and_then(|readout| unsafe { readout.root() })
            .and_then(|root| unsafe { root.description.as_ref() })
            .and_then(|description| description.message()).map(<[u16]>::to_vec);
        Self { class, message, original }
    }
    /// Preserves the original Binder producer, including RemoteException membership.
    pub fn status(status: binder::Status) -> Self {
        Self::original(native_binder_failure_sdk::status_to_callback_failure(status))
    }
    /// Only the actual Binder/Throwable producer establishes the RemoteException catch.
    pub fn is_remote(&self) -> bool {
        native_binder_death::is_remote_callback_failure(&self.original)
    }
    /// Tests concrete producer facts for the original catch(Exception), not display text
    /// or the absence of a RuntimeException flag. Opaque failures remain unclassified.
    pub fn is_exception(&self) -> bool {
        if self.is_remote() { return true; }
        if self.class.is_java_exception() == Some(true) { return true; }
        if native_throwable_sdk::borrowed_readout(&self.original)
            .map_or(false, |readout| readout.operations.runtime_exception) { return true; }
        matches!(native_throwable_sdk::catch_membership(&self.original),
            Some(native_throwable_sdk::CatchMembership::Security |
                native_throwable_sdk::CatchMembership::IllegalArgument |
                native_throwable_sdk::CatchMembership::MissingResource |
                native_throwable_sdk::CatchMembership::NullPointer |
                native_throwable_sdk::CatchMembership::SuperNotCalled |
                native_throwable_sdk::CatchMembership::XmlPullParser |
                native_throwable_sdk::CatchMembership::InflateException |
                native_throwable_sdk::CatchMembership::NameNotFound |
                native_throwable_sdk::CatchMembership::IndexOutOfBounds |
                native_throwable_sdk::CatchMembership::NumberFormat |
                native_throwable_sdk::CatchMembership::SurfaceOutOfResources |
                native_throwable_sdk::CatchMembership::WindowManagerBadToken |
                native_throwable_sdk::CatchMembership::IOException |
                native_throwable_sdk::CatchMembership::ResourcesNotFound |
                native_throwable_sdk::CatchMembership::InvocationTarget))
    }
    /// The actual RuntimeException producer, for ContentProviderProxy's selected catch.
    pub fn is_runtime_exception(&self) -> bool {
        self.class.is_java_exception() == Some(true)
            || native_throwable_sdk::borrowed_readout(&self.original)
                .map_or(false, |readout| readout.operations.runtime_exception)
    }
}

/// The same acquired CursorWindow allocation, backed by libandroidfw's ashmem peer.
/// One temporary cell consumed by DatabaseUtils.cursorFillWindow; this is not query transport.
pub enum Cell {
    /// Cursor.FIELD_TYPE_NULL.
    Null,
    /// Cursor.FIELD_TYPE_INTEGER.
    Long(i64),
    /// Cursor.FIELD_TYPE_FLOAT.
    Double(f64),
    /// Nullable getBlob result after a blob type declaration.
    Blob(Option<Vec<u8>>),
    /// Nullable getString result, including the original default type branch.
    String(Option<Vec<u16>>),
}
/// The same acquired CursorWindow allocation, backed by libandroidfw's ashmem peer.
pub trait CursorWindow: Send + Sync + 'static {
    /// Original field-only getStartPosition; does not acquire a peer reference.
    fn start_position(&self) -> i32;
    /// Original getNumRows, acquiring/releasing its SQLiteClosable reference.
    fn row_count(&self) -> Result<i32, CursorFailure>;
    /// Original absolute-row getLong.
    fn long(&self, row: i32, column: i32) -> Result<i64, CursorFailure>;
    /// Original absolute-row getDouble, using the same mature window conversion.
    fn double(&self, row: i32, column: i32) -> Result<f64, CursorFailure>;
    /// Original absolute-row nullable getString.
    fn string(&self, row: i32, column: i32) -> Result<Option<Vec<u16>>, CursorFailure>;
    /// Original getType without reading or converting the cell payload.
    fn field_type(&self, row: i32, column: i32) -> Result<i32, CursorFailure>;
    /// Original nullable getBlob and the native window's actual conversion failure.
    fn blob(&self, row: i32, column: i32) -> Result<Option<Vec<u8>>, CursorFailure>;
    /// Original getType followed by its selected window getter for cursorFillWindow.
    fn cell(&self, row: i32, column: i32) -> Result<Cell, CursorFailure>;
    /// Original Parcelable payload, retaining the allocation throughout the synchronous write.
    fn write_to_parcel(&self, output: &mut BorrowedParcel<'_>, return_value: bool) -> Result<(), CursorFailure>;
    /// Original SQLiteClosable acquireReference; independent of an object's strong references.
    fn acquire_reference(&self) -> Result<(), CursorFailure>;
    /// Original releaseReference, disposing the native allocation only when the count becomes zero.
    fn release_reference(&self);
    /// Original clear, including setStartPosition(0).
    fn clear(&self) -> Result<(), CursorFailure>;
    /// Original window object's start-position field.
    fn set_start(&self, position: i32);
    /// Original setNumColumns allocation result.
    fn set_columns(&self, columns: i32) -> Result<bool, CursorFailure>;
    /// Original allocRow, returning false when the actual ashmem buffer is full.
    fn alloc_row(&self) -> Result<bool, CursorFailure>;
    /// Original freeLastRow after a put operation cannot fit.
    fn free_last_row(&self) -> Result<(), CursorFailure>;
    /// Original typed put after subtracting this same window's start position.
    fn put(&self, row: i32, column: i32, value: Cell) -> Result<bool, CursorFailure>;
}

/// Original ContentObservable delivery, preserving the registered observer identity.
pub trait CursorObserver: Send + Sync + 'static {
    /// Original ContentObserver.deliverSelfNotifications.
    fn deliver_self_notifications(&self) -> bool;
    /// Original onChangeEtc arguments, evaluated by the cursor's notification path.
    fn on_change(&self, self_change: bool, uris: &[Option<Vec<u16>>], flags: i32, user: i32)
        -> Result<(), CursorFailure>;
}

/// Original SelfContentObserver object, issued by the same resolver's observer owner.
/// This is an internal Framework facet; no Rust object layout is exposed to an APP.
// Any upcasting borrows the same concrete observer without an extra virtual adapter.
pub trait CursorSelfObserver: Send + Sync + Any {}
/// The original AbstractCursor's stored ContentResolver, without copying provider state.
pub trait CursorNotificationResolver: Send + Sync + 'static {
    /// Allocates the original null-Handler SelfContentObserver around the cursor callback.
    fn new_self_observer(&self, callback: Arc<dyn CursorObserver>)
        -> Result<Arc<dyn CursorSelfObserver>, CursorFailure>;
    /// Registers that same observer with descendants=true using this resolver's user/target.
    fn register(&self, uri: &native_uri_abi::UriReference, observer: &Arc<dyn CursorSelfObserver>) -> Result<(), CursorFailure>;
    /// Original unregisterContentObserver on that exact nullable transport generation.
    fn unregister(&self, observer: &Arc<dyn CursorSelfObserver>) -> Result<(), CursorFailure>;
    /// Original notifyChange(uri,selfObserver), used only when cursor selfChange=true.
    fn notify(&self, uri: &native_uri_abi::UriReference, observer: &Arc<dyn CursorSelfObserver>) -> Result<(), CursorFailure>;
}

/// Original CrossProcessCursor, not an eagerly materialized query-row transport.
pub trait CrossProcessCursor: Send + Sync + 'static {
    /// Original MatrixCursor.addRow selected String/null object values. Other actual
    /// classes do not acquire MatrixCursor authority through a generic Cursor reference.
    fn add_matrix_row(&self, _values: Option<Vec<Option<Vec<u16>>>>) -> Result<(), CursorFailure> {
        Err(CursorFailure::original(native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "not the issuing MatrixCursor"))))
    }
    /// Executes getCount at its original lazy SQL point.
    fn count(&self) -> Result<i32, CursorFailure>;
    /// Reads the same AbstractCursor position.
    fn position(&self) -> i32;
    /// Original moveToPosition, including the before-first and after-last positions.
    fn move_to(&self, position: i32) -> Result<bool, CursorFailure>;
    /// Original getColumnNames array, including nullable entries allowed by transport.
    fn columns(&self) -> Result<Vec<Option<Vec<u16>>>, CursorFailure>;
    /// Original getColumnIndex, with -1 for a missing name.
    fn column_index(&self, name: &[u16]) -> Result<i32, CursorFailure>;
    /// Null lookup reaches the original lastIndexOf dereference. SQLiteCursor
    /// additionally initializes its original name map before that dereference.
    fn null_column_index(&self) -> Result<i32, CursorFailure> {
        Err(CursorFailure::original(native_throwable_sdk::null_pointer_failure()))
    }
    /// Original AbstractCursor virtual lookup and missing-column diagnostic.
    fn column_index_or_throw(&self, name: &[u16]) -> Result<i32, CursorFailure> {
        let index = self.column_index(name)?;
        if index >= 0 { return Ok(index); }
        missing_column(name, &|| self.columns())
    }
    /// Original nullable virtual getExtras. Concrete local subclasses delegate to mExtras.
    /// Remote overriding cursors do not acquire fake superclass EMPTY semantics.
    fn extras(&self) -> Result<Option<crate::native_bundle_object::BundleReference>, CursorFailure> {
        Err(CursorFailure::original(native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported, "remote Cursor extras protocol is not paired"))))
    }
    /// Original virtual setExtras; local subclasses assign their actual superclass field.
    fn set_extras(&self, _extras: Option<crate::native_bundle_object::BundleReference>) -> Result<(), CursorFailure> {
        Err(CursorFailure::original(native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported, "remote Cursor extras protocol is not paired"))))
    }
    /// Original getLong at the current cursor position.
    fn long(&self, column: i32) -> Result<i64, CursorFailure>;
    /// Original AbstractWindowedCursor getInt narrowing; APP subclasses override this virtual.
    fn int(&self, column: i32) -> Result<i32, CursorFailure> { self.long(column).map(|value| value as i32) }
    /// Original AbstractWindowedCursor getShort narrowing; APP subclasses override this virtual.
    fn short(&self, column: i32) -> Result<i16, CursorFailure> { self.long(column).map(|value| value as i16) }
    /// Original getDouble, preserving the backing window's string/numeric conversion.
    fn double(&self, column: i32) -> Result<f64, CursorFailure>;
    /// Original AbstractWindowedCursor getFloat narrowing; APP subclasses override this virtual.
    fn float(&self, column: i32) -> Result<f32, CursorFailure> { self.double(column).map(|value| value as f32) }
    /// Original window-backed isNull; APP subclasses override their concrete implementation.
    fn is_null(&self, column: i32) -> Result<bool, CursorFailure> {
        self.cell(column).map(|cell| matches!(cell, Cell::Null))
    }
    /// Original nullable getString at the current cursor position.
    fn string(&self, column: i32) -> Result<Option<Vec<u16>>, CursorFailure>;
    /// Original AbstractCursor default; actual windowed/Matrix cursors override it.
    fn field_type(&self, _column: i32) -> Result<i32, CursorFailure> { Ok(3) }
    /// Original AbstractCursor default, not a getString-based blob conversion.
    fn blob(&self, _column: i32) -> Result<Option<Vec<u8>>, CursorFailure> {
        Err(CursorFailure::original(native_throwable_sdk::unsupported_operation_message(
            Some(&"getBlob is not supported".to_utf16_vec()))))
    }
    /// Original getType followed by its selected getter, only for cursorFillWindow.
    fn cell(&self, column: i32) -> Result<Cell, CursorFailure>;
    /// Acquires the same current window object, not a copied window or a row DTO.
    fn window(&self) -> Result<Option<Arc<dyn CursorWindow>>, CursorFailure>;
    /// Original getWantsAllOnMoveCalls.
    fn wants_all_on_move(&self) -> bool;
    /// Original CrossProcessCursor.onMove; it does not assign mPos itself.
    fn on_move(&self, old_position: i32, new_position: i32) -> Result<bool, CursorFailure>;
    /// Original explicit close, including any observer cleanup before normal tail.
    fn close(&self) -> Result<(), CursorFailure>;
    /// Original registerContentObserver, evaluated while constructing the bulk adaptor.
    fn register_observer(&self, observer: Arc<dyn CursorObserver>) -> Result<(), CursorFailure>;
    /// Original unregisterContentObserver on the identical registered object.
    fn unregister_observer(&self, observer: &Arc<dyn CursorObserver>) -> Result<(), CursorFailure>;
    /// Original setNotificationUri stores the same resolver and registers its self observer.
    fn set_notification_uri(&self, resolver: Arc<dyn CursorNotificationResolver>, uri: native_uri_abi::UriReference)
        -> Result<(), CursorFailure>;
}

// Keep the original missing-column diagnostic and exception path in this owner,
// rather than copying it into every concrete cursor's default-method body.
#[inline(never)]
fn missing_column(name: &[u16], columns: &dyn Fn() -> Result<Vec<Option<Vec<u16>>>, CursorFailure>)
    -> Result<i32, CursorFailure> {
    let available = match columns().and_then(|names|
        native_core_oj::native_arrays::string_array_to_string(Some(&names)).map_err(CursorFailure::original)) {
        Ok(value) => value,
        Err(error) if error.is_exception() => {
            let readout = match native_throwable_sdk::borrowed_readout(&error.original) {
                Some(readout) => readout, None => return Err(error),
            };
            unsafe { write_exception_utf16(crate::native_log_output::MAIN, 3,
                &"Cursor".to_utf16_vec(),
                &"Cannot collect column names for debug purposes".to_utf16_vec(),
                readout) }
                .map_err(CursorFailure::original)?;
            Arc::new(Vec::new())
        },
        Err(error) => return Err(error),
    };
    let prefix: Vec<u16> = "column '".to_utf16_vec();
    let suffix: Vec<u16> = "' does not exist. Available columns: ".to_utf16_vec();
    let mut message = Vec::new();
    message.try_reserve_exact(prefix.len().saturating_add(name.len())
        .saturating_add(suffix.len()).saturating_add(available.len()))
        .map_err(|_| CursorFailure::original(native_throwable_sdk::out_of_memory_failure()))?;
    message.extend_from_slice(&prefix); message.extend_from_slice(name);
    message.extend_from_slice(&suffix); message.extend_from_slice(&available);
    Err(CursorFailure::original(native_throwable_sdk::illegal_argument_message(Some(&message))))
}
