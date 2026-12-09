// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SDK lifetime projection of the original Context ContentResolver.
//! All resolver operations and provider state stay in the allocating Framework owner.
use native_content_resolver_abi as abi;
use native_content_error::ContentError;
use std::ffi::c_void;
#[cfg(target_os = "android")]
fn projected_call_value(value: Option<&native_content_types::ContentValue>)
    -> native_bundle_object_client::ProjectedCallValue {
    use native_content_types::ContentValue;
    let mut result = native_bundle_object_client::ProjectedCallValue { kind: 0, integer: 0, boolean: false };
    match value {
        None | Some(ContentValue::Null) => {},
        Some(ContentValue::String(_)) => result.kind = 1,
        Some(ContentValue::Integer(value)) => { result.kind = 2; result.integer = *value; },
        Some(ContentValue::Float(_)) => result.kind = 3,
        Some(ContentValue::Boolean(value)) => { result.kind = 4; result.boolean = *value; },
        Some(ContentValue::Blob(_)) => result.kind = 5,
        Some(ContentValue::StringArray(_)) => result.kind = 6,
        Some(ContentValue::MemoryIntArray(_)) => result.kind = 7,
        Some(ContentValue::ParcelableList(_)) => result.kind = 8,
        Some(ContentValue::RemoteCallback(_)) => result.kind = 9,
        Some(ContentValue::Binder(_)) => result.kind = 10,
        Some(ContentValue::IntArray(_)) => result.kind = 11,
        Some(ContentValue::Parcelable(_)) => result.kind = 12,
    }
    result
}
/// Original boxed getBoolean of the same already-projected call Bundle; wrong types warn.
#[cfg(target_os = "android")]
pub fn bundle_boolean(bundle: &native_content_types::ContentArguments, name: &str, default: bool)
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    native_bundle_object_client::projected_call_get_boolean(name,
        projected_call_value(bundle.0.get(name)), default)
}
/// Original boxed getLong, not an APP numeric coercion or silent wrong-type default.
#[cfg(target_os = "android")]
pub fn bundle_long(bundle: &native_content_types::ContentArguments, name: &str, default: i64)
    -> Result<i64, native_handler_runtime::CallbackFailure> {
    native_bundle_object_client::projected_call_get_long(name,
        projected_call_value(bundle.0.get(name)), default)
}
/// Original getParcelableArrayList, not a wrong-type-to-null shortcut in the APP.
#[cfg(target_os = "android")]
pub fn bundle_parcelable_array_list(bundle: &native_content_types::ContentArguments, name: &str)
    -> Result<Option<native_bundle_object_client::ParcelableList>, native_handler_runtime::CallbackFailure> {
    let value = bundle.0.get(name);
    let list = match value { Some(native_content_types::ContentValue::ParcelableList(list)) => Some(list), _ => None };
    native_bundle_object_client::projected_call_get_parcelable_list(name, projected_call_value(value), list)
}
/// Original Bundle.getBinder, including the original wrong-type warning/null.
/// Local subclass metadata remains attached to the same original Binder value.
#[cfg(target_os = "android")]
pub fn bundle_binder(bundle:&native_content_types::ContentArguments,name:&str)
    ->Result<Option<native_content_types::BinderObject>,native_handler_runtime::CallbackFailure>{
    let value=bundle.0.get(name);
    if !native_bundle_object_client::projected_call_is_binder(name,projected_call_value(value).kind)?{return Ok(None);}
    Ok(match value{Some(native_content_types::ContentValue::Binder(value))=>Some(value.clone()),_=>None})
}
/// Original BaseBundle.getIntArray, retaining its null/wrong-type warning behavior.
#[cfg(target_os = "android")]
pub fn bundle_int_array(bundle: &native_content_types::ContentArguments, name: &str)
    -> Result<Option<Vec<i32>>, native_handler_runtime::CallbackFailure> {
    let value = bundle.0.get(name);
    if !native_bundle_object_client::projected_call_is_int_array(name, projected_call_value(value).kind)? {
        return Ok(None);
    }
    Ok(match value { Some(native_content_types::ContentValue::IntArray(values)) => Some(values.clone()), _ => None })
}
/// Direct getContentService().getIsSyncable used by Contacts' own Remote-only catch.
/// This is deliberately not the public static wrapper's rethrowFromSystemServer boundary.
#[cfg(target_os = "android")]
pub fn get_is_syncable(account: &native_account_sdk::Account, authority: &[u16])
    -> Result<i32, native_handler_runtime::CallbackFailure> {
    use native_content_aidl::aidl::android::content::nativecontent::{
        INativeContentService::INativeContentService, NativeSyncAccount::NativeSyncAccount,
        NativeContentStringUtf16::NativeContentStringUtf16};
    extern "C" { fn native_content_resolver_get_service(failure: *mut *mut c_void)
        -> *mut binder::unstable_api::AIBinder; }
    let mut failure = std::ptr::null_mut();
    let raw = unsafe { native_content_resolver_get_service(&mut failure) };
    if !failure.is_null() { return Err(unsafe {
        native_handler_runtime::CallbackFailure::from_owned_handle(failure) }); }
    let binder = unsafe { binder::unstable_api::new_spibinder(raw) }
        .expect("original cached ContentService retained Binder");
    let service = binder.into_interface::<dyn INativeContentService>().map_err(|status|
        native_binder_failure_sdk::status_to_callback_failure(status.into()))?;
    // Preserve the public Account Parcelable, not a name/type reconstruction that drops
    // accessId. This local field decode is not CREATOR and never notifies account access.
    let mut parcel = binder::binder_impl::Parcel::new();
    account.write_to_parcel(&mut parcel.borrowed(), 0)?;
    unsafe { parcel.borrowed_ref().set_data_position(0) }.map_err(|status|
        native_binder_failure_sdk::status_to_callback_failure(status.into()))?;
    fn read_string(parcel: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        use binder::unstable_api::AsNative;
        extern "C" { fn native_framework_parcel_read_string16(parcel: *const c_void, context: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)); }
        // API: M:android.os.Parcel#readString()
        unsafe extern "C" fn receive(context: *mut c_void, units: *const u16, length: usize) {
            let result = &mut *context.cast::<Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure>>();
            if units.is_null() { *result = Ok(None); return; }
            let mut value = Vec::new();
            *result = if value.try_reserve_exact(length).is_err() {
                Err(native_throwable_sdk::out_of_memory_failure())
            } else {
                if length != 0 { value.extend_from_slice(std::slice::from_raw_parts(units, length)); }
                Ok(Some(value))
            };
        }
        let mut output = Ok(None);
        unsafe { native_framework_parcel_read_string16(parcel.as_native().cast(),
            (&mut output as *mut Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure>).cast(), receive); }
        output
    }
    let account = NativeSyncAccount { name: NativeContentStringUtf16 { codeUnits: read_string(parcel.borrowed_ref())? },
        accountType: NativeContentStringUtf16 { codeUnits: read_string(parcel.borrowed_ref())? },
        accessId: read_string(parcel.borrowed_ref())?.map(|value| NativeContentStringUtf16 { codeUnits: Some(value) }) };
    let authority = NativeContentStringUtf16 { codeUnits: Some(authority.to_vec()) };
    service.r#getIsSyncableAsUser(Some(&account), Some(&authority), native_process_uid::my_uid() / 100_000)
        .map_err(native_binder_failure_sdk::status_to_callback_failure)
}

/// Original static one-shot ContentResolver.requestSync.
#[cfg(target_os = "android")]
pub fn request_sync(account: Option<&native_account_sdk::Account>, authority: Option<&str>,
    extras: Option<&native_bundle_object_client::Bundle>)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    extern "C" {
        fn native_content_resolver_sdk_request_sync(account: *const c_void,
            authority: *const u8, authority_len: usize, extras: *const c_void) -> *mut c_void;
    }
    let failure = unsafe { native_content_resolver_sdk_request_sync(
        account.map_or(std::ptr::null(), native_account_sdk::Account::as_raw),
        authority.map_or(std::ptr::null(), str::as_ptr), authority.map_or(0, str::len),
        extras.map_or(std::ptr::null(), native_bundle_object_client::Bundle::as_owner_reference)) };
    if failure.is_null() { Ok(()) } else {
        Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
    }
}

/// One owned opaque reference to the original Context resolver.
pub struct ContentResolverClient(abi::Resolver);
unsafe impl Send for ContentResolverClient {}
unsafe impl Sync for ContentResolverClient {}

impl Clone for ContentResolverClient {
    fn clone(&self) -> Self {
        unsafe { (self.0.retain)(self.0.data); }
        Self(self.0)
    }
}
impl Drop for ContentResolverClient {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data); } }
}
impl ContentResolverClient {
    /// Original notifyChange(uri,null,syncToNetwork), with real cached ContentService.
    #[cfg(target_os = "android")]
    pub fn notify_change(&self, uri: &native_uri_client::Uri, sync_to_network: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_content_resolver_sdk_notify_change(owner: *const c_void,
            uri: *const native_uri_abi::UriReference, sync_to_network: bool) -> *mut c_void; }
        let failure = unsafe { native_content_resolver_sdk_notify_change(self.0.data,
            uri.as_reference(), sync_to_network) };
        if failure.is_null() { Ok(()) } else { Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original URI call. Same original Parcelable lists/objects survive local dispatch.
    #[cfg(target_os = "android")]
    pub fn call(&self, uri: &native_uri_client::Uri, method: &str, argument: Option<&str>,
        extras: Option<&native_content_types::ContentArguments>)
        -> Result<Option<native_content_types::ContentCallResult>, ContentError> {
        use native_content_provider_image_abi::{BundleView, bytes};
        let extras = BundleView::new(extras);
        let (values, count, present) = extras.entries();
        let request = abi::Call { authority: bytes(&[]), method: bytes(method.as_bytes()),
            argument: bytes(argument.unwrap_or("").as_bytes()), has_argument: argument.is_some(),
            extras: values, extras_len: count, has_extras: present };
        // API: M:android.content.ContentResolver#call(android.net.Uri,String,String,android.os.Bundle)
        unsafe extern "C" fn receive(output: *mut c_void, value: *const abi::CallResult) {
            let result = value.as_ref().map(|value|
                native_content_provider_image_abi::arguments(value.values, value.values_len, value.has_values)
                    .map(|values| native_content_types::ContentCallResult { values, generation: value.generation })
                    .map_err(|message| ContentError::Operation(message.into()))).transpose();
            *output.cast::<Option<Result<Option<native_content_types::ContentCallResult>, ContentError>>>() = Some(result);
        }
        // API: M:android.content.ContentResolver#call(android.net.Uri,String,String,android.os.Bundle)
        unsafe extern "C" fn failure(output: *mut c_void, error: *const abi::Error) {
            *output.cast::<Option<Result<Option<native_content_types::ContentCallResult>, ContentError>>>() =
                Some(Err(native_content_error::import_content_error(&*error)));
        }
        extern "C" { fn native_content_resolver_sdk_call_uri(owner: *const c_void,
            uri: *const native_uri_abi::UriReference, call: *const abi::Call,
            output: *mut c_void, receive: abi::ResultReceiver, failure: abi::ErrorReceiver); }
        let mut result = None;
        unsafe { native_content_resolver_sdk_call_uri(self.0.data, uri.as_reference(), &request,
            (&mut result as *mut Option<Result<Option<native_content_types::ContentCallResult>, ContentError>>).cast(),
            receive, failure); }
        result.expect("original synchronous ContentResolver.call")
    }
    /// Original SQL delete, preserving null versus empty arguments and real affected rows.
    #[cfg(target_os = "android")]
    pub fn delete(&self, uri: &native_uri_client::Uri, selection: Option<&[u16]>,
        arguments: Option<&[Option<&[u16]>]>) -> Result<i32, native_database_cursor_client::CursorError> {
        extern "C" { fn native_content_resolver_sdk_delete(owner: *const c_void,
            request: *const abi::Delete, output: *mut i32) -> native_database_cursor_abi::Failure; }
        let arguments_view: Vec<_> = arguments.unwrap_or(&[]).iter().map(|value| utf16(*value)).collect();
        let request = abi::Delete { uri: uri.as_reference(), selection: utf16(selection),
            selection_args: arguments_view.as_ptr(), selection_args_len: arguments_view.len(),
            has_selection_args: arguments.is_some() };
        let mut result = 0;
        unsafe { native_database_cursor_client::CursorError::from_owned(
            native_content_resolver_sdk_delete(self.0.data, &request, &mut result))?; }
        Ok(result)
    }
    /// Takes the resolver reference transferred by the Context's original owner.
    /// # Safety
    /// The handle owns one live resolver reference with its matching owner callbacks.
    /// The owner image remains mapped until this reference and every clone are released.
    pub unsafe fn from_owned(resolver: abi::Resolver) -> Self { Self(resolver) }

    /// Borrows the opaque resolver view. A storing receiver retains it before return.
    pub fn as_c_reference(&self) -> abi::Resolver { self.0 }

    /// Original ContentResolver SQL query, including unstable-provider death recovery,
    /// forced execution and the stable-provider Cursor wrapper in the Framework owner.
    /// Nullable arrays/elements and returned null Cursor are preserved.
    #[cfg(target_os = "android")]
    pub fn query(&self, uri: &native_uri_client::Uri, projection: Option<&[Option<&[u16]>]>,
        selection: Option<&[u16]>, selection_args: Option<&[Option<&[u16]>]>,
        sort_order: Option<&[u16]>)
        -> Result<Option<native_database_cursor_client::Cursor>, native_database_cursor_client::CursorError> {
        query_call(uri, projection, selection, selection_args, sort_order,
            |query, output, receive| unsafe {
                (self.0.query_cursor)(self.0.data, query, output, receive)
            })
    }

    /// Acquires the actual stable provider for this URI in the same Context user. A successful
    /// AMS null is `None`; publication, permission and transport failures remain failures.
    #[cfg(target_os = "android")]
    pub fn acquire_content_provider_client(&self, uri: &native_uri_client::Uri)
        -> Result<Option<ContentProviderClient>, ContentError> {
        let mut result = None;
        // API: M:android.content.ContentResolver#acquireContentProviderClient(android.net.Uri)
        unsafe extern "C" fn receive(output: *mut c_void, provider: *const abi::Provider) {
            *output.cast::<Option<Result<Option<ContentProviderClient>, ContentError>>>() =
                Some(Ok(provider.as_ref().map(|provider| ContentProviderClient(*provider))));
        }
        // API: M:android.content.ContentResolver#acquireContentProviderClient(android.net.Uri)
        unsafe extern "C" fn failure(output: *mut c_void, error: *const abi::Error) {
            *output.cast::<Option<Result<Option<ContentProviderClient>, ContentError>>>() =
                Some(Err(native_content_error::import_content_error(&*error)));
        }
        unsafe { (self.0.acquire_provider_client)(self.0.data,
            uri.as_reference(),
            (&mut result as *mut Option<Result<Option<ContentProviderClient>, ContentError>>).cast(),
            receive, failure); }
        result.expect("ContentResolver synchronous provider acquisition completed")
    }
}

/// One original ContentProviderClient allocation. Copies retain that same lease; explicit
/// release closes it once, independently of the lifetime of these reference handles.
pub struct ContentProviderClient(abi::Provider);
unsafe impl Send for ContentProviderClient {}
unsafe impl Sync for ContentProviderClient {}
impl Clone for ContentProviderClient {
    fn clone(&self) -> Self {
        unsafe { (self.0.retain)(self.0.data); }
        Self(self.0)
    }
}
impl Drop for ContentProviderClient {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data); } }
}
impl ContentProviderClient {
    /// Original insert with a nullable same-object ContentValues and extras=null.
    /// A successful null URI is not a swallowed provider or transport failure.
    #[cfg(target_os = "android")]
    pub fn insert(&self, uri: &native_uri_client::Uri, values: Option<&native_content_values_client::ContentValues>)
        -> Result<Option<native_uri_client::Uri>, native_database_cursor_client::CursorError> {
        // API: M:android.content.ContentProviderClient#insert(android.net.Uri,android.content.ContentValues)
        unsafe extern "C" fn receive(output: *mut c_void, uri: *const native_uri_abi::UriReference) {
            *output.cast::<Option<Option<native_uri_client::Uri>>>() =
                Some(uri.as_ref().map(native_uri_client::Uri::from_reference));
        }
        let values = values.map(native_content_values_client::ContentValues::as_reference);
        let mut result: Option<Option<native_uri_client::Uri>> = None;
        let failure = unsafe { (self.0.insert)(self.0.data,
            uri.as_reference(),
            values.as_ref().map_or(std::ptr::null(), |value| value),
            (&mut result as *mut Option<Option<native_uri_client::Uri>>).cast(), receive) };
        unsafe { native_database_cursor_client::CursorError::from_owned(failure)?; }
        Ok(result.expect("original ContentProviderClient synchronous insert completion"))
    }
    /// Original delete SQL overload, including nullable array/null elements and
    /// a real zero affected-row result distinct from a thrown original exception.
    #[cfg(target_os = "android")]
    pub fn delete(&self, uri: &native_uri_client::Uri, selection: Option<&[u16]>,
        arguments: Option<&[Option<&[u16]>]>) -> Result<i32, native_database_cursor_client::CursorError> {
        let values: Vec<_> = arguments.unwrap_or(&[]).iter().map(|value| utf16(*value)).collect();
        let request = abi::Delete { uri: uri.as_reference(),
            selection: utf16(selection), selection_args: values.as_ptr(), selection_args_len: values.len(),
            has_selection_args: arguments.is_some() };
        let mut count = 0;
        let failure = unsafe { (self.0.delete)(self.0.data, &request, &mut count) };
        unsafe { native_database_cursor_client::CursorError::from_owned(failure)?; }
        Ok(count)
    }
    /// Original MIME query; a successful null is distinct from the same original
    /// Remote/SQLite/Throwable failure. The owner supplies this client's captured attribution.
    #[cfg(target_os = "android")]
    pub fn get_type(&self, uri: &native_uri_client::Uri)
        -> Result<Option<Vec<u16>>, native_database_cursor_client::CursorError> {
        // API: M:android.content.ContentProviderClient#getType(android.net.Uri)
        unsafe extern "C" fn receive(output: *mut c_void, text: native_database_cursor_abi::Text) {
            *output.cast::<Option<Option<Vec<u16>>>>() = Some(if text.data.is_null() { None } else {
                Some(std::slice::from_raw_parts(text.data, text.length).to_vec())
            });
        }
        let mut result: Option<Option<Vec<u16>>> = None;
        let failure = unsafe { (self.0.get_type)(self.0.data,
            uri.as_reference(),
            (&mut result as *mut Option<Option<Vec<u16>>>).cast(), receive) };
        unsafe { native_database_cursor_client::CursorError::from_owned(failure)?; }
        Ok(result.expect("original ContentProviderClient synchronous MIME completion"))
    }
    /// Original ContentProviderClient SQL query with its own captured attribution and
    /// null CancellationSignal. The returned inner Cursor retains this same client;
    /// explicit Cursor.close and client.release remain distinct operations.
    #[cfg(target_os = "android")]
    pub fn query(&self, uri: &native_uri_client::Uri, projection: Option<&[Option<&[u16]>]>,
        selection: Option<&[u16]>, selection_args: Option<&[Option<&[u16]>]>,
        sort_order: Option<&[u16]>)
        -> Result<Option<native_database_cursor_client::Cursor>, native_database_cursor_client::CursorError> {
        query_call(uri, projection, selection, selection_args, sort_order,
            |query, output, receive| unsafe {
                (self.0.query_cursor)(self.0.data, query, output, receive)
            })
    }
    /// Original ContentProviderClient.release, retaining an actual failure and partial state.
    pub fn release(&self) -> Result<bool, ContentError> {
        let mut result = false;
        let mut error = None;
        unsafe extern "C" fn failure(output: *mut c_void, error: *const abi::Error) {
            *output.cast::<Option<ContentError>>() =
                Some(native_content_error::import_content_error(&*error));
        }
        unsafe { (self.0.close)(self.0.data, &mut result,
            (&mut error as *mut Option<ContentError>).cast(), failure); }
        error.map_or(Ok(result), Err)
    }
}

#[cfg(target_os = "android")]
fn utf16(value: Option<&[u16]>) -> abi::Utf16String {
    let units = value.unwrap_or(&[]);
    abi::Utf16String { data: units.as_ptr(), len: units.len(), is_null: value.is_none() }
}

#[cfg(target_os = "android")]
fn query_call(uri: &native_uri_client::Uri, projection: Option<&[Option<&[u16]>]>, selection: Option<&[u16]>,
    selection_args: Option<&[Option<&[u16]>]>, sort_order: Option<&[u16]>,
    invoke: impl FnOnce(&abi::CursorQuery, *mut c_void, abi::CursorReceiver)
        -> native_database_cursor_abi::Failure)
    -> Result<Option<native_database_cursor_client::Cursor>, native_database_cursor_client::CursorError> {
    fn text(value: Option<&[u16]>) -> abi::Utf16String {
        let units = value.unwrap_or(&[]);
        abi::Utf16String { data: units.as_ptr(), len: units.len(), is_null: value.is_none() }
    }
    let columns: Vec<_> = projection.unwrap_or(&[]).iter().map(|value| text(*value)).collect();
    let arguments: Vec<_> = selection_args.unwrap_or(&[]).iter().map(|value| text(*value)).collect();
    let query = abi::CursorQuery { uri: uri.as_reference(),
        projection: columns.as_ptr(), projection_len: columns.len(), has_projection: projection.is_some(),
        selection: text(selection), selection_args: arguments.as_ptr(),
        selection_args_len: arguments.len(), has_selection_args: selection_args.is_some(),
        sort_order: text(sort_order) };
    // API: M:android.content.ContentResolver#query(android.net.Uri,String[],String,String[],String), M:android.content.ContentProviderClient#query(android.net.Uri,String[],String,String[],String)
    unsafe extern "C" fn receive(output: *mut c_void,
        cursor: *const native_database_cursor_abi::CursorReference) {
        *output.cast::<Option<Option<native_database_cursor_client::Cursor>>>() = Some(
            cursor.as_ref().map(|cursor| native_database_cursor_client::Cursor::from_owned(*cursor)));
    }
    let mut result: Option<Option<native_database_cursor_client::Cursor>> = None;
    let failure = invoke(&query, (&mut result as *mut Option<Option<native_database_cursor_client::Cursor>>).cast(), receive);
    unsafe { native_database_cursor_client::CursorError::from_owned(failure)?; }
    Ok(result.expect("original provider synchronous Cursor completion"))
}
