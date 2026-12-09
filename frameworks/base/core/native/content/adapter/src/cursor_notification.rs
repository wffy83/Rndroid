// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AbstractCursor/ContentResolver notification bridge. Cursor state remains
//! in AbstractCursor, observer Transport in ContentObserver, and registration in ContentService.
#[cfg(native_framework_libcore)]
use crate::native_process_uid;
use super::{ContentServiceBinderClient, INativeContentService, uri_to_wire};
use crate::native_content_runtime::{ContentError, ContentObserverServiceEndpoint, ContentObserverTransport,
    ContentResolverClient, ContentUri, NativeContentObserverTransport, NativeContentResolver};
use crate::native_database_cursor::contract::{CursorFailure, CursorNotificationResolver,
    CursorObserver, CursorSelfObserver};
use std::{any::Any, collections::BTreeMap, ffi::c_void, sync::{Arc, Mutex}};

struct Resolver { original: NativeContentResolver }
struct SelfContentObserver { transport: Arc<NativeContentObserverTransport> }
impl CursorSelfObserver for SelfContentObserver {}
fn failure(error: ContentError) -> CursorFailure {
    CursorFailure::original(error.into_callback_failure())
}
fn observer(value: &Arc<dyn CursorSelfObserver>) -> Result<&SelfContentObserver, CursorFailure> {
    (value.as_ref() as &dyn Any).downcast_ref().ok_or_else(|| CursorFailure::original(
        native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "SelfContentObserver has another original issuer"))))
}
fn service() -> Result<ContentServiceBinderClient, CursorFailure> {
    // Existing original ContentResolver.sContentService cache, not another service cache.
    extern "C" { fn native_content_resolver_get_service(failure: *mut *mut c_void)
        -> *mut binder::unstable_api::AIBinder; }
    let mut failure = std::ptr::null_mut();
    let raw = unsafe { native_content_resolver_get_service(&mut failure) };
    if !failure.is_null() { return Err(CursorFailure::original(unsafe {
        native_handler_runtime::CallbackFailure::from_owned_handle(failure) })); }
    let service = unsafe { binder::unstable_api::new_spibinder(raw) }
        .ok_or_else(|| CursorFailure::original(native_throwable_sdk::null_pointer_failure()))?;
    let proxy = service.into_interface::<dyn INativeContentService>()
        .map_err(|error| CursorFailure::status(error.into()))?;
    Ok(ContentServiceBinderClient { proxy, observers: Mutex::new(BTreeMap::new()) })
}
fn uri(value: &native_uri_abi::UriReference) -> Result<ContentUri, CursorFailure> {
    // Same owner-issued Uri. Do not decode/rebuild its path or use a lossy UTF16 String.
    let value = unsafe { crate::native_uri::retain_reference(value) };
    let spelling = value.spelling();
    let spelling = String::from_utf16(&spelling).map_err(|error| CursorFailure::original(
        native_handler_runtime::CallbackFailure::new(error)))?;
    ContentUri::parse(spelling).map_err(failure)
}
impl CursorNotificationResolver for Resolver {
    fn new_self_observer(&self, callback: Arc<dyn CursorObserver>)
        -> Result<Arc<dyn CursorSelfObserver>, CursorFailure> {
        let transport = NativeContentObserverTransport::new_fallible_direct_original(
            crate::native_content_runtime::allocate_content_observer_id(), Arc::new(move |change| {
                // SelfContentObserver overrides only onChange(boolean). Original inherited
                // collection overload evaluates Compatibility before invoking it once per URI.
                let _legacy = !native_compatibility_client::is_change_enabled(150_939_131)
                    || native_process_uid::my_uid() == 1000;
                for _ in &change.uris {
                    callback.on_change(change.self_change, &[], change.flags as i32, change.user_id)
                        .map_err(|error| error.original)?;
                }
                Ok(())
            })).map_err(failure)?;
        Ok(Arc::new(SelfContentObserver { transport }))
    }
    fn register(&self, value: &native_uri_abi::UriReference,
        target: &Arc<dyn CursorSelfObserver>) -> Result<(), CursorFailure> {
        // AbstractCursor passes the explicit Context user: no URI-user rewriting here.
        let service = service()?;
        let target: Arc<dyn ContentObserverTransport> = observer(target)?.transport.clone();
        let value = uri(value)?;
        service.register_retained(&value, true, target, self.original.context_user_id(),
            self.original.context_target_sdk()).map_err(failure)?;
        Ok(())
    }
    fn unregister(&self, target: &Arc<dyn CursorSelfObserver>) -> Result<(), CursorFailure> {
        let target: Arc<dyn ContentObserverTransport> = observer(target)?.transport.clone();
        // releaseContentObserver precedes lookup; failed IPC does not restore its generation.
        self.original.unregister_retained_content_observer_with_service(&target,
            || service().map(|service| Arc::new(service) as Arc<dyn ContentObserverServiceEndpoint>)
                .map_err(|error| ContentError::Original(error.original))).map_err(failure)
    }
    fn notify(&self, value: &native_uri_abi::UriReference,
        target: &Arc<dyn CursorSelfObserver>) -> Result<(), CursorFailure> {
        let value = uri(value)?;
        let unqualified = value.without_user_id().map_err(failure)?;
        let user = value.user_id_or(self.original.context_user_id());
        let service = service()?;
        let target: Arc<dyn ContentObserverTransport> = observer(target)?.transport.clone();
        let source = service.observer_binder(&target).map_err(failure)?;
        // notifyChange(uri,selfObserver) retains sync-to-network=true and the actual
        // SelfContentObserver.deliverSelfNotifications=false, never a source-ID lookup.
        service.proxy.r#notifyChange(&[uri_to_wire(&unqualified)], Some(&source), false, 1,
            user, self.original.context_target_sdk(), &self.original.context_package_name())
            .map_err(crate::native_content_runtime::binder_error::notification_error).map_err(failure)
    }
}

/// Original Cursor.setNotificationUri, using its actual Framework resolver and cursor.
/// # Safety
/// All three references are original live same-cohort capabilities; URI is the selected
/// nonnull original Calendar Events URI. No private Rust value crosses the APP boundary.
// API: M:android.database.Cursor#setNotificationUri(android.content.ContentResolver,android.net.Uri)
#[no_mangle]
pub unsafe extern "C" fn native_database_cursor_sdk_set_notification_uri(
    cursor: *const native_database_cursor_abi::CursorReference,
    resolver: *const native_content_resolver_abi::Resolver,
    value: *const native_uri_abi::UriReference) -> native_database_cursor_abi::Failure {
    let result = (|| {
        let cursor = crate::native_database_cursor::from_sdk_reference(*cursor)?;
        let resolver = *resolver;
        (resolver.retain)(resolver.data);
        let resolver = ContentResolverClient::from_owned(resolver).local_owner().map_err(failure)?;
        cursor.set_notification_uri(Arc::new(Resolver { original: resolver }), (*value).clone())
    })();
    match result {
        Ok(()) => native_database_cursor_abi::Failure::success(),
        Err(error) => crate::native_database_cursor::sdk_failure(error),
    }
}

