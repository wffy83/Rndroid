// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContentProviderNative's real Cursor/BulkCursor path on the same Provider Binder.
//! The existing Native owner-specific methods keep their five wire transactions; transaction
//! six is this paired native Cursor query, not another provider/authority or a rows protocol.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use binder::binder_impl::{Binder, TransactionCode, FIRST_CALL_TRANSACTION};
use crate::native_database_cursor::{bulk::{ClientAdaptor, ProviderAdaptor},
    contract::{CrossProcessCursor, CursorFailure},
    protocol::{Descriptor, IContentObserver, read_exception, write_database_failure}};
use native_binder_death::proxy as parcel;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use crate::native_content_runtime::ContentCursorQuery;

const DESCRIPTOR: &str = "android.content.nativecontent.INativeContentProvider";
const QUERY_CURSOR: TransactionCode = FIRST_CALL_TRANSACTION + 5;
const INSERT_VALUES: TransactionCode = FIRST_CALL_TRANSACTION + 6;
const DELETE_SELECTION: TransactionCode = FIRST_CALL_TRANSACTION + 7;
const GET_TYPE_UTF16: TransactionCode = FIRST_CALL_TRANSACTION + 8;
const GET_TYPE_ANONYMOUS: TransactionCode = FIRST_CALL_TRANSACTION + 9;

/// The same provider interface used by Binder's existing generated transport types.
pub trait ProviderTransport: Interface {
    // Only the resident implementation owns an endpoint. A Binder proxy has no second
    // data or provider registry; client query dispatch below uses its actual Binder.
    /// Returns the same resident endpoint, or None for the existing Binder proxy.
    fn resident_endpoint(&self) -> Option<Arc<dyn ContentProviderEndpoint>>;
}
binder::declare_binder_interface! {
    ProviderTransport[DESCRIPTOR] {
        native: BnProviderTransport(on_transact), proxy: BpProviderTransport {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl ProviderTransport for NativeContentProviderBinder {
    fn resident_endpoint(&self) -> Option<Arc<dyn ContentProviderEndpoint>> { Some(self.endpoint.clone()) }
}
impl ProviderTransport for Binder<BnProviderTransport> {
    fn resident_endpoint(&self) -> Option<Arc<dyn ContentProviderEndpoint>> { self.0.resident_endpoint() }
}
impl ProviderTransport for BpProviderTransport {
    fn resident_endpoint(&self) -> Option<Arc<dyn ContentProviderEndpoint>> { None }
}
pub(super) fn export(endpoint: Arc<dyn ContentProviderEndpoint>) -> Strong<dyn INativeContentProvider> {
    let binder = BnProviderTransport::new_binder(NativeContentProviderBinder { endpoint },
        BinderFeatures::default()).as_binder();
    // The descriptor is unchanged. Binder's mature FromIBinder explicitly handles a local
    // class with an equal descriptor via a proxy instead of casting another Rust layout.
    binder.into_interface().expect("ContentProvider transport retains its original descriptor")
}
fn endpoint(code: TransactionCode) -> Endpoint {
    Endpoint { binder_class: "android.content.ContentProvider$Transport",
        method_name: match code { QUERY_CURSOR => "query", INSERT_VALUES => "insert",
            DELETE_SELECTION => "delete", GET_TYPE_UTF16 => "getType",
            GET_TYPE_ANONYMOUS => "getTypeAnonymous",
            _ => unreachable!("paired provider transaction") },
        transaction_code: code as i32, trace_name: None }
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    if matches!(code, QUERY_CURSOR | INSERT_VALUES | DELETE_SELECTION | GET_TYPE_UTF16 | GET_TYPE_ANONYMOUS) {
        native_framework_binder_dispatch_client::preopen(endpoint(code), flags)
    }
    else { std::ptr::null_mut() }
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
fn write_texts(output: &mut BorrowedParcel<'_>, values: Option<&[Option<Vec<u16>>]>)
    -> binder::Result<()> {
    parcel::write_int(output, values.map_or(-1, |values| values.len() as i32))?;
    if let Some(values) = values { for value in values { parcel::write_string16(output, value.as_deref())?; } }
    Ok(())
}
fn read_texts(input: &BorrowedParcel<'_>) -> Option<Vec<Option<Vec<u16>>>> {
    let count = parcel::read_int(input);
    if count < 0 { return None; }
    Some((0..count).map(|_| parcel::read_string16(input)).collect())
}
/// The same actual native Binder class exposes its resident endpoint for local
/// IContentProvider calls. A proxy returns None; no owner state, rows or callback
/// pointers are reconstructed from a matching descriptor or a remote parcel.
pub(super) fn local(binder: &SpIBinder) -> Option<Arc<dyn ContentProviderEndpoint>> {
    let transport: Strong<dyn ProviderTransport> = binder.clone().into_interface().ok()?;
    transport.resident_endpoint()
}
pub(super) fn local_attribution(attribution: &ContentAttribution) -> Result<ContentAttribution, ContentError> {
    // Stub.asInterface's resident call passes the original source unchanged. It neither
    // unparcels nor overwrites the Context's UID/PID with a nested Binder caller identity.
    Ok(attribution.clone())
}
pub(super) fn query(binder: &SpIBinder, attribution: &ContentAttribution,
    query: &ContentCursorQuery) -> Result<Option<Arc<dyn CrossProcessCursor>>, CursorFailure> {
    if let Some(endpoint) = local(binder) {
        return endpoint.query_cursor(&local_attribution(attribution).map_err(content_failure)?, query);
    }
    let readers = crate::native_sqlite_runtime::cursor_wire_owners();
    let client = ClientAdaptor::new(readers)?;
    let result: Result<Option<Arc<dyn CrossProcessCursor>>, CursorFailure> = (|| {
        let transaction = parcel::transact_with_descriptor_typed(binder,
            &DESCRIPTOR.to_utf16_vec(), QUERY_CURSOR, 0, true,
            |mut data| {
                data.write(&attribution_to_wire(attribution)).map_err(Status::from)?;
                write_uri(&mut data, Some(&query.uri))?;
                // Original ContentProviderProxy writes zero for both null and empty
                // projection; ContentProviderNative exposes null in either case.
                write_texts(&mut data, query.projection.as_deref().filter(|values| !values.is_empty()))?;
                parcel::write_string16(&mut data, query.selection.as_deref())?;
                write_texts(&mut data, query.selection_args.as_deref())?;
                parcel::write_string16(&mut data, query.sort_order.as_deref())?;
                parcel::write_strong_binder(&mut data, Some(&client.observer().as_binder()))?;
                // Public SQL overload's actual cancellationSignal=null. Non-null producer
                // support is not fabricated or silently ignored by this selected receiver.
                parcel::write_strong_binder(&mut data, None)
            }).map_err(CursorFailure::status)?;
        let reply = transaction.parcel.expect("synchronous ContentProvider query reply");
        read_exception(reply.borrowed_ref(), readers)?;
        if parcel::read_int(reply.borrowed_ref()) == 0 { return Ok(None); }
        client.initialize(Descriptor::read(reply.borrowed_ref(), readers)?);
        Ok(Some(client.clone() as Arc<dyn CrossProcessCursor>))
    })();
    // Only actual RemoteException/RuntimeException enter its original catch. A true
    // Error is not silently captured as Exception or given an extra explicit close.
    match &result {
        Ok(None) => { client.close()?; },
        Err(error) if error.is_remote() || error.is_runtime_exception() => { client.close()?; },
        _ => {},
    }
    result
}
pub(super) fn insert(binder: &SpIBinder, attribution: &ContentAttribution, uri: &native_uri_abi::UriReference,
    values: Option<Arc<crate::native_content_values::ContentValues>>) -> Result<Option<native_uri_abi::UriReference>, CursorFailure> {
    if let Some(endpoint) = local(binder) {
        return endpoint.insert_values(&local_attribution(attribution).map_err(content_failure)?, uri, values);
    }
    let transaction = parcel::transact_with_descriptor_typed(binder,
        &DESCRIPTOR.to_utf16_vec(), INSERT_VALUES, 0, true, |mut data| {
            data.write(&attribution_to_wire(attribution)).map_err(Status::from)?;
            write_uri(&mut data, Some(uri))?;
            parcel::write_int(&mut data, i32::from(values.is_some()))?;
            if let Some(values) = values { values.write(&mut data)?; }
            Ok(())
        }).map_err(CursorFailure::status)?;
    let reply = transaction.parcel.expect("synchronous ContentProvider insert reply");
    read_exception(reply.borrowed_ref(), crate::native_sqlite_runtime::cursor_wire_owners())?;
    read_optional_uri(reply.borrowed_ref())
}
pub(super) fn get_type(binder: &SpIBinder, attribution: Option<&ContentAttribution>, uri: &native_uri_abi::UriReference)
    -> Result<Option<Vec<u16>>, CursorFailure> {
    if let Some(endpoint) = local(binder) {
        return match attribution {
            Some(attribution) => endpoint.get_type_utf16(&local_attribution(attribution).map_err(content_failure)?, uri),
            None => endpoint.get_type_anonymous(uri),
        };
    }
    let code = if attribution.is_some() { GET_TYPE_UTF16 } else { GET_TYPE_ANONYMOUS };
    let transaction = parcel::transact_with_descriptor_typed(binder,
        &DESCRIPTOR.to_utf16_vec(), code, 0, true, |mut data| {
            if let Some(attribution) = attribution {
                data.write(&attribution_to_wire(attribution)).map_err(Status::from)?;
            }
            write_uri(&mut data, Some(uri))
        }).map_err(CursorFailure::status)?;
    let reply = transaction.parcel.expect("synchronous ContentProvider getType reply");
    read_exception(reply.borrowed_ref(), crate::native_sqlite_runtime::cursor_wire_owners())?;
    Ok(parcel::read_string16(reply.borrowed_ref()))
}
pub(super) fn delete(binder: &SpIBinder, attribution: &ContentAttribution, uri: &native_uri_abi::UriReference,
    selection: Option<&[u16]>, arguments: Option<&[Option<Vec<u16>>]>) -> Result<i32, CursorFailure> {
    if let Some(endpoint) = local(binder) {
        return endpoint.delete_selection(&local_attribution(attribution).map_err(content_failure)?, uri,
            selection, arguments);
    }
    let transaction = parcel::transact_with_descriptor_typed(binder,
        &DESCRIPTOR.to_utf16_vec(), DELETE_SELECTION, 0, true, |mut data| {
            data.write(&attribution_to_wire(attribution)).map_err(Status::from)?;
            write_uri(&mut data, Some(uri))?;
            parcel::write_string16(&mut data, selection)?;
            write_texts(&mut data, arguments)
        }).map_err(CursorFailure::status)?;
    let reply = transaction.parcel.expect("synchronous ContentProvider delete reply");
    read_exception(reply.borrowed_ref(), crate::native_sqlite_runtime::cursor_wire_owners())?;
    Ok(parcel::read_int(reply.borrowed_ref()))
}
fn write_uri(output: &mut BorrowedParcel<'_>, uri: Option<&native_uri_abi::UriReference>)
    -> binder::Result<()> {
    match uri {
        Some(uri) => unsafe { crate::native_uri::retain_reference(uri) }.write_to_parcel(output),
        None => parcel::write_int(output, 0),
    }
}
fn read_optional_uri(input: &BorrowedParcel<'_>)
    -> Result<Option<native_uri_abi::UriReference>, CursorFailure> {
    crate::native_uri::Uri::read_from_parcel(input).map(|uri|
        uri.map(|uri| crate::native_uri::sdk_reference(Arc::new(uri)))).map_err(CursorFailure::status)
}
fn read_uri(input: &BorrowedParcel<'_>) -> Result<native_uri_abi::UriReference, CursorFailure> {
    read_optional_uri(input)?.ok_or_else(|| CursorFailure::original(
        native_throwable_sdk::null_pointer_message(Some(&"uri".to_utf16_vec()))))
}
fn transact_mutation(resident: &NativeContentProviderBinder, code: TransactionCode,
    input: &BorrowedParcel<'_>, output: &mut BorrowedParcel<'_>) -> Result<(), CursorFailure> {
    let attribution: WireAttribution = input.read().map_err(|e| CursorFailure::status(e.into()))?;
    let uri = read_uri(input)?;
    if code == INSERT_VALUES {
        let values = if parcel::read_int(input) != 0 {
            Some(crate::native_content_values::ContentValues::read(input).map_err(CursorFailure::original)?)
        } else { None };
        let attribution = local_attribution_wire(&attribution)?;
        let result = resident.endpoint.insert_values(&attribution, &uri, values)?;
        parcel::write_int(output, 0).map_err(CursorFailure::status)?;
        write_uri(output, result.as_ref()).map_err(CursorFailure::status)
    } else {
        let selection = parcel::read_string16(input);
        let arguments = read_texts(input);
        let attribution = local_attribution_wire(&attribution)?;
        let result = resident.endpoint.delete_selection(&attribution, &uri, selection.as_deref(), arguments.as_deref())?;
        parcel::write_int(output, 0).map_err(CursorFailure::status)?;
        parcel::write_int(output, result).map_err(CursorFailure::status)
    }
}
fn local_attribution_wire(attribution: &WireAttribution) -> Result<ContentAttribution, CursorFailure> {
    attribution_from_wire(attribution, &BinderTransactionContext::capture()).map_err(content_failure)
}
fn on_transact(service: &dyn ProviderTransport, code: TransactionCode,
    input: &BorrowedParcel<'_>, output: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let resident = NativeContentProviderBinder { endpoint: service.resident_endpoint()
        .expect("resident ContentProvider transaction owns its original endpoint") };
    if !matches!(code, QUERY_CURSOR | INSERT_VALUES | DELETE_SELECTION | GET_TYPE_UTF16 | GET_TYPE_ANONYMOUS) {
        return legacy(&resident, code, input, output);
    }
    let mut dispatch = Transaction::enter(endpoint(code))?;
    let result = if matches!(code, GET_TYPE_UTF16 | GET_TYPE_ANONYMOUS) { (|| {
        let attribution: Option<WireAttribution> = if code == GET_TYPE_UTF16 {
            Some(input.read().map_err(|e| CursorFailure::status(e.into()))?)
        } else { None };
        let uri = read_uri(input)?;
        let result = match attribution {
            Some(attribution) => resident.endpoint.get_type_utf16(&local_attribution_wire(&attribution)?, &uri),
            None => resident.endpoint.get_type_anonymous(&uri),
        }?;
        parcel::write_int(output, 0).map_err(CursorFailure::status)?;
        parcel::write_string16(output, result.as_deref()).map_err(CursorFailure::status)
    })() } else if code != QUERY_CURSOR { transact_mutation(&resident, code, input, output) } else { (|| {
        let attribution: WireAttribution = input.read().map_err(|e| CursorFailure::status(e.into()))?;
        let uri = read_uri(input)?;
        let query = ContentCursorQuery { uri, projection: read_texts(input)
                .filter(|values| !values.is_empty()),
            selection: parcel::read_string16(input), selection_args: read_texts(input),
            sort_order: parcel::read_string16(input) };
        let observer = parcel::read_strong_binder(input).map(|binder|
            binder.into_interface::<dyn IContentObserver>().map_err(|e| CursorFailure::status(e.into())))
            .transpose()?;
        let cancellation = parcel::read_strong_binder(input);
        if cancellation.is_some() {
            return Err(CursorFailure::original(native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "ContentProvider query cancellation producer is not paired"))));
        }
        let transaction = BinderTransactionContext::capture();
        let attribution = attribution_from_wire(&attribution, &transaction).map_err(content_failure)?;
        let mut cursor = resident.endpoint.query_cursor(&attribution, &query)?;
        if cursor.is_none() {
            parcel::write_int(output, 0).map_err(CursorFailure::status)?;
            return parcel::write_int(output, 0).map_err(CursorFailure::status);
        }
        let mut adaptor: Option<Arc<ProviderAdaptor>> = None;
        let result = (|| {
            let name = resident.endpoint.cursor_provider_name()?;
            let observer = observer.ok_or_else(|| CursorFailure::original(
                native_throwable_sdk::null_pointer_failure()))?;
            adaptor = Some(ProviderAdaptor::new(cursor.as_ref().unwrap().clone(), observer,
                name, crate::native_sqlite_runtime::cursor_wire_owners())?);
            cursor = None;
            let descriptor = adaptor.as_ref().unwrap().descriptor()?;
            // Original ownership transfer precedes writing reply/header/ashmem. The Binder
            // in this same descriptor, not a local cleanup backstop, now owns the adaptor.
            adaptor = None;
            parcel::write_int(output, 0).map_err(CursorFailure::status)?;
            parcel::write_int(output, 1).map_err(CursorFailure::status)?;
            descriptor.write(output)
        })();
        // Original nested finally order and exception priority. Do not hide failures or
        // close a successfully transferred cursor on a later Parcel-write failure.
        if let Some(adaptor) = adaptor { adaptor.close_cursor()?; }
        if let Some(cursor) = cursor { cursor.close()?; }
        result
    })() };
    match result {
        Ok(()) => { dispatch.finish(input, output); Ok(()) },
        Err(failure) => write_database_failure(&mut dispatch, failure, input, output),
    }
}
fn content_failure(error: ContentError) -> CursorFailure {
    let class = match &error {
        ContentError::Database { class, .. } | ContentError::DatabaseTransport { class, .. } => *class,
        _ => native_sqlite_error_class::DatabaseExceptionClass::Unknown,
    };
    let message = match &error { ContentError::Database { message, .. } =>
        message.as_ref().map(|value| value.to_utf16_vec()), _ => None };
    let mut failure = CursorFailure::original(error.into_callback_failure());
    if class != native_sqlite_error_class::DatabaseExceptionClass::Unknown { failure.class = class; }
    if message.is_some() { failure.message = message; }
    failure
}
// These five cases preserve the existing generated Native owner-specific wire exactly.
// There is still one provider Binder identity. No nested local transaction/second Binder
// is introduced merely to hand legacy requests to another generated dispatcher.
fn legacy(service: &dyn INativeContentProvider, code: TransactionCode,
    input: &BorrowedParcel<'_>, output: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    use native_content_aidl::aidl::android::content::nativecontent::INativeContentProvider::transactions;
    macro_rules! reply { ($result:expr) => {
        match $result { Ok(value) => { output.write(&Status::from(StatusCode::OK))?; output.write(&value) },
            Err(error) => output.write(&error) }
    }; }
    match code {
        transactions::r#query => {
            let attribution = input.read()?;
            let uri = input.read()?;
            let projection: Option<Vec<Option<String>>> = input.read()?;
            let arguments: Option<Vec<Option<WireNamedValue>>> = input.read()?;
            reply!(service.r#query(&attribution, &uri, projection.as_deref(), arguments.as_deref()))
        },
        transactions::r#call => {
            let attribution = input.read()?;
            let authority: String = input.read()?;
            let method: String = input.read()?;
            let argument: Option<String> = input.read()?;
            let extras: Option<Vec<Option<WireNamedValue>>> = input.read()?;
            reply!(service.r#call(&attribution, &authority, &method, argument.as_deref(), extras.as_deref()))
        },
        transactions::r#mutate => {
            let attribution = input.read()?;
            let kind: i32 = input.read()?;
            let uri = input.read()?;
            let values: Vec<WireNamedValue> = input.read()?;
            let arguments: Option<Vec<Option<WireNamedValue>>> = input.read()?;
            reply!(service.r#mutate(&attribution, kind, &uri, &values, arguments.as_deref()))
        },
        transactions::r#openFile => {
            let attribution = input.read()?;
            let uri = input.read()?;
            let mode: String = input.read()?;
            reply!(service.r#openFile(&attribution, &uri, &mode))
        },
        transactions::r#getType => {
            let attribution = input.read()?;
            let uri = input.read()?;
            reply!(service.r#getType(&attribution, &uri))
        },
        _ => Err(StatusCode::UNKNOWN_TRANSACTION),
    }
}
