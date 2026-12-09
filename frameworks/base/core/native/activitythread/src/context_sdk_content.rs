// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Context SDK ContentObserver/ContentResolver projections; original transports remain Framework-owned.
#[path = "context_sdk_cursor.rs"]
mod cursor;
use super::{complete, parcel_value, text, Error};
use native_context_sdk_abi::{Complete, ObserverDispatch, ObserverRootFactory,
    Reference, ReferenceResult, StatusRef, Text};
use crate::native_content_runtime::{ContentError, NativeContentObserverTransport, NativeContentResolver};
use std::{ffi::c_void, sync::Arc};

/// Original Uri.encode(String), not a Context operation. The Uri owner retains the algorithm.
/// # Safety
/// Present input code units and the output Parcel/completion remain borrowed live until return.
// API: M:android.net.Uri#encode(String)
#[no_mangle]
pub unsafe extern "C" fn native_uri_sdk_encode(input: native_context_sdk_abi::Utf16,
    present: bool, parcel: *mut c_void, receive: Complete, out: *mut c_void) {
    let value = present.then(|| {
        let units = if input.len == 0 { &[] } else {
            std::slice::from_raw_parts(input.data, input.len)
        };
        crate::native_uri_encode::encode_utf16(units, false)
    });
    complete(parcel_value(parcel, &value), receive, out);
}

/// Original Uri.getPathSegments, retaining its exact immutable UTF-16 result.
/// # Safety
/// Encoded URI and result sinks remain borrowed live for synchronous completion.
// API: M:android.net.Uri#getPathSegments()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_uri_path_segments(input: Text,
    value: native_context_sdk_abi::UriSegmentsResult, receive: Complete, out: *mut c_void) {
    let uri = crate::native_uri::StringUri::parse(text(input).expect("non-null original URI"));
    let result = uri.path_segments().map_err(|error| Error::Original(
        native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, error)))).map(|segments| {
        let views: Vec<_> = segments.iter().map(|segment| native_context_sdk_abi::Utf16 {
            data: segment.as_ptr(), len: segment.len() }).collect();
        value(out, views.as_ptr(), views.len());
    });
    complete(result, receive, out);
}

fn content_error(error: ContentError) -> Error {
    match error {
        ContentError::Original(original) => Error::Original(original),
        error => Error::Framework(crate::native_content_runtime::binder_error::content_status(error)),
    }
}

/// Original notifyChange(uri,null,syncToNetwork) on the same resolver/Context user.
/// # Safety
/// Resolver and owner-issued URI remain live through the synchronous ContentService call.
// API: M:android.content.ContentResolver#notifyChange(android.net.Uri,android.database.ContentObserver,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_content_resolver_sdk_notify_change(resolver: *const c_void,
    uri: *const native_uri_abi::UriReference, sync_to_network: bool) -> *mut c_void {
    let result = (|| {
        let resolver = &*resolver.cast::<NativeContentResolver>();
        let uri = crate::native_uri::retain_reference(&*uri);
        let spelling = String::from_utf16(&uri.spelling()).map_err(|error|
            Error::Original(native_handler_runtime::CallbackFailure::new(error)))?;
        let uri = crate::native_content_runtime::ContentUri::parse(spelling).map_err(content_error)?;
        // The outer URI overload strips user before evaluating the original service receiver.
        let unqualified = uri.without_user_id().map_err(content_error)?;
        let user = uri.user_id_or(resolver.context_user_id());
        extern "C" { fn native_content_resolver_get_service(failure: *mut *mut c_void)
            -> *mut binder::unstable_api::AIBinder; }
        let mut failure = std::ptr::null_mut();
        let raw = native_content_resolver_get_service(&mut failure);
        if !failure.is_null() { return Err(Error::Original(
            native_handler_runtime::CallbackFailure::from_owned_handle(failure))); }
        let service = binder::unstable_api::new_spibinder(raw)
            .ok_or_else(|| Error::Framework(binder::StatusCode::UNEXPECTED_NULL.into()))?;
        resolver.notify_change_for_user(endpoint(service.as_raw())?.as_ref(), &[unqualified],
            None, false, u32::from(sync_to_network), user, resolver.context_target_sdk())
            .map_err(content_error)
    })();
    match result {
        Ok(()) => std::ptr::null_mut(),
        Err(Error::Original(failure)) => failure.into_owned_handle(),
        Err(Error::Framework(status)) =>
            native_binder_failure_sdk::status_to_callback_failure(status).into_owned_handle(),
    }
}
unsafe fn observer_reference(observer: Arc<NativeContentObserverTransport>) -> Reference {
    // API: C:android.database.ContentObserver#<init>(android.os.Handler)
    unsafe extern "C" fn retain(owner: *const c_void) {
        Arc::increment_strong_count(owner.cast::<NativeContentObserverTransport>());
    }
    // API: C:android.database.ContentObserver#<init>(android.os.Handler)
    unsafe extern "C" fn release(owner: *const c_void) {
        drop(Arc::from_raw(owner.cast::<NativeContentObserverTransport>()));
    }
    unsafe { Reference::from_raw_parts(Arc::into_raw(observer).cast(), retain, release) }
}
unsafe fn observer(owner: *const c_void) -> Arc<dyn crate::native_content_runtime::ContentObserverTransport> {
    Arc::increment_strong_count(owner.cast::<NativeContentObserverTransport>());
    Arc::from_raw(owner.cast::<NativeContentObserverTransport>())
}
/// Original Uri.parse, preserving the exact StringUri spelling as an immutable SDK value.
///
/// # Safety
/// Input text, output Parcel and completion remain live until return.
// API: M:android.net.Uri#parse(String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_uri_parse(input: Text, parcel: *mut c_void,
    receive: Complete, output: *mut c_void) {
    let uri = crate::native_uri::StringUri::parse(text(input).expect("non-null Uri.parse input"));
    complete(parcel_value(parcel, &String::from_utf16_lossy(uri.as_utf16())), receive, output);
}
/// Original ContentObserver(handler), retaining the client subclass and the same Handler.
///
/// # Safety
/// Dispatch is borrowed and retained; handler is null or one transferred original Handler lease.
/// A root factory publishes the same complete subclass at native Binder acquisition. Source, when
/// present, is the actual supplying Application with resident retain/release operations.
// API: C:android.database.ContentObserver#<init>(android.os.Handler)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_content_observer_new(handler: *const c_void,
    dispatch: *const ObserverDispatch, root: *const ObserverRootFactory,
    source: *const Reference, receive: ReferenceResult, output: *mut c_void) {
    // Resident Framework fields release APP dispatch first and the separate code root last.
    // A source hidden inside an APP closure cannot protect the closure's own release return.
    struct ForeignDispatch { dispatch: ObserverDispatch, source: Option<native_application_abi::SharedReference> }
    fn callback(dispatch: Arc<ForeignDispatch>)
        -> Arc<crate::native_content_runtime::FallibleContentObserverCallback> {
        Arc::new(move |change: crate::native_content_runtime::ContentObserverChange| {
        // Keep the complete original callback lease in this accepted closure, rather
        // than capturing only its raw data field under Rust 2021 field capture.
        let callback = &dispatch.dispatch;
        use binder::{binder_impl::Parcel, unstable_api::AsNative};
        let mut parcel = Parcel::new();
        let values = change.uris.iter().map(|uri| uri.encoded().to_owned()).collect::<Vec<_>>();
        parcel.write(&change.self_change).and_then(|()| parcel.write(&values))
            .and_then(|()| parcel.write(&(change.flags as i32)))
            .and_then(|()| parcel.write(&change.user_id))
            .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let failure = unsafe { (callback.changed)(callback.object.as_ptr(), parcel.as_native_mut().cast()) };
        if failure.is_null() { Ok(()) }
        else {
            let failure = unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) };
            Err(failure)
        }
        })
    }
    let source = source.as_ref().map(|source|
        native_application_abi::SharedReference::from_owned(source.clone()));
    let id = crate::native_content_runtime::allocate_content_observer_id();
    let result = if let Some(root) = root.as_ref() {
        struct ForeignFactory { root: ObserverRootFactory, source: Option<native_application_abi::SharedReference> }
        let root = Arc::new(ForeignFactory { root: root.clone(), source: source.clone() });
        let factory: Arc<crate::native_content_runtime::ContentObserverCallbackFactory> =
            Arc::new(move || {
                let mut rooted = std::mem::MaybeUninit::<ObserverDispatch>::uninit();
                let failure = unsafe { (root.root.create)(root.root.object.as_ptr(), rooted.as_mut_ptr()) };
                if !failure.is_null() {
                    let failure = unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) };
                    return Err(failure);
                }
                Ok(callback(Arc::new(ForeignDispatch {
                    dispatch: unsafe { rooted.assume_init() },
                    source: root.source.clone(),
                })))
            });
        if handler.is_null() {
            NativeContentObserverTransport::new_fallible_direct_rooted(id, factory)
        } else {
            let handler = native_handler_runtime::Handler::from_owned_native_handle(handler);
            NativeContentObserverTransport::new_fallible_handler_rooted(id,
                native_handler_runtime::HandlerExecutor::new(&handler), factory)
        }
    } else if handler.is_null() {
        NativeContentObserverTransport::new_fallible_direct_original(id, callback(Arc::new(
            ForeignDispatch { dispatch: (*dispatch).clone(), source: source.clone() })))
    } else {
        let handler = native_handler_runtime::Handler::from_owned_native_handle(handler);
        NativeContentObserverTransport::new_fallible_handler(id,
            native_handler_runtime::HandlerExecutor::new(&handler), callback(Arc::new(
                ForeignDispatch { dispatch: (*dispatch).clone(), source: source.clone() })))
    };
    match result {
        Ok(observer) => {
            let reference = observer_reference(observer);
            receive(output, &reference, StatusRef::OK, std::ptr::null_mut());
        }
        Err(error) => match content_error(error) {
            Error::Framework(status) => receive(output, std::ptr::null(),
                StatusRef::borrow(&status), std::ptr::null_mut()),
            Error::Original(failure) => receive(output, std::ptr::null(), StatusRef::OK,
                failure.into_owned_handle()),
        },
    }
}
unsafe fn endpoint(service: *mut binder::unstable_api::AIBinder)
    -> Result<Arc<dyn crate::native_content_runtime::ContentObserverServiceEndpoint>, Error> {
    extern "C" { fn AIBinder_incStrong(service: *mut binder::unstable_api::AIBinder); }
    if service.is_null() { return Err(Error::Framework(binder::StatusCode::UNEXPECTED_NULL.into())); }
    AIBinder_incStrong(service);
    let service = binder::unstable_api::new_spibinder(service)
        .expect("retained non-null ContentService");
    let typed = service.into_interface::<dyn native_content_aidl::aidl::android::content::nativecontent::
        INativeContentService::INativeContentService>().map_err(|error| Error::Framework(error.into()))?;
    Ok(crate::native_content_adapter::connect_content_service(typed))
}
/// Original default-user ContentResolver.registerContentObserver overload.
/// URI routing is resolved before the original ContentService lookup; the target
/// SDK was captured by this same resolver's Context constructor.
/// # Safety
/// Resolver and observer are live original leases, and the URI/complete sinks
/// remain borrowed for this synchronous call.
// API: M:android.content.ContentResolver#registerContentObserver(android.net.Uri,boolean,android.database.ContentObserver)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_content_register_default(resolver: *const c_void,
    uri: Text, descendants: bool, observer_handle: *const c_void,
    receive: Complete, output: *mut c_void) {
    let result = (|| {
        let resolver = &*resolver.cast::<NativeContentResolver>();
        let uri = crate::native_content_runtime::ContentUri::parse(text(uri).expect("non-null observer Uri"))
            .map_err(content_error)?;
        // Same original outer overload expression order: getUriWithoutUserId,
        // then getUserIdFromUri(uri, mContext.getUserId()).
        let unqualified = uri.without_user_id().map_err(content_error)?;
        let user = uri.user_id_or(resolver.context_user_id());
        extern "C" { fn native_content_resolver_get_service(failure: *mut *mut c_void)
            -> *mut binder::unstable_api::AIBinder; }
        let mut failure = std::ptr::null_mut();
        let raw = native_content_resolver_get_service(&mut failure);
        if !failure.is_null() {
            return Err(Error::Original(native_handler_runtime::CallbackFailure::from_owned_handle(failure)));
        }
        let service = binder::unstable_api::new_spibinder(raw)
            .ok_or_else(|| Error::Framework(binder::StatusCode::UNEXPECTED_NULL.into()))?;
        endpoint(service.as_raw())?.register_retained(&unqualified, descendants,
            observer(observer_handle), user, resolver.context_target_sdk()).map_err(content_error)?;
        Ok(())
    })();
    complete(result, receive, output);
}

/// Original explicit-int-user registerContentObserver overload. No URI user stripping
/// or routing-user replacement occurs here; mTargetSdkVersion is this resolver's field.
/// # Safety
/// Resolver/observer and the already-created URI spelling are live through completion.
// API: M:android.content.ContentResolver#registerContentObserver(android.net.Uri,boolean,android.database.ContentObserver,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_content_register_user(resolver: *const c_void,
    uri: Text, descendants: bool, observer_handle: *const c_void, user: i32,
    receive: Complete, output: *mut c_void) {
    let result = (|| {
        let resolver = &*resolver.cast::<NativeContentResolver>();
        // This inner overload evaluates getContentService before getContentObserver.
        // Unlike the outer overload it neither derives user from the URI nor replaces
        // the explicit argument with the Context/process user.
        extern "C" { fn native_content_resolver_get_service(failure: *mut *mut c_void)
            -> *mut binder::unstable_api::AIBinder; }
        let mut failure = std::ptr::null_mut();
        let raw = native_content_resolver_get_service(&mut failure);
        if !failure.is_null() {
            return Err(Error::Original(native_handler_runtime::CallbackFailure::from_owned_handle(failure)));
        }
        let service = binder::unstable_api::new_spibinder(raw)
            .ok_or_else(|| Error::Framework(binder::StatusCode::UNEXPECTED_NULL.into()))?;
        let service = endpoint(service.as_raw())?;
        let observer = observer(observer_handle);
        let uri = crate::native_content_runtime::ContentUri::parse(text(uri).expect("non-null observer Uri"))
            .map_err(content_error)?;
        service.register_retained(&uri, descendants, observer, user,
            resolver.context_target_sdk()).map_err(content_error)?;
        Ok(())
    })();
    complete(result, receive, output);
}

/// Original retained registerContentObserver on this resolver and observer Binder.
///
/// # Safety
/// Resolver, observer, service and URI are live borrowed original objects; Parcel is writable.
// API: M:android.content.ContentResolver#registerContentObserverAsUser(android.net.Uri,boolean,android.database.ContentObserver,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_content_register(resolver: *const c_void,
    service: *mut binder::unstable_api::AIBinder, uri: Text, descendants: bool,
    observer_handle: *const c_void, user: i32, target: i32, parcel: *mut c_void,
    receive: Complete, output: *mut c_void) {
    let result = endpoint(service).and_then(|service| {
        let uri = crate::native_content_runtime::ContentUri::parse(text(uri).expect("non-null observer Uri"))
            .map_err(content_error)?;
        (*resolver.cast::<NativeContentResolver>()).register_retained_content_observer(
            &service, &uri, descendants, observer(observer_handle), user, target)
            .map_err(content_error).and_then(|value| parcel_value(parcel, &value))
    });
    complete(result, receive, output);
}
/// Original releaseContentObserver precedes the retained ContentService unregister IPC.
///
/// # Safety
/// Same borrowed object contract as registration; errors never restore the released transport.
// API: M:android.content.ContentResolver#unregisterContentObserver(android.database.ContentObserver)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_content_unregister(_resolver: *const c_void,
    service: *mut binder::unstable_api::AIBinder, observer_handle: *const c_void,
    receive: Complete, output: *mut c_void) {
    // Config's local lease.take is not ContentObserver.releaseContentObserver. Detach the
    // actual Framework transport first; an already detached observer never performs lookup.
    let result = (|| {
        let observer = observer(observer_handle);
        let Some(transport) = observer.release() else { return Ok(()); };
        let service_lease;
        let service = if service.is_null() {
            extern "C" { fn native_content_resolver_get_service(failure: *mut *mut c_void)
                -> *mut binder::unstable_api::AIBinder; }
            let mut failure = std::ptr::null_mut();
            let raw = native_content_resolver_get_service(&mut failure);
            if !failure.is_null() {
                return Err(Error::Original(native_handler_runtime::CallbackFailure::from_owned_handle(failure)));
            }
            service_lease = binder::unstable_api::new_spibinder(raw)
                .ok_or_else(|| Error::Framework(binder::StatusCode::UNEXPECTED_NULL.into()))?;
            service_lease.as_raw()
        } else { service };
        endpoint(service)?.unregister_retained(transport).map_err(content_error)
    })();
    complete(result, receive, output);
}
