// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original AbstractCursor notification resolver, using this same captured Context.
//! Cursor keeps the original Uri lease; only ContentService's observer-tree projection is
//! derived for IPC. No provider, Cursor or observer state is copied to the APP.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_content_runtime::{ContentError, ContentObserverNotifyRequest, ContentObserverTransport,
    NativeContentObserverTransport, NativeContentResolver};
use crate::native_database_cursor::contract::{CursorFailure, CursorNotificationResolver,
    CursorObserver, CursorSelfObserver};
use native_database_cursor_abi::{CursorReference, Failure};
use native_handler_runtime::CallbackFailure;
use native_uri_abi::UriReference;
use std::{any::Any, ffi::c_void, sync::Arc};

struct Resolver(NativeContentResolver);
struct Observer(Arc<NativeContentObserverTransport>);
impl CursorSelfObserver for Observer {}
fn observer(value: &Arc<dyn CursorSelfObserver>) -> &Arc<NativeContentObserverTransport> {
    &(value.as_ref() as &dyn Any).downcast_ref::<Observer>().expect("same issued Cursor SelfContentObserver").0
}
fn original(error: ContentError) -> CursorFailure {
    CursorFailure::original(error.into_callback_failure())
}
fn uri(value: &UriReference) -> Result<crate::native_content_runtime::ContentUri, CursorFailure> {
    let retained = unsafe { crate::native_uri::retain_reference(value) };
    let spelling = retained.spelling();
    let spelling = String::from_utf16(&spelling).map_err(|_| CursorFailure::original(
        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "ContentService observer-tree UTF-16 projection is not paired"))))?;
    crate::native_content_runtime::ContentUri::parse(spelling).map_err(original)
}
fn service() -> Result<Arc<dyn crate::native_content_runtime::ContentObserverServiceEndpoint>, CursorFailure> {
    crate::native_content_adapter::framework_content_service().map_err(CursorFailure::status)
}
impl CursorNotificationResolver for Resolver {
    fn new_self_observer(&self, callback: Arc<dyn CursorObserver>)
        -> Result<Arc<dyn CursorSelfObserver>, CursorFailure> {
        // Original SelfContentObserver.callback holds a WeakReference<AbstractCursor>.
        // NativeContentObserver adds no Handler and no APP callback/code dependency.
        let callback = Arc::new(move |change: crate::native_content_runtime::ContentObserverChange| {
            let uris: Vec<_> = change.uris.iter().map(|uri|
                Some(uri.encoded().to_utf16_vec())).collect();
            callback.on_change(change.self_change, &uris, change.flags as i32, change.user_id)
                .map_err(|error| error.original)
        });
        let transport = NativeContentObserverTransport::new_fallible_direct_original(
            crate::native_content_runtime::allocate_content_observer_id(), callback).map_err(original)?;
        Ok(Arc::new(Observer(transport)))
    }
    fn register(&self, value: &UriReference, callback: &Arc<dyn CursorSelfObserver>)
        -> Result<(), CursorFailure> {
        let uri = uri(value)?;
        // Original public outer overload routes URI/user before the lazy service lookup.
        let unqualified = uri.without_user_id().map_err(original)?;
        let user = uri.user_id_or(self.0.context_user_id());
        service()?.register_retained(&unqualified, true, observer(callback).clone(),
            user, self.0.context_target_sdk()).map_err(original)?;
        Ok(())
    }
    fn unregister(&self, callback: &Arc<dyn CursorSelfObserver>) -> Result<(), CursorFailure> {
        // releaseContentObserver occurs before getContentService. No transport means no IPC.
        let Some(transport) = observer(callback).release() else { return Ok(()); };
        service()?.unregister_retained(transport).map_err(original)
    }
    fn notify(&self, value: &UriReference, callback: &Arc<dyn CursorSelfObserver>)
        -> Result<(), CursorFailure> {
        let uri = uri(value)?;
        self.0.notify_change(service()?.as_ref(), ContentObserverNotifyRequest {
            uris: &[uri], source_observer_id: Some(observer(callback).observer_id()),
            source_wants_self: false, flags: crate::native_content_runtime::NOTIFY_SYNC_TO_NETWORK,
            default_user_id: self.0.context_user_id(), target_sdk: self.0.context_target_sdk(),
        }).map_err(original)
    }
}
/// Original Cursor.setNotificationUri on this Framework-issued cursor and same resolver.
/// # Safety
/// Complete Cursor/Resolver/Uri capabilities are synchronously borrowed live. The receiver
/// must have issued the Resolver opaque data; Cursor/Uri adoption uses their own owners.
// API: M:android.database.Cursor#setNotificationUri(android.content.ContentResolver,android.net.Uri)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_cursor_notification_uri(
    cursor: *const CursorReference, resolver: *const c_void, value: *const UriReference) -> Failure {
    let result = crate::native_database_cursor::from_sdk_reference(*cursor).and_then(|cursor| {
        cursor.set_notification_uri(Arc::new(Resolver(
            (*resolver.cast::<NativeContentResolver>()).clone())), (*value).clone())
    });
    match result { Ok(()) => Failure::success(),
        Err(failure) => crate::native_database_cursor::sdk_failure(failure) }
}
