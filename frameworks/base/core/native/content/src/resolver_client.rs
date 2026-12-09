// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original Context resolver executes every operation in its allocating image. The client
//! copies only operation inputs/results; provider tables, leases and trait objects stay there.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_content_runtime::{ContentArguments, ContentAttribution, ContentCall, ContentCallResult, ContentError,
    ContentQuery, ContentQueryResult, ContentUri, ContentValue, NativeContentResolver,
    ProviderLease, ProviderReference};
use native_content_resolver_abi as abi;
use std::{ffi::c_void, sync::Arc};

/// Framework operation wrapper around the canonical opaque resolver reference.
#[derive(Clone)]
pub struct ContentResolverClient(native_content_resolver_sdk::ContentResolverClient);

impl ContentResolverClient {
    /// Takes one reference transferred by the Context's original resolver owner.
    /// # Safety
    /// The handle must own one live resolver reference with matching owner callbacks. Its
    /// owner image must remain mapped until this client and all its clones are released.
    pub unsafe fn from_owned(resolver: abi::Resolver) -> Self {
        Self(native_content_resolver_sdk::ContentResolverClient::from_owned(resolver))
    }

    /// Uses the existing SDK resolver reference for operations in its Framework owner.
    pub fn from_sdk(resolver: native_content_resolver_sdk::ContentResolverClient) -> Self {
        Self(resolver)
    }

    /// Borrowed view. A cross-image Settings owner retains it before storing anything.
    pub fn as_c_reference(&self) -> abi::Resolver { self.0.as_c_reference() }

    /// Borrows the canonical resolver lease for the existing pure SDK read projection.
    pub fn as_sdk_reference(&self) -> &native_content_resolver_sdk::ContentResolverClient {
        &self.0
    }

    pub fn attribution(&self) -> ContentAttribution {
        #[cfg(target_os = "android")]
        {
            let reference = self.as_c_reference();
            // Same-platform readers retain this original resolver allocation.
            // Its immutable AttributionSource must not be flattened through the
            // legacy scalar-metadata callback and then given a new token/chain.
            if !reference.data.is_null()
                && std::ptr::eq(reference.issuer, std::ptr::from_ref(&ISSUER).cast()) {
                return unsafe { (*reference.data.cast::<NativeContentResolver>())
                    .attribution().clone() };
            }
        }
        let mut output = None;
        let resolver = self.as_c_reference();
        unsafe { (resolver.attribution)(resolver.data,
            (&mut output as *mut Option<ContentAttribution>).cast(), receive_attribution); }
        output.expect("ContentResolver owner must return its attribution")
    }

    /// Same-platform Settings read of the allocating resolver's immutable Context user.
    /// The held SDK lease remains live for this synchronous borrow. Resident callbacks
    /// identify this owner's actual allocation; no foreign Rust payload is interpreted.
    pub fn context_user_id(&self) -> Result<i32, ContentError> {
        let reference = self.as_c_reference();
        if reference.data.is_null()
            || !std::ptr::eq(reference.issuer, std::ptr::from_ref(&ISSUER).cast()) {
            return Err(ContentError::Operation(
                "ContentResolver Context user reader is not paired with its allocating owner".into()));
        }
        Ok(unsafe { (*reference.data.cast::<NativeContentResolver>()).context_user_id() })
    }

    /// Same-platform projection of the original resolver, after the existing
    /// issuing-owner check. The SDK lease remains held across this clone; no
    /// second Context, provider table, observer cache or resolver is constructed.
    pub fn local_owner(&self) -> Result<NativeContentResolver, ContentError> {
        self.context_user_id()?;
        let reference = self.as_c_reference();
        Ok(unsafe { (*reference.data.cast::<NativeContentResolver>()).clone() })
    }

    pub fn acquire_stable(&self, authority: &str, user_id: i32)
        -> Result<ProviderLeaseClient, ContentError> {
        let mut output = None;
        let resolver = self.as_c_reference();
        unsafe { (resolver.acquire_stable)(resolver.data, bytes(authority.as_bytes()), user_id,
            (&mut output as *mut Option<Result<ProviderLeaseClient, ContentError>>).cast(),
            receive_provider, receive_provider_error); }
        output.expect("ContentResolver owner must complete stable acquisition")
    }

    pub fn call(&self, user_id: i32, call: &ContentCall)
        -> Result<Option<ContentCallResult>, ContentError> {
        let (extras, _extra_strings) = values_view(call.extras.as_ref());
        let request = abi::Call {
            authority: bytes(call.authority.as_bytes()), method: bytes(call.method.as_bytes()),
            argument: bytes(call.argument.as_deref().unwrap_or("").as_bytes()),
            has_argument: call.argument.is_some(), extras: extras.as_ptr(),
            extras_len: extras.len(), has_extras: call.extras.is_some(),
        };
        let mut output: Option<Result<Option<ContentCallResult>, ContentError>> = None;
        let resolver = self.as_c_reference();
        unsafe { (resolver.call)(resolver.data, user_id, &request,
            (&mut output as *mut Option<Result<Option<ContentCallResult>, ContentError>>).cast(),
            receive_result, receive_error); }
        output.expect("ContentResolver owner must complete its synchronous call")
    }
}

/// Stable lease allocated in the original resolver image. Clones retain the same lease owner.
pub struct ProviderLeaseClient(abi::Provider);
unsafe impl Send for ProviderLeaseClient {}
unsafe impl Sync for ProviderLeaseClient {}
impl Clone for ProviderLeaseClient {
    fn clone(&self) -> Self {
        unsafe { (self.0.retain)(self.0.data); }
        Self(self.0)
    }
}
impl Drop for ProviderLeaseClient {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data); } }
}
impl ProviderLeaseClient {
    /// Original explicit ContentProviderClient.release on the same retained object. Existing
    /// clones do not postpone close; dropping a reference remains a separate operation.
    pub fn release(&self) -> Result<bool, ContentError> {
        let mut released = false;
        let mut failure: Option<Result<ProviderLeaseClient, ContentError>> = None;
        unsafe { (self.0.close)(self.0.data, &mut released,
            (&mut failure as *mut Option<Result<ProviderLeaseClient, ContentError>>).cast(),
            receive_provider_error); }
        match failure { Some(Err(error)) => Err(error), None => Ok(released),
            Some(Ok(_)) => unreachable!("close error callback cannot return a provider") }
    }
    /// Takes one reference returned by the resolver allocating image.
    /// # Safety
    /// The handle must own a live provider reference with matching callbacks.
    pub unsafe fn from_owned(provider: abi::Provider) -> Self { Self(provider) }

    /// Borrowed view; retain it before storing or transferring outside this method's lifetime.
    pub fn as_c_reference(&self) -> abi::Provider { self.0 }

    pub fn call(&self, attribution: &ContentAttribution, call: &ContentCall)
        -> Result<Option<ContentCallResult>, ContentError> {
        let (extras, _strings) = values_view(call.extras.as_ref());
        let request = abi::Call { authority: bytes(call.authority.as_bytes()),
            method: bytes(call.method.as_bytes()),
            argument: bytes(call.argument.as_deref().unwrap_or("").as_bytes()),
            has_argument: call.argument.is_some(), extras: extras.as_ptr(),
            extras_len: extras.len(), has_extras: call.extras.is_some() };
        let attribution = attribution_view(attribution);
        let mut output = None;
        unsafe { (self.0.call)(self.0.data, &attribution, &request,
            (&mut output as *mut Option<Result<Option<ContentCallResult>, ContentError>>).cast(),
            receive_result, receive_error); }
        output.expect("ContentProvider owner must complete its call")
    }

    pub fn query(&self, attribution: &ContentAttribution, query: &ContentQuery)
        -> Result<Option<ContentQueryResult>, ContentError> {
        let projection: Vec<_> = query.projection.as_ref().into_iter().flat_map(|v| v.iter())
            .map(|value| bytes(value.as_bytes())).collect();
        let (arguments, _strings) = values_view(query.arguments.as_ref());
        let uri = query.uri.encoded();
        let request = abi::Query { uri: bytes(uri.as_bytes()), projection: projection.as_ptr(),
            projection_len: projection.len(), has_projection: query.projection.is_some(),
            arguments: arguments.as_ptr(), arguments_len: arguments.len(),
            has_arguments: query.arguments.is_some() };
        let attribution = attribution_view(attribution);
        let mut output = None;
        unsafe { (self.0.query)(self.0.data, &attribution, &request,
            (&mut output as *mut Option<Result<Option<ContentQueryResult>, ContentError>>).cast(),
            receive_query_result, receive_query_error); }
        output.expect("ContentProvider owner must complete its query")
    }
}

/// Exports one Content error through its original typed C carrier. The receiver must consume
/// transferred failure/status references synchronously before this function returns.
/// # Safety
/// `output` and `receive` must form a valid synchronous callback pair.
pub unsafe fn export_content_error(cause: ContentError, output: *mut c_void,
    receive: abi::ErrorReceiver) {
    report_error(cause, output, receive)
}

pub use native_content_error::import_content_error;

fn attribution_view(value: &ContentAttribution) -> abi::Attribution {
    abi::Attribution { pid: value.calling_pid, uid: value.calling_uid,
        package: bytes(value.calling_package.as_bytes()),
        tag: bytes(value.attribution_tag.as_deref().unwrap_or("").as_bytes()),
        has_tag: value.attribution_tag.is_some() }
}
unsafe fn read_attribution(value: &abi::Attribution) -> ContentAttribution {
    ContentAttribution { calling_pid: value.pid, calling_uid: value.uid,
        calling_package: text(value.package).to_owned(),
        attribution_tag: value.has_tag.then(|| text(value.tag).to_owned()),
        // This existing flat metadata API does not claim to transfer AttributionSource.
        // Actual Context/query/ContentProviderClient calls retain the owner-issued source.
        #[cfg(target_os = "android")]
        attribution_source: None }
}
unsafe extern "C" fn receive_attribution(output: *mut c_void, value: abi::Attribution) {
    *output.cast::<Option<ContentAttribution>>() = Some(read_attribution(&value));
}
unsafe extern "C" fn receive_provider(output: *mut c_void, provider: abi::Provider) {
    *output.cast::<Option<Result<ProviderLeaseClient, ContentError>>>() =
        Some(Ok(ProviderLeaseClient(provider)));
}
unsafe extern "C" fn receive_provider_error(output: *mut c_void, error: *const abi::Error) {
    let mut slot: Option<Result<Option<ContentCallResult>, ContentError>> = None;
    receive_error((&mut slot as *mut Option<Result<Option<ContentCallResult>, ContentError>>).cast(), error);
    let failure = slot.expect("provider acquisition failure callback")
        .expect_err("provider acquisition error callback cannot succeed");
    *output.cast::<Option<Result<ProviderLeaseClient, ContentError>>>() = Some(Err(failure));
}

impl NativeContentResolver {
    /// Transfers an opaque reference to this resolver; only its creating image dereferences it.
    pub fn into_c_reference(self) -> abi::Resolver {
        abi::Resolver { issuer: std::ptr::from_ref(&ISSUER).cast(), data: Arc::into_raw(Arc::new(self)).cast(),
            retain: retain_resolver, release: release_resolver, attribution: resolver_attribution,
            call: resolver_call, acquire_stable: resolver_acquire_stable,
            #[cfg(target_os = "android")]
            acquire_provider_client: resolver_acquire_provider_client,
            #[cfg(target_os = "android")]
            query_cursor: resolver_query_cursor }
    }
}

unsafe extern "C" fn resolver_attribution(data: *const c_void, output: *mut c_void,
    receive: abi::AttributionReceiver) {
    receive(output, attribution_view((*data.cast::<NativeContentResolver>()).attribution()));
}

unsafe extern "C" fn resolver_acquire_stable(data: *const c_void, authority: abi::Bytes,
    user_id: i32, output: *mut c_void, receive: abi::ProviderReceiver,
    error: abi::ErrorReceiver) {
    let resolver = &*data.cast::<NativeContentResolver>();
    match resolver.acquire_authority(text(authority), user_id, ProviderReference::Stable) {
        Ok(lease) => receive(output, abi::Provider { data: Arc::into_raw(Arc::new(lease)).cast(),
            retain: retain_provider, release: release_provider,
            close: close_provider, call: provider_call, query: provider_query,
            #[cfg(target_os = "android")]
            query_cursor: lease_query_cursor,
            #[cfg(target_os = "android")]
            get_type: lease_type,
            #[cfg(target_os = "android")]
            insert: lease_insert,
            #[cfg(target_os = "android")]
            delete: lease_delete }),
        Err(cause) => report_error(cause, output, error),
    }
}

// API: M:android.content.ContentResolver#acquireContentProviderClient(android.net.Uri)
#[cfg(target_os = "android")]
unsafe extern "C" fn resolver_acquire_provider_client(data: *const c_void, uri: *const native_uri_abi::UriReference,
    output: *mut c_void, receive: abi::NullableProviderReceiver, error: abi::ErrorReceiver) {
    let resolver = &*data.cast::<NativeContentResolver>();
    let result = uri.as_ref().ok_or_else(|| ContentError::Original(
        native_throwable_sdk::null_pointer_message(Some(&"uri".to_utf16_vec()))))
        .and_then(|uri| resolver.acquire_cursor_provider(uri,
            resolver.context_user_id(), ProviderReference::Stable));
    match result {
        Ok(None) => receive(output, std::ptr::null()),
        #[cfg(not(target_os = "android"))]
        Ok(Some(lease)) => receive(output, &abi::Provider {
            data: Arc::into_raw(Arc::new(lease)).cast(),
            retain: retain_provider, release: release_provider,
            close: close_provider, call: provider_call, query: provider_query,
        }),
        #[cfg(target_os = "android")]
        Ok(Some(lease)) => match crate::native_content_runtime::cursor_query::ProviderClientRoot::new(
            lease, resolver.attribution().clone()) {
            Ok(client) => receive(output, &abi::Provider {
                data: Arc::into_raw(Arc::new(client)).cast(),
                retain: retain_client, release: release_client, close: close_client,
                call: client_call, query: client_query, query_cursor: client_query_cursor,
                get_type: client_type, insert: client_insert, delete: client_delete,
            }),
            Err(cause) => report_error(ContentError::Original(cause.original), output, error),
        },
        Err(cause) => report_error(cause, output, error),
    }
}

#[cfg(target_os = "android")]
unsafe fn read_cursor_uri(uri: *const native_uri_abi::UriReference)
    -> Result<native_uri_abi::UriReference, ContentError> {
    uri.as_ref().cloned().ok_or_else(|| ContentError::Original(
        native_throwable_sdk::null_pointer_message(Some(&"uri".to_utf16_vec()))))
}
#[cfg(target_os = "android")]
unsafe fn read_cursor_query(query: &abi::CursorQuery)
    -> Result<crate::native_content_runtime::ContentCursorQuery, ContentError> {
    unsafe fn units(value: &abi::Utf16String) -> Option<Vec<u16>> {
        if value.is_null { None } else if value.len == 0 { Some(Vec::new()) }
        else { Some(std::slice::from_raw_parts(value.data, value.len).to_vec()) }
    }
    unsafe fn array(values: *const abi::Utf16String, length: usize)
        -> Vec<Option<Vec<u16>>> {
        if length == 0 { Vec::new() }
        else { std::slice::from_raw_parts(values, length).iter().map(|v| units(v)).collect() }
    }
    Ok(crate::native_content_runtime::ContentCursorQuery { uri: query.uri.as_ref().ok_or_else(|| ContentError::Original(
        native_throwable_sdk::null_pointer_message(Some(&"uri".to_utf16_vec()))))?.clone(),
        projection: query.has_projection.then(|| array(query.projection, query.projection_len)),
        selection: units(&query.selection),
        selection_args: query.has_selection_args.then(|| array(query.selection_args, query.selection_args_len)),
        sort_order: units(&query.sort_order) })
}
#[cfg(target_os = "android")]
unsafe fn cursor_result(result: Result<Option<Arc<dyn crate::native_database_cursor::contract::CrossProcessCursor>>,
    crate::native_database_cursor::contract::CursorFailure>, output: *mut c_void,
    receive: abi::CursorReceiver) -> native_database_cursor_abi::Failure {
    match result {
        Ok(None) => { receive(output, std::ptr::null()); native_database_cursor_abi::Failure::success() },
        Ok(Some(cursor)) => {
            receive(output, &crate::native_database_cursor::sdk_reference(cursor));
            native_database_cursor_abi::Failure::success()
        },
        Err(failure) => crate::native_database_cursor::sdk_failure(failure),
    }
}
#[cfg(target_os = "android")]
fn cursor_input_failure(error: ContentError) -> crate::native_database_cursor::contract::CursorFailure {
    crate::native_database_cursor::contract::CursorFailure::original(error.into_callback_failure())
}
// API: M:android.content.ContentResolver#query(android.net.Uri,String[],String,String[],String)
#[cfg(target_os = "android")]
unsafe extern "C" fn resolver_query_cursor(data: *const c_void, query: *const abi::CursorQuery,
    output: *mut c_void, receive: abi::CursorReceiver) -> native_database_cursor_abi::Failure {
    let resolver = &*data.cast::<NativeContentResolver>();
    cursor_result(read_cursor_query(&*query).map_err(cursor_input_failure)
        .and_then(|query| resolver.query_cursor(&query, resolver.context_user_id())), output, receive)
}
// The original same-platform lease projection remains distinct from ContentProviderClient.
// API: M:android.content.ContentProviderClient#query(android.net.Uri,String[],String,String[],String)
#[cfg(target_os = "android")]
unsafe extern "C" fn lease_query_cursor(data: *const c_void, query: *const abi::CursorQuery,
    output: *mut c_void, receive: abi::CursorReceiver) -> native_database_cursor_abi::Failure {
    let lease = &*data.cast::<ProviderLease>();
    cursor_result(read_cursor_query(&*query).map_err(cursor_input_failure)
        .and_then(|query| lease.endpoint().query_cursor(&lease.inner.attribution, &query)), output, receive)
}
// API: M:android.content.ContentResolver#acquireContentProviderClient(android.net.Uri)
#[cfg(target_os = "android")]
unsafe extern "C" fn retain_client(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<crate::native_content_runtime::cursor_query::ProviderClientRoot>());
}
// API: M:android.content.ContentResolver#acquireContentProviderClient(android.net.Uri)
#[cfg(target_os = "android")]
unsafe extern "C" fn release_client(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<crate::native_content_runtime::cursor_query::ProviderClientRoot>()));
}
// API: M:android.content.ContentProviderClient#release()
#[cfg(target_os = "android")]
unsafe extern "C" fn close_client(data: *const c_void, released: *mut bool,
    output: *mut c_void, error: abi::ErrorReceiver) {
    match (*data.cast::<crate::native_content_runtime::cursor_query::ProviderClientRoot>()).close() {
        Ok(value) => *released = value, Err(cause) => report_error(cause, output, error),
    }
}
// API: M:android.content.ContentProviderClient#call(String,String,String,android.os.Bundle)
#[cfg(target_os = "android")]
unsafe extern "C" fn client_call(data: *const c_void, _attribution: *const abi::Attribution,
    call: *const abi::Call, output: *mut c_void, result: abi::ResultReceiver,
    error: abi::ErrorReceiver) {
    let client = &*data.cast::<crate::native_content_runtime::cursor_query::ProviderClientRoot>();
    provider_call(Arc::as_ptr(&client.lease).cast(), &attribution_view(&client.attribution),
        call, output, result, error)
}
// API: M:android.content.ContentProviderClient#query(android.net.Uri,String[],android.os.Bundle,android.os.CancellationSignal)
#[cfg(target_os = "android")]
unsafe extern "C" fn client_query(data: *const c_void, _attribution: *const abi::Attribution,
    query: *const abi::Query, output: *mut c_void, result: abi::QueryResultReceiver,
    error: abi::ErrorReceiver) {
    let client = &*data.cast::<crate::native_content_runtime::cursor_query::ProviderClientRoot>();
    provider_query(Arc::as_ptr(&client.lease).cast(), &attribution_view(&client.attribution),
        query, output, result, error)
}
// API: M:android.content.ContentProviderClient#query(android.net.Uri,String[],String,String[],String)
#[cfg(target_os = "android")]
unsafe extern "C" fn client_query_cursor(data: *const c_void, query: *const abi::CursorQuery,
    output: *mut c_void, receive: abi::CursorReceiver) -> native_database_cursor_abi::Failure {
    // Retain the same enclosing client for this synchronous call and for its inner Cursor.
    Arc::increment_strong_count(data.cast::<crate::native_content_runtime::cursor_query::ProviderClientRoot>());
    let client = Arc::from_raw(data.cast::<crate::native_content_runtime::cursor_query::ProviderClientRoot>());
    cursor_result(read_cursor_query(&*query).map_err(cursor_input_failure)
        .and_then(|query| client.query(&query)), output, receive)
}
#[cfg(target_os = "android")]
unsafe fn type_result(result: Result<Option<Vec<u16>>, crate::native_database_cursor::contract::CursorFailure>,
    output: *mut c_void, receive: native_database_cursor_abi::TextReceiver) -> native_database_cursor_abi::Failure {
    match result {
        Ok(value) => {
            receive(output, value.as_ref().map_or(native_database_cursor_abi::Text {
                data: std::ptr::null(), length: 0 }, |units| native_database_cursor_abi::Text {
                data: units.as_ptr(), length: units.len() }));
            native_database_cursor_abi::Failure::success()
        },
        Err(error) => crate::native_database_cursor::sdk_failure(error),
    }
}
// API: M:android.content.ContentProviderClient#getType(android.net.Uri)
#[cfg(target_os = "android")]
unsafe extern "C" fn client_type(data: *const c_void, uri: *const native_uri_abi::UriReference, output: *mut c_void,
    receive: native_database_cursor_abi::TextReceiver) -> native_database_cursor_abi::Failure {
    let client = &*data.cast::<crate::native_content_runtime::cursor_query::ProviderClientRoot>();
    type_result(read_cursor_uri(uri).map_err(cursor_input_failure)
        .and_then(|uri| client.get_type(&uri)), output, receive)
}
// API: M:android.content.ContentProviderClient#getType(android.net.Uri)
#[cfg(target_os = "android")]
unsafe extern "C" fn lease_type(data: *const c_void, uri: *const native_uri_abi::UriReference, output: *mut c_void,
    receive: native_database_cursor_abi::TextReceiver) -> native_database_cursor_abi::Failure {
    let lease = &*data.cast::<ProviderLease>();
    type_result(read_cursor_uri(uri).map_err(cursor_input_failure)
        .and_then(|uri| lease.endpoint().get_type_utf16(&lease.inner.attribution, &uri)),
        output, receive)
}

#[cfg(target_os = "android")]
unsafe fn read_delete(request: &abi::Delete)
    -> Result<(native_uri_abi::UriReference, Option<Vec<u16>>, Option<Vec<Option<Vec<u16>>>>), ContentError> {
    unsafe fn units(text: &abi::Utf16String) -> Option<Vec<u16>> {
        if text.is_null { None } else if text.len == 0 { Some(Vec::new()) }
        else { Some(std::slice::from_raw_parts(text.data, text.len).to_vec()) }
    }
    let arguments = if request.has_selection_args {
        Some(if request.selection_args_len == 0 { Vec::new() } else {
            std::slice::from_raw_parts(request.selection_args, request.selection_args_len)
                .iter().map(|value| units(value)).collect()
        })
    } else { None };
    Ok((read_cursor_uri(request.uri)?, units(&request.selection), arguments))
}
#[cfg(target_os = "android")]
unsafe fn insert_result(result: Result<Option<native_uri_abi::UriReference>, crate::native_database_cursor::contract::CursorFailure>,
    output: *mut c_void, receive: abi::UriReceiver) -> native_database_cursor_abi::Failure {
    match result {
        Ok(value) => {
            receive(output, value.as_ref().map_or(std::ptr::null(), |value| value));
            native_database_cursor_abi::Failure::success()
        }, Err(error) => crate::native_database_cursor::sdk_failure(error),
    }
}
// API: M:android.content.ContentProviderClient#insert(android.net.Uri,android.content.ContentValues)
#[cfg(target_os = "android")]
unsafe extern "C" fn client_insert(data: *const c_void, uri: *const native_uri_abi::UriReference,
    values: *const native_content_values_abi::Reference, output: *mut c_void,
    receive: abi::UriReceiver) -> native_database_cursor_abi::Failure {
    let client = &*data.cast::<crate::native_content_runtime::cursor_query::ProviderClientRoot>();
    let values = values.as_ref().map(|values| crate::native_content_values::ContentValues::from_reference(values));
    insert_result(read_cursor_uri(uri).map_err(cursor_input_failure)
        .and_then(|uri| client.insert(&uri, values)), output, receive)
}
// API: M:android.content.ContentProviderClient#insert(android.net.Uri,android.content.ContentValues)
#[cfg(target_os = "android")]
unsafe extern "C" fn lease_insert(data: *const c_void, uri: *const native_uri_abi::UriReference,
    values: *const native_content_values_abi::Reference, output: *mut c_void,
    receive: abi::UriReceiver) -> native_database_cursor_abi::Failure {
    let lease = &*data.cast::<ProviderLease>();
    let values = values.as_ref().map(|values| crate::native_content_values::ContentValues::from_reference(values));
    insert_result(read_cursor_uri(uri).map_err(cursor_input_failure)
        .and_then(|uri| lease.endpoint().insert_values(&lease.inner.attribution, &uri, values)), output, receive)
}
#[cfg(target_os = "android")]
unsafe fn delete_result(result: Result<i32, crate::native_database_cursor::contract::CursorFailure>,
    output: *mut i32) -> native_database_cursor_abi::Failure {
    match result { Ok(value) => { *output = value; native_database_cursor_abi::Failure::success() },
        Err(error) => crate::native_database_cursor::sdk_failure(error) }
}
// API: M:android.content.ContentProviderClient#delete(android.net.Uri,String,String[])
#[cfg(target_os = "android")]
unsafe extern "C" fn client_delete(data: *const c_void, request: *const abi::Delete,
    output: *mut i32) -> native_database_cursor_abi::Failure {
    let client = &*data.cast::<crate::native_content_runtime::cursor_query::ProviderClientRoot>();
    delete_result(read_delete(&*request).map_err(cursor_input_failure)
        .and_then(|(uri, selection, arguments)| client.delete(&uri, selection.as_deref(), arguments.as_deref())), output)
}
// API: M:android.content.ContentProviderClient#delete(android.net.Uri,String,String[])
#[cfg(target_os = "android")]
unsafe extern "C" fn lease_delete(data: *const c_void, request: *const abi::Delete,
    output: *mut i32) -> native_database_cursor_abi::Failure {
    let lease = &*data.cast::<ProviderLease>();
    delete_result(read_delete(&*request).map_err(cursor_input_failure)
        .and_then(|(uri, selection, arguments)| lease.endpoint().delete_selection(
            &lease.inner.attribution, &uri, selection.as_deref(), arguments.as_deref())), output)
}

unsafe extern "C" fn retain_provider(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<ProviderLease>());
}
unsafe extern "C" fn release_provider(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<ProviderLease>()));
}

// API: M:android.content.ContentProviderClient#release()
unsafe extern "C" fn close_provider(data: *const c_void, released: *mut bool,
    output: *mut c_void, error: abi::ErrorReceiver) {
    match (*data.cast::<ProviderLease>()).release() {
        Ok(value) => *released = value,
        Err(cause) => report_error(cause, output, error),
    }
}

unsafe extern "C" fn retain_resolver(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<NativeContentResolver>());
}
unsafe extern "C" fn release_resolver(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<NativeContentResolver>()));
}
unsafe extern "C" fn resolver_call(data: *const c_void, user_id: i32, call: *const abi::Call,
    output: *mut c_void, result: abi::ResultReceiver, error: abi::ErrorReceiver) {
    let call = &*call;
    let request = ContentCall {
        authority: text(call.authority).to_owned(), method: text(call.method).to_owned(),
        argument: call.has_argument.then(|| text(call.argument).to_owned()),
        extras: call.has_extras.then(|| read_values(call.extras, call.extras_len)),
    };
    match (*data.cast::<NativeContentResolver>()).call(user_id, &request) {
        Ok(None) => result(output, std::ptr::null()),
        Ok(Some(value)) => {
            let (values, _value_strings) = values_view(value.values.as_ref());
            result(output, &abi::CallResult { values: values.as_ptr(), values_len: values.len(),
                has_values: value.values.is_some(), generation: value.generation });
        }
        Err(cause) => report_error(cause, output, error),
    }
}

/// Original URI call overload, with stable acquisition and Remote-only null result.
/// # Safety
/// Resolver, original Uri and borrowed request/result callbacks remain live through return.
// API: M:android.content.ContentResolver#call(android.net.Uri,String,String,android.os.Bundle)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_content_resolver_sdk_call_uri(data: *const c_void,
    uri: *const native_uri_abi::UriReference, call: *const abi::Call,
    output: *mut c_void, receive: abi::ResultReceiver, error: abi::ErrorReceiver) {
    let resolver = &*data.cast::<NativeContentResolver>();
    let result = (|| {
        let uri = &*uri;
        let actual = crate::native_uri::retain_reference(uri);
        let authority = actual.authority().map_err(ContentError::Original)?
            .ok_or_else(|| ContentError::Original(native_throwable_sdk::null_pointer_message(
                Some(&"authority".to_utf16_vec()))))?;
        let authority = String::from_utf16(&authority).map_err(|_| ContentError::Operation(
            "ContentResolver.call authority UTF-16 carrier is not paired".into()))?;
        let lease = resolver.acquire_cursor_provider(uri, resolver.context_user_id(), ProviderReference::Stable)?
            .ok_or_else(|| ContentError::Original(native_throwable_sdk::illegal_argument_message(Some(&
                format!("Unknown authority {authority}").to_utf16_vec()))))?;
        let call = &*call;
        let request = ContentCall { authority, method: text(call.method).to_owned(),
            argument: call.has_argument.then(|| text(call.argument).to_owned()),
            extras: call.has_extras.then(|| read_values(call.extras, call.extras_len)) };
        let result = lease.endpoint().call(&resolver.inner.attribution, &request);
        let result = match result { Err(error) if error.is_provider_remote_exception() => Ok(None), result => result };
        // The original finally release overrides a body failure, preserving committed counts.
        lease.release()?;
        result
    })();
    match result {
        Ok(None) => receive(output, std::ptr::null()),
        Ok(Some(value)) => {
            let (values, _strings) = values_view(value.values.as_ref());
            receive(output, &abi::CallResult { values: values.as_ptr(), values_len: values.len(),
                has_values: value.values.is_some(), generation: value.generation });
        },
        Err(cause) => report_error(cause, output, error),
    }
}

/// Original SQL delete overload; original Uri, arguments and provider finally are retained.
/// # Safety
/// Resolver/request/output are borrowed live and the returned failure is owned by caller.
// API: M:android.content.ContentResolver#delete(android.net.Uri,String,String[])
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_content_resolver_sdk_delete(data: *const c_void,
    request: *const abi::Delete, output: *mut i32) -> native_database_cursor_abi::Failure {
    let resolver = &*data.cast::<NativeContentResolver>();
    let result = (|| {
        let (uri, selection, arguments) = read_delete(&*request).map_err(cursor_input_failure)?;
        let lease = resolver.acquire_cursor_provider(&uri, resolver.context_user_id(), ProviderReference::Stable)
            .map_err(cursor_input_failure)?.ok_or_else(|| {
                let spelling = crate::native_uri::retain_reference(&uri).spelling();
                let mut message: Vec<u16> = "Unknown URL ".to_utf16_vec();
                message.extend(spelling);
                crate::native_database_cursor::contract::CursorFailure::original(
                    native_throwable_sdk::illegal_argument_message(Some(&message)))
            })?;
        let _start = native_handler_runtime::uptime_millis();
        let result = lease.endpoint().delete_selection(&resolver.inner.attribution, &uri,
            selection.as_deref(), arguments.as_deref());
        let result = match result { Err(error) if error.is_remote() => Ok(-1), result => result };
        // ENABLE_CONTENT_SAMPLE is the existing false constant, as in query.
        lease.release().map_err(cursor_input_failure)?;
        result
    })();
    delete_result(result, output)
}

unsafe extern "C" fn provider_call(data: *const c_void, attribution: *const abi::Attribution,
    call: *const abi::Call, output: *mut c_void, result: abi::ResultReceiver,
    error: abi::ErrorReceiver) {
    let call = &*call;
    let request = ContentCall { authority: text(call.authority).to_owned(),
        method: text(call.method).to_owned(),
        argument: call.has_argument.then(|| text(call.argument).to_owned()),
        extras: call.has_extras.then(|| read_values(call.extras, call.extras_len)) };
    match (*data.cast::<ProviderLease>()).endpoint().call(&read_attribution(&*attribution), &request) {
        Ok(None) => result(output, std::ptr::null()),
        Ok(Some(value)) => {
            let (values, _strings) = values_view(value.values.as_ref());
            result(output, &abi::CallResult { values: values.as_ptr(), values_len: values.len(),
                has_values: value.values.is_some(), generation: value.generation });
        }
        Err(cause) => report_error(cause, output, error),
    }
}

unsafe extern "C" fn provider_query(data: *const c_void, attribution: *const abi::Attribution,
    query: *const abi::Query, output: *mut c_void, result: abi::QueryResultReceiver,
    error: abi::ErrorReceiver) {
    let query = &*query;
    let uri = match ContentUri::parse(text(query.uri).to_owned()) {
        Ok(uri) => uri,
        Err(cause) => return report_error(cause, output, error),
    };
    let projections = if query.projection_len == 0 { &[] } else {
        std::slice::from_raw_parts(query.projection, query.projection_len)
    };
    let request = ContentQuery { uri,
        projection: query.has_projection.then(|| projections.iter()
            .map(|value| text(*value).to_owned()).collect()),
        arguments: query.has_arguments.then(|| read_values(query.arguments, query.arguments_len)) };
    match (*data.cast::<ProviderLease>()).endpoint().query(&read_attribution(&*attribution), &request) {
        Ok(None) => result(output, std::ptr::null()),
        Ok(Some(value)) => {
            let columns: Vec<_> = value.columns.iter().map(|v| bytes(v.as_bytes())).collect();
            let mut strings = Vec::with_capacity(value.rows.len());
            let mut rows = Vec::with_capacity(value.rows.len());
            for row in &value.rows {
                let (views, backing) = row_values_view(row);
                strings.push(backing);
                rows.push(views);
            }
            let row_views: Vec<_> = rows.iter().map(|row| abi::QueryRow {
                values: row.as_ptr(), values_len: row.len() }).collect();
            result(output, &abi::QueryResult { columns: columns.as_ptr(),
                columns_len: columns.len(), rows: row_views.as_ptr(), rows_len: row_views.len(),
                generation: value.generation });
        }
        Err(cause) => report_error(cause, output, error),
    }
}

fn bytes(value: &[u8]) -> abi::Bytes { abi::Bytes { data: value.as_ptr(), len: value.len() } }
unsafe fn read_bytes<'a>(value: abi::Bytes) -> &'a [u8] {
    if value.len == 0 { &[] } else { std::slice::from_raw_parts(value.data, value.len) }
}
unsafe fn text<'a>(value: abi::Bytes) -> &'a str { std::str::from_utf8_unchecked(read_bytes(value)) }
fn values_view(values: Option<&ContentArguments>) -> (Vec<abi::NamedValue>, Vec<Vec<abi::Utf16String>>) {
    // The backing element views outlive the synchronous callback; code units borrow the input.
    let strings: Vec<Vec<abi::Utf16String>> = values.into_iter().flat_map(|values| values.0.values())
        .map(|value| match value {
            ContentValue::StringArray(entries) => entries.iter().map(|entry| {
                let units = entry.as_deref().unwrap_or_default();
                abi::Utf16String { data: units.as_ptr(), len: units.len(), is_null: entry.is_none() }
            }).collect(),
            _ => Vec::new(),
        }).collect();
    let entries = values.into_iter().flat_map(|values| values.0.iter()).zip(&strings).map(|((name, value), strings)| {
        let mut view = abi::Value { kind: 0, bytes: bytes(&[]), integer: 0, float: 0.0, boolean: false,
            strings: std::ptr::null(), strings_len: 0, memory_int_array: std::ptr::null_mut(),
            parcelable_list: std::ptr::null(), remote_callback: std::ptr::null_mut(), binder: std::ptr::null_mut(), binder_logical: std::ptr::null(), binder_declaration: std::ptr::null(), integers: std::ptr::null(), integers_len: 0, parcelable: std::ptr::null() };
        match value {
            ContentValue::Null => {},
            ContentValue::String(value) => { view.kind = 1; view.bytes = bytes(value.as_bytes()); },
            ContentValue::Integer(value) => { view.kind = 2; view.integer = *value; },
            ContentValue::Float(value) => { view.kind = 3; view.float = *value; },
            ContentValue::Boolean(value) => { view.kind = 4; view.boolean = *value; },
            ContentValue::Blob(value) => { view.kind = 5; view.bytes = bytes(value); },
            ContentValue::IntArray(values) => { view.kind = 11; view.integers = values.as_ptr(); view.integers_len = values.len(); },
            ContentValue::StringArray(_) => {
                view.kind = 6; view.strings = strings.as_ptr(); view.strings_len = strings.len();
            },
            ContentValue::MemoryIntArray(array) => {
                view.kind = 7; view.memory_int_array = array.borrowed_handle().as_ptr();
            },
            ContentValue::ParcelableList(list) => { view.kind = 8; view.parcelable_list = list.as_raw(); },
            ContentValue::Parcelable(value) => {
                view.kind = 12;
                view.parcelable = value.as_reference();
            },
            #[cfg(target_os = "android")]
            ContentValue::RemoteCallback(callback) => {
                view.kind = 9;
                view.remote_callback = binder::unstable_api::AsNative::as_native_mut(&mut callback.clone()).cast();
            },
            #[cfg(target_os = "android")]
            ContentValue::Binder(value)=>{
                view.kind=10;view.binder=value.native_binder().map_or(std::ptr::null_mut(),|v|unsafe{v.as_raw().cast()});
                view.binder_logical=value.logical_reference().map_or(std::ptr::null(),|v|v);
                view.binder_declaration=value.local_declaration().map_or(std::ptr::null(),|value|value);
            },
        }
        abi::NamedValue { name: bytes(name.as_bytes()), value: view }
    }).collect();
    (entries, strings)
}

fn row_values_view(row: &[ContentValue]) -> (Vec<abi::Value>, Vec<Vec<abi::Utf16String>>) {
    let strings: Vec<Vec<abi::Utf16String>> = row.iter().map(|value| match value {
        ContentValue::StringArray(entries) => entries.iter().map(|entry| {
            let units = entry.as_deref().unwrap_or_default();
            abi::Utf16String { data: units.as_ptr(), len: units.len(), is_null: entry.is_none() }
        }).collect(),
        _ => Vec::new(),
    }).collect();
    let views = row.iter().zip(&strings).map(|(value, strings)| {
        let mut view = abi::Value { kind: 0, bytes: bytes(&[]), integer: 0,
            float: 0.0, boolean: false, strings: std::ptr::null(), strings_len: 0,
            memory_int_array: std::ptr::null_mut(), parcelable_list: std::ptr::null(),
            remote_callback: std::ptr::null_mut(), binder: std::ptr::null_mut(), binder_logical: std::ptr::null(), binder_declaration: std::ptr::null(), integers: std::ptr::null(), integers_len: 0, parcelable: std::ptr::null() };
        match value {
            ContentValue::Null => {},
            ContentValue::String(value) => { view.kind = 1; view.bytes = bytes(value.as_bytes()); },
            ContentValue::Integer(value) => { view.kind = 2; view.integer = *value; },
            ContentValue::Float(value) => { view.kind = 3; view.float = *value; },
            ContentValue::Boolean(value) => { view.kind = 4; view.boolean = *value; },
            ContentValue::Blob(value) => { view.kind = 5; view.bytes = bytes(value); },
            ContentValue::IntArray(values) => { view.kind = 11; view.integers = values.as_ptr(); view.integers_len = values.len(); },
            ContentValue::StringArray(_) => {
                view.kind = 6; view.strings = strings.as_ptr(); view.strings_len = strings.len();
            },
            ContentValue::MemoryIntArray(array) => {
                view.kind = 7; view.memory_int_array = array.borrowed_handle().as_ptr();
            },
            ContentValue::ParcelableList(list) => { view.kind = 8; view.parcelable_list = list.as_raw(); },
            ContentValue::Parcelable(value) => {
                view.kind = 12;
                view.parcelable = value.as_reference();
            },
            #[cfg(target_os = "android")]
            ContentValue::RemoteCallback(callback) => {
                view.kind = 9;
                view.remote_callback = binder::unstable_api::AsNative::as_native_mut(&mut callback.clone()).cast();
            },
            #[cfg(target_os = "android")]
            ContentValue::Binder(value)=>{
                view.kind=10;view.binder=value.native_binder().map_or(std::ptr::null_mut(),|v|unsafe{v.as_raw().cast()});
                view.binder_logical=value.logical_reference().map_or(std::ptr::null(),|v|v);
                view.binder_declaration=value.local_declaration().map_or(std::ptr::null(),|value|value);
            },
        }
        view
    }).collect();
    (views, strings)
}
unsafe fn read_values(data: *const abi::NamedValue, len: usize) -> ContentArguments {
    let entries = if len == 0 { &[] } else { std::slice::from_raw_parts(data, len) };
    ContentArguments(entries.iter().map(|entry| {
        (text(entry.name).to_owned(), read_value(&entry.value))
    }).collect())
}
unsafe fn read_value(value: &abi::Value) -> ContentValue {
        match value.kind {
            0 => ContentValue::Null,
            1 => ContentValue::String(text(value.bytes).to_owned()),
            2 => ContentValue::Integer(value.integer),
            3 => ContentValue::Float(value.float),
            4 => ContentValue::Boolean(value.boolean),
            5 => ContentValue::Blob(read_bytes(value.bytes).to_vec()),
            11 => ContentValue::IntArray(if value.integers_len == 0 { Vec::new() } else {
                std::slice::from_raw_parts(value.integers, value.integers_len).to_vec()
            }),
            6 => {
                let strings = if value.strings_len == 0 { &[] } else {
                    std::slice::from_raw_parts(value.strings, value.strings_len)
                };
                ContentValue::StringArray(strings.iter().map(|entry| {
                    if entry.is_null { None } else if entry.len == 0 { Some(Vec::new()) }
                    else { Some(std::slice::from_raw_parts(entry.data, entry.len).to_vec()) }
                }).collect())
            },
            7 => ContentValue::MemoryIntArray(crate::native_content_runtime::MemoryIntArray::from_borrowed_handle(
                std::ptr::NonNull::new(value.memory_int_array)
                    .expect("non-null Content MemoryIntArray owner handle"))),
            8 => ContentValue::ParcelableList(native_bundle_object_client::ParcelableList::from_borrowed(
                value.parcelable_list)),
            12 => ContentValue::Parcelable(native_bundle_object_client::Parcelable::retain(
                value.parcelable.as_ref().expect("original Parcelable owner capability"))),
            #[cfg(target_os = "android")]
            9 => {
                extern "C" { fn AIBinder_incStrong(binder: *mut binder::unstable_api::AIBinder); }
                let raw = value.remote_callback.cast();
                AIBinder_incStrong(raw);
                ContentValue::RemoteCallback(binder::unstable_api::new_spibinder(raw)
                    .expect("same original non-null RemoteCallback Binder"))
            },

            #[cfg(target_os = "android")]
            10=>{
                if let Some(logical)=value.binder_logical.as_ref(){
                    ContentValue::Binder(native_content_types::BinderObject::from_logical_parts(
                        logical.clone(),value.binder_declaration.as_ref().cloned()))
                }else{
                extern "C"{fn AIBinder_incStrong(binder:*mut binder::unstable_api::AIBinder);}
                let raw=value.binder.cast();AIBinder_incStrong(raw);
                let binder=binder::unstable_api::new_spibinder(raw).expect("same non-null Bundle IBinder");
                ContentValue::Binder(native_content_types::BinderObject::from_owned_parts(binder,value.binder_declaration.as_ref().cloned()))
                }
            },
            _ => unreachable!("ContentResolver C ABI value tag"),
        }
}
unsafe extern "C" fn receive_result(output: *mut c_void, value: *const abi::CallResult) {
    let value = value.as_ref().map(|value| ContentCallResult {
        values: value.has_values.then(|| read_values(value.values, value.values_len)),
        generation: value.generation,
    });
    *output.cast::<Option<Result<Option<ContentCallResult>, ContentError>>>() = Some(Ok(value));
}
unsafe extern "C" fn receive_query_result(output: *mut c_void, value: *const abi::QueryResult) {
    let value = value.as_ref().map(|value| {
        let columns = if value.columns_len == 0 { &[] } else {
            std::slice::from_raw_parts(value.columns, value.columns_len)
        };
        let rows = if value.rows_len == 0 { &[] } else {
            std::slice::from_raw_parts(value.rows, value.rows_len)
        };
        ContentQueryResult { columns: columns.iter().map(|value| text(*value).to_owned()).collect(),
            rows: rows.iter().map(|row| {
                let values = if row.values_len == 0 { &[] } else {
                    std::slice::from_raw_parts(row.values, row.values_len)
                };
                values.iter().map(|value| read_value(value)).collect()
            }).collect(), generation: value.generation }
    });
    *output.cast::<Option<Result<Option<ContentQueryResult>, ContentError>>>() = Some(Ok(value));
}
unsafe extern "C" fn receive_query_error(output: *mut c_void, error: *const abi::Error) {
    let mut slot: Option<Result<Option<ContentCallResult>, ContentError>> = None;
    receive_error((&mut slot as *mut Option<Result<Option<ContentCallResult>, ContentError>>).cast(), error);
    let failure = slot.expect("provider query failure callback")
        .expect_err("provider query error callback cannot succeed");
    *output.cast::<Option<Result<Option<ContentQueryResult>, ContentError>>>() = Some(Err(failure));
}

unsafe fn report_error(cause: ContentError, output: *mut c_void, receive: abi::ErrorReceiver) {
    let mut view = abi::Error { kind: 0, detail: bytes(&[]), user_id: 0,
        database_class: 0, has_database_message: false,
        failure: std::ptr::null_mut(), exception: 0, transaction: 0, service_specific: 0,
        request_size: 0, has_request_size: false, object: std::ptr::null_mut(),
        readout: std::ptr::null(), retain: None, release: None };
    let detail;
    match cause {
        ContentError::InvalidUri(value) => { view.kind = abi::INVALID_URI; detail = value; },
        ContentError::InvalidAttribution => { view.kind = abi::INVALID_ATTRIBUTION; detail = String::new(); },
        ContentError::InvalidUser(user) => { view.kind = abi::INVALID_USER; view.user_id = user; detail = String::new(); },
        ContentError::ProviderNotFound { authority, user_id } => {
            view.kind = abi::PROVIDER_NOT_FOUND; view.user_id = user_id; detail = authority;
        }
        ContentError::ProviderNotReady { authority, user_id } => {
            view.kind = abi::PROVIDER_NOT_READY; view.user_id = user_id; detail = authority;
        }
        ContentError::ProviderDead => { view.kind = abi::PROVIDER_DEAD; detail = String::new(); },
        ContentError::NullPointer(value) => { view.kind = abi::NULL_POINTER; detail = value; },
        ContentError::PermissionDenied(value) => { view.kind = abi::PERMISSION_DENIED; detail = value; },
        ContentError::Operation(value) => { view.kind = abi::OPERATION; detail = value; },
        ContentError::Database { class, message, original } => {
            view.kind = abi::DATABASE; view.database_class = class as i32;
            view.has_database_message = message.is_some();
            view.failure = original.into_owned_handle(); detail = message.unwrap_or_default();
        }
        ContentError::DatabaseTransport { class, status } => {
            view.kind = abi::DATABASE_TRANSPORT; view.database_class = class as i32;
            detail = status_fields(&status, &mut view);
        }
        ContentError::Original(failure) => {
            view.kind = abi::ORIGINAL; view.failure = failure.into_owned_handle(); detail = String::new();
        }
        ContentError::RemoteObserver(status) => {
            view.kind = abi::REMOTE_OBSERVER; detail = status_fields(&status, &mut view);
        }
        ContentError::NotificationStatus(status) => {
            view.kind = abi::NOTIFICATION_STATUS; detail = status_fields(&status, &mut view);
        }
        ContentError::RemoteProvider(status) => {
            view.kind = abi::REMOTE_PROVIDER; detail = status_fields(&status, &mut view);
        }
    }
    view.detail = bytes(detail.as_bytes());
    receive(output, &view);
}
fn status_fields(status: &binder::Status, view: &mut abi::Error) -> String {
    view.exception = status.exception_code() as i32;
    view.transaction = status.raw_transaction_error();
    view.service_specific = status.service_specific_error();
    view.request_size = status.transaction_request_size().unwrap_or(0);
    view.has_request_size = status.transaction_request_size().is_some();
    if let Some(original) = status.local_exception().cloned() {
        let (object, readout, retain, release) = original.into_raw_parts();
        view.object = object; view.readout = readout;
        view.retain = Some(retain); view.release = Some(release);
    }
    status.exception_message()
}
unsafe extern "C" fn receive_error(output: *mut c_void, value: *const abi::Error) {
    *output.cast::<Option<Result<Option<ContentCallResult>, ContentError>>>() =
        Some(Err(import_content_error(value)));
}

static ISSUER: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
