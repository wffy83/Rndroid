// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original IBulkCursor and IContentObserver wire, not a query-row protocol.
#[cfg(native_framework_libcore)]
use crate::native_log_output::write_exception_callback_failure as write_exception_utf16;
#[cfg(not(native_framework_libcore))]
use native_log_output::write_exception_utf16;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_database_cursor::contract::{CursorFailure, CursorWindow};
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY, Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
use native_binder_death::proxy as parcel;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_sqlite_error_class::DatabaseExceptionClass;
use std::sync::Arc;

/// Pure same-Framework constructor functions; neither callback retains an owner or registry.
/// SQLite constructs its own exceptions and reads the original CursorWindow peer.
#[derive(Clone, Copy)]
pub struct WireOwners {
    /// CursorWindow.CREATOR in the original concrete window owner.
    pub window: fn(&BorrowedParcel<'_>) -> Result<Arc<dyn CursorWindow>, CursorFailure>,
    /// The actual constructor selected by DatabaseUtils' positive exception code.
    pub exception: fn(DatabaseExceptionClass, Option<Vec<u16>>) -> CursorFailure,
    /// Original CursorWindow(name) for the adaptor's filled-window fallback.
    pub new_window: fn(&[u16]) -> Result<Arc<dyn CursorWindow>, CursorFailure>,
}

const BULK: &str = "android.content.IBulkCursor";
const GET_WINDOW: TransactionCode = FIRST_CALL_TRANSACTION;
const ON_MOVE: TransactionCode = FIRST_CALL_TRANSACTION + 3;
const CLOSE: TransactionCode = FIRST_CALL_TRANSACTION + 6;

/// Original selected IBulkCursor methods. WireOwners is an internal reader facet,
/// never transmitted and never called by the local service implementation.
pub trait IBulkCursor: Interface {
    /// Same-product concrete owners, used only by this native adaptor's Binder dispatcher.
    /// A proxy does not publish owner functions to another process.
    fn wire_owners(&self) -> Option<WireOwners>;
    /// getWindow(position); the returned same-object window already owns its transfer reference.
    fn get_window(&self, position: i32, readers: WireOwners)
        -> Result<Option<Arc<dyn CursorWindow>>, CursorFailure>;
    /// onMove(position), without assigning the original cursor position itself.
    fn on_move(&self, position: i32, readers: WireOwners) -> Result<(), CursorFailure>;
    /// Explicit remote/local close, not merely dropping this interface reference.
    fn close(&self, readers: WireOwners) -> Result<(), CursorFailure>;
}
declare_binder_interface! {
    IBulkCursor[BULK] {
        native: BnBulkCursor(bulk_transact), proxy: BpBulkCursor {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure_bulk,
    }
}
impl IBulkCursor for Binder<BnBulkCursor> {
    fn wire_owners(&self) -> Option<WireOwners> { self.0.wire_owners() }
    fn get_window(&self, position: i32, readers: WireOwners)
        -> Result<Option<Arc<dyn CursorWindow>>, CursorFailure> { self.0.get_window(position, readers) }
    fn on_move(&self, position: i32, readers: WireOwners) -> Result<(), CursorFailure> {
        self.0.on_move(position, readers)
    }
    fn close(&self, readers: WireOwners) -> Result<(), CursorFailure> { self.0.close(readers) }
}
/// The original DatabaseUtils reader, shared by bulk queries and IContentProvider.query.
pub fn read_exception(input: &BorrowedParcel<'_>, readers: WireOwners) -> Result<(), CursorFailure> {
    let code = crate::native_parcel_owner::read_exception_code(input).map_err(CursorFailure::original)?;
    if code == 0 { return Ok(()); }
    if code == -9 {
        // This separate Parcelable responsibility still follows the existing native reader.
        // AppOps has already completed, so rewind only the actual exception code.
        let position = input.get_data_position().wrapping_sub(4);
        unsafe { input.set_data_position(position).map_err(|e| CursorFailure::status(e.into()))?; }
        return crate::native_parcel_owner::read_original_sync_exception(input).map_err(CursorFailure::status);
    }
    let message = parcel::read_string16_original(input).map_err(CursorFailure::original)?;
    if let Some(class) = DatabaseExceptionClass::from_database_utils_parcel_code(code) {
        return Err((readers.exception)(class, message));
    }
    if code == 3 {
        return Err(CursorFailure::original(native_throwable_sdk::unsupported_operation_message(
            message.as_deref())));
    }
    crate::native_parcel_owner::read_exception_with_message(input, code, message.as_deref())
        .map_err(CursorFailure::status)
}
impl IBulkCursor for BpBulkCursor {
    fn wire_owners(&self) -> Option<WireOwners> { None }
    fn get_window(&self, position: i32, readers: WireOwners)
        -> Result<Option<Arc<dyn CursorWindow>>, CursorFailure> {
        let result = parcel::transact_with_descriptor_typed(&self.binder,
            &BULK.to_utf16_vec(), GET_WINDOW, 0, true,
            |mut data| parcel::write_int(&mut data, position)).map_err(CursorFailure::status)?;
        let reply = result.parcel.expect("original synchronous BulkCursor.getWindow reply");
        read_exception(reply.borrowed_ref(), readers)?;
        // Unlike readTypedObject, the original BulkCursorProxy tests exactly 1.
        if parcel::read_int(reply.borrowed_ref()) == 1 {
            (readers.window)(reply.borrowed_ref()).map(Some)
        } else { Ok(None) }
    }
    fn on_move(&self, position: i32, readers: WireOwners) -> Result<(), CursorFailure> {
        let result = parcel::transact_with_descriptor_typed(&self.binder,
            &BULK.to_utf16_vec(), ON_MOVE, 0, true,
            |mut data| parcel::write_int(&mut data, position)).map_err(CursorFailure::status)?;
        let reply = result.parcel.expect("original synchronous BulkCursor.onMove reply");
        read_exception(reply.borrowed_ref(), readers)
    }
    fn close(&self, readers: WireOwners) -> Result<(), CursorFailure> {
        let result = parcel::transact_with_descriptor_typed(&self.binder,
            &BULK.to_utf16_vec(), CLOSE, 0, true, |_| Ok(()))
            .map_err(CursorFailure::status)?;
        let reply = result.parcel.expect("original synchronous BulkCursor.close reply");
        read_exception(reply.borrowed_ref(), readers)
    }
}
/// Original asInterface: same local interface or only a remote proxy, without eager IPC.
pub fn bulk_from_binder(binder: SpIBinder) -> Result<Strong<dyn IBulkCursor>, CursorFailure> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IBulkCursor>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpBulkCursor::from_binder(binder)
        .map_err(|e| CursorFailure::status(e.into()))?)))
}
fn bulk_endpoint(code: TransactionCode) -> Option<Endpoint> {
    let method = match code { GET_WINDOW => "getWindow", ON_MOVE => "onMove", CLOSE => "close", _ => return None };
    Some(Endpoint { binder_class: "android.database.CursorToBulkCursorAdaptor", method_name: method,
        transaction_code: code as i32, trace_name: None })
}
fn bulk_transact(cursor: &dyn IBulkCursor, code: TransactionCode,
    input: &BorrowedParcel<'_>, output: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(endpoint) = bulk_endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(endpoint)?;
    // The original service is CursorToBulkCursorAdaptor; its concrete window owner
    // supplies these same-product functions. No stub owner or global reader is installed.
    let readers = cursor.wire_owners().expect("native CursorToBulkCursorAdaptor concrete owners");
    let result = (|| {
        if code == GET_WINDOW {
            let window = cursor.get_window(parcel::read_int(input), readers)?;
            parcel::write_int(output, 0).map_err(CursorFailure::status)?;
            parcel::write_int(output, i32::from(window.is_some())).map_err(CursorFailure::status)?;
            if let Some(window) = window { window.write_to_parcel(output, true)?; }
        } else {
            if code == ON_MOVE { cursor.on_move(parcel::read_int(input), readers)?; }
            else { cursor.close(readers)?; }
            parcel::write_int(output, 0).map_err(CursorFailure::status)?;
        }
        // The handwritten original BulkCursorNative has no enforceNoDataAvail call.
        Ok(())
    })();
    if let Err(error) = result { return write_database_failure(&mut dispatch, error, input, output); }
    dispatch.finish(input, output);
    Ok(())
}
/// Original ContentProviderNative/BulkCursorNative catch(Exception) and DatabaseUtils
/// writer. Positive SQLite codes are decoded by the same owner functions on the client.
/// Ordinary Parcel exceptions keep the original UTF-16 message and stack header; their
/// handled catch does not falsely increment BinderCallsStats.callThrewException.
pub fn write_database_failure(dispatch: &mut Transaction, error: CursorFailure,
    input: &BorrowedParcel<'_>, output: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if !error.is_exception() { return escape(dispatch, error, input, output); }
    let positive = error.class.database_utils_parcel_code().or_else(|| {
        let readout = native_throwable_sdk::borrowed_readout(&error.original)?;
        let root = unsafe { readout.root()? };
        let description = unsafe { root.description.as_ref()? };
        match description.parcel_exception_code()? {
            -3 => Some(2), // Producer's actual IllegalArgumentException catch.
            -7 => Some(3), // Producer's actual UnsupportedOperationException catch.
            _ => None,
        }
    });
    let written = (|| {
        if let Some(code) = positive {
            let retained_message;
            let message = if error.class != DatabaseExceptionClass::Unknown {
                error.message.as_deref()
            } else {
                let readout = native_throwable_sdk::borrowed_readout(&error.original)
                    .expect("classified Parcel exception retains its readout");
                let root = unsafe { readout.root().expect("classified Parcel exception root") };
                retained_message = unsafe { root.description.as_ref().unwrap().message() }
                    .map(<[u16]>::to_vec);
                retained_message.as_deref()
            };
            parcel::write_int(output, code).map_err(CursorFailure::status)?;
            parcel::write_string16(output, message).map_err(CursorFailure::status)?;
            if !matches!(code, 1 | 11) { log_exception("Writing exception to parcel", &error)?; }
            return Ok(());
        }
        crate::native_parcel_owner::write_scalar_exception(output, &error.original)
            .map_err(CursorFailure::original)?;
        log_exception("Writing exception to parcel", &error)?;
        Ok(())
    })();
    match written {
        Ok(()) => { dispatch.finish(input, output); Ok(()) },
        Err(failure) => escape(dispatch, failure, input, output),
    }
}
fn log_exception(message: &str, error: &CursorFailure) -> Result<(), CursorFailure> {
    let Some(readout) = native_throwable_sdk::borrowed_readout(&error.original) else {
        // No invented class/message/backtrace for an opaque producer.
        return Err(CursorFailure::original(error.original.clone()));
    };
    unsafe { write_exception_utf16(crate::native_log_output::MAIN, 6,
        &"DatabaseUtils".to_utf16_vec(), &message.to_utf16_vec(), readout) }
        .map(|_| ()).map_err(CursorFailure::original)
}
fn escape(dispatch: &mut Transaction, error: CursorFailure, input: &BorrowedParcel<'_>,
    output: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    use crate::native_framework_binder_dispatch_owner::{OriginalSyncReply, recover_original_sync_failure,
        escape_original_sync_failure};
    let failure = error.original;
    let checked_remote = native_binder_death::is_remote_callback_failure(&failure);
    let original = native_binder_failure_sdk::callback_failure_local_exception(failure.clone());
    match dispatch.report_original_oneway_exception(&original, checked_remote) {
        Some(true) => { dispatch.finish(input, output); return Ok(()); },
        Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION), None => {},
    }
    let result = unsafe { recover_original_sync_failure(dispatch.platform_session(), failure, output) };
    let result = match result { Ok(value) => Ok(value), Err(error) => unsafe {
        escape_original_sync_failure(dispatch.platform_session(), error) } };
    match result {
        Ok(OriginalSyncReply::Written) => { dispatch.finish(input, output); Ok(()) },
        Ok(OriginalSyncReply::Escaped(code)) => Err(code), Err(_) => Err(StatusCode::INVALID_OPERATION),
    }
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn bulk_before_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    bulk_endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
        native_framework_binder_dispatch_client::preopen(endpoint, flags))
}
fn configure_bulk(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, bulk_before_header);
}

const OBSERVER: &str = "android.database.IContentObserver";
const CHANGE: TransactionCode = FIRST_CALL_TRANSACTION;
const CHANGE_ETC: TransactionCode = FIRST_CALL_TRANSACTION + 1;
/// Original Binder ContentObserver, preserving nullable Uri entries and the calling user.
pub trait IContentObserver: Interface {
    /// Original onChangeEtc; a nullable array is not silently converted to an empty list.
    fn on_change(&self, self_change: bool, uris: Option<Vec<Option<Vec<u16>>>>, flags: i32, user: i32)
        -> binder::Result<()>;
}
declare_binder_interface! {
    IContentObserver[OBSERVER] {
        native: BnContentObserver(observer_transact), proxy: BpContentObserver {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure_observer,
    }
}
impl IContentObserver for Binder<BnContentObserver> {
    fn on_change(&self, self_change: bool, uris: Option<Vec<Option<Vec<u16>>>>, flags: i32, user: i32)
        -> binder::Result<()> { self.0.on_change(self_change, uris, flags, user) }
}
impl IContentObserver for BpContentObserver {
    fn on_change(&self, self_change: bool, uris: Option<Vec<Option<Vec<u16>>>>, flags: i32, user: i32)
        -> binder::Result<()> {
        parcel::transact_with_descriptor_typed(&self.binder, &OBSERVER.to_utf16_vec(),
            CHANGE_ETC, FLAG_ONEWAY, false, |mut output| {
                parcel::write_int(&mut output, i32::from(self_change))?;
                parcel::write_int(&mut output, uris.as_ref().map_or(-1, |uris| uris.len() as i32))?;
                if let Some(uris) = &uris {
                    for uri in uris {
                        parcel::write_int(&mut output, i32::from(uri.is_some()))?;
                        if let Some(uri) = uri { crate::native_uri::StringUri::parse_utf16(uri.clone()).write_to_parcel(&mut output)?; }
                    }
                }
                parcel::write_int(&mut output, flags)?;
                parcel::write_int(&mut output, user)
            })?;
        Ok(())
    }
}
/// Original Stub.asInterface, keeping a local observer's synchronous delivery.
pub fn observer_from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IContentObserver>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IContentObserver>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpContentObserver::from_binder(binder)?)))
}
fn observer_endpoint(code: TransactionCode) -> Option<Endpoint> {
    let method = match code { CHANGE => "onChange", CHANGE_ETC => "onChangeEtc", _ => return None };
    Some(Endpoint { binder_class: "android.database.ContentObserver$Transport", method_name: method,
        transaction_code: code as i32, trace_name: None })
}
fn read_uri(input: &BorrowedParcel<'_>) -> binder::Result<Option<Vec<u16>>> {
    if parcel::read_int(input) == 0 { return Ok(None); }
    Ok(crate::native_uri::StringUri::read_from_parcel(input)?.map(|uri| uri.as_utf16().to_vec()))
}
fn observer_transact(observer: &dyn IContentObserver, code: TransactionCode,
    input: &BorrowedParcel<'_>, output: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(endpoint) = observer_endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(endpoint)?;
    let result = (|| {
        let self_change = parcel::read_int(input) != 0;
        let (uris, flags) = if code == CHANGE { (Some(vec![read_uri(input)?]), 0) } else {
            let size = parcel::read_int(input);
            let uris = if size < 0 { None } else {
                let mut uris = Vec::new();
                for _ in 0..size { uris.push(read_uri(input)?); }
                Some(uris)
            };
            (uris, parcel::read_int(input))
        };
        let user = parcel::read_int(input);
        crate::native_parcel_owner::enforce_no_data_avail(input)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        observer.on_change(self_change, uris, flags, user)
    })();
    if let Err(error) = result { return escape(&mut dispatch, CursorFailure::status(error), input, output); }
    dispatch.finish(input, output);
    Ok(())
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn observer_before_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    observer_endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
        native_framework_binder_dispatch_client::preopen(endpoint, flags))
}
fn configure_observer(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, observer_before_header);
}

/// Original BulkCursorDescriptor, retaining the same local fields until a remote Parcel copies them.
pub struct Descriptor {
    /// The original cursor adaptor Binder; a null wire value remains null.
    pub cursor: Option<Strong<dyn IBulkCursor>>,
    /// The same original getColumnNames array's transport projection.
    pub columns: Option<Vec<Option<Vec<u16>>>>,
    /// Original getWantsAllOnMoveCalls.
    pub wants_all_on_move: bool,
    /// Original lazily evaluated getCount.
    pub count: i32,
    /// Original current window, with one acquired transfer reference on the sending side.
    pub window: Option<Arc<dyn CursorWindow>>,
}
impl Descriptor {
    /// Original field order and PARCELABLE_WRITE_RETURN_VALUE transfer semantics.
    pub fn write(&self, output: &mut BorrowedParcel<'_>) -> Result<(), CursorFailure> {
        let cursor = self.cursor.as_ref().map(|cursor| cursor.as_binder());
        parcel::write_strong_binder(output, cursor.as_ref()).map_err(CursorFailure::status)?;
        parcel::write_int(output, self.columns.as_ref().map_or(-1, |values| values.len() as i32))
            .map_err(CursorFailure::status)?;
        if let Some(columns) = &self.columns {
            for name in columns { parcel::write_string16(output, name.as_deref()).map_err(CursorFailure::status)?; }
        }
        parcel::write_int(output, i32::from(self.wants_all_on_move)).map_err(CursorFailure::status)?;
        parcel::write_int(output, self.count).map_err(CursorFailure::status)?;
        parcel::write_int(output, i32::from(self.window.is_some())).map_err(CursorFailure::status)?;
        if let Some(window) = &self.window { window.write_to_parcel(output, true)?; }
        Ok(())
    }
    /// Original CREATOR uses any nonzero window marker, unlike BulkCursorProxy.getWindow.
    pub fn read(input: &BorrowedParcel<'_>, readers: WireOwners) -> Result<Self, CursorFailure> {
        let cursor = parcel::read_strong_binder(input).map(bulk_from_binder).transpose()?;
        let length = parcel::read_int(input);
        let columns = if length < 0 { None } else {
            let mut columns = Vec::new();
            for _ in 0..length { columns.push(parcel::read_string16(input)); }
            Some(columns)
        };
        let wants_all_on_move = parcel::read_int(input) != 0;
        let count = parcel::read_int(input);
        let window = if parcel::read_int(input) == 0 { None } else { Some((readers.window)(input)?) };
        Ok(Self { cursor, columns, wants_all_on_move, count, window })
    }
}
