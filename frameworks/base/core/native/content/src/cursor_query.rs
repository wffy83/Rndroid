// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ContentResolver.query force-execution, stable-provider wrapper and finally.

#[cfg(native_framework_libcore)]
use crate::native_integer;
#[cfg(not(native_framework_libcore))]
use native_integer_client as native_integer;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::native_database_cursor::{abstract_cursor::{report_finalizer_failure, warn_close_guard},
    contract::{Cell, CrossProcessCursor, CursorFailure, CursorNotificationResolver, CursorObserver, CursorWindow}};
use native_core_libart::native_close_guard as guard;

pub(in crate::native_content_runtime) fn failed(error: ContentError) -> CursorFailure {
    let class = match &error { ContentError::Database { class, .. }
        | ContentError::DatabaseTransport { class, .. } => *class,
        _ => native_sqlite_error_class::DatabaseExceptionClass::Unknown };
    let message = match &error { ContentError::Database { message, .. } =>
        message.as_ref().map(|value| value.to_utf16_vec()), _ => None };
    let mut failure = CursorFailure::original(error.into_callback_failure());
    if class != native_sqlite_error_class::DatabaseExceptionClass::Unknown { failure.class = class; }
    if message.is_some() { failure.message = message; }
    failure
}
fn open_cursor_guard(closer: guard::Closer) -> Result<guard::CloseGuard, CursorFailure> {
    let owner = guard::CloseGuard::get();
    if let Err(code) = owner.open_literal(closer, None) {
        return Err(CursorFailure::original(if code == -12 {
            native_throwable_sdk::out_of_memory_failure()
        } else {
            CallbackFailure::new(std::io::Error::from_raw_os_error(-code))
        }));
    }
    Ok(owner)
}

/// Same original ContentProviderClient allocation. Its immutable attribution and provider
/// reference come from the acquiring Context resolver. CursorWrapperInner retains this
/// non-static inner object's enclosing client, without adding another provider reference.
pub(in crate::native_content_runtime) struct ProviderClientRoot {
    pub(in crate::native_content_runtime) lease: Arc<ProviderLease>,
    pub(in crate::native_content_runtime) attribution: ContentAttribution,
    close_guard: guard::CloseGuard,
}
impl ProviderClientRoot {
    pub(in crate::native_content_runtime) fn new(lease: ProviderLease, attribution: ContentAttribution)
        -> Result<Self, CursorFailure> {
        // The actual acquired lease stays live during constructor allocation/failure.
        let close_guard = open_cursor_guard(guard::Closer::ContentProviderClientClose)?;
        Ok(Self { lease: Arc::new(lease), attribution, close_guard })
    }
    pub(in crate::native_content_runtime) fn close(&self) -> Result<bool, ContentError> {
        self.close_guard.close();
        // No ANR watcher was installed: the original initial mAnrRunnable is null.
        // release performs the same mClosed compare-and-set before ActivityThread.
        self.lease.release()
    }
    pub(in crate::native_content_runtime) fn get_type(&self, uri: &native_uri_abi::UriReference) -> Result<Option<Vec<u16>>, CursorFailure> {
        let result = self.lease.endpoint().get_type_utf16(&self.attribution, uri);
        if result.as_ref().err().map_or(false, |error|
            native_binder_death::is_dead_object_callback_failure(&error.original))
            && self.lease.reference == ProviderReference::Unstable {
            endpoint_died(&self.lease.inner, self.lease.endpoint_id, true);
        }
        // Original beforeRemote/afterRemote have no scheduled ANR work while mAnrRunnable
        // is null. Do not catch general RemoteException here or convert it to a null MIME.
        result
    }
    fn unstable_death<T>(&self, result: Result<T, CursorFailure>) -> Result<T, CursorFailure> {
        if result.as_ref().err().map_or(false, |error|
            native_binder_death::is_dead_object_callback_failure(&error.original))
            && self.lease.reference == ProviderReference::Unstable {
            endpoint_died(&self.lease.inner, self.lease.endpoint_id, true);
        }
        result
    }
    pub(in crate::native_content_runtime) fn insert(&self, uri: &native_uri_abi::UriReference,
        values: Option<Arc<crate::native_content_values::ContentValues>>)
        -> Result<Option<native_uri_abi::UriReference>, CursorFailure> {
        // Same beforeRemote/DeadObject-only catch/finally as getType. Initial
        // mAnrRunnable=null has no scheduled callback to remove in afterRemote.
        self.unstable_death(self.lease.endpoint().insert_values(&self.attribution, uri, values))
    }
    pub(in crate::native_content_runtime) fn delete(&self, uri: &native_uri_abi::UriReference, selection: Option<&[u16]>,
        arguments: Option<&[Option<Vec<u16>>]>) -> Result<i32, CursorFailure> {
        self.unstable_death(self.lease.endpoint().delete_selection(&self.attribution, uri, selection, arguments))
    }
    pub(in crate::native_content_runtime) fn query(self: &Arc<Self>, query: &ContentCursorQuery)
        -> Result<Option<Arc<dyn CrossProcessCursor>>, CursorFailure> {
        let result = self.lease.endpoint().query_cursor(&self.attribution, query);
        let cursor = match result {
            Err(error) if native_binder_death::is_dead_object_callback_failure(&error.original) => {
                if self.lease.reference == ProviderReference::Unstable {
                    endpoint_died(&self.lease.inner, self.lease.endpoint_id, true);
                }
                return Err(error);
            }, result => result?,
        };
        let Some(cursor) = cursor else { return Ok(None); };
        let close_guard = open_cursor_guard(guard::Closer::CursorWrapperInnerClose)?;
        Ok(Some(Arc::new(ProviderClientCursor {
            wrapped: cursor, close_guard, _client: self.clone(),
        })))
    }
}
impl Drop for ProviderClientRoot {
    fn drop(&mut self) {
        let result = warn_close_guard(&self.close_guard)
            .and_then(|()| self.close().map(|_| ()).map_err(failed));
        // A thrown reporter must not be followed by a Rust lease backstop release.
        self.lease.retire_without_release();
        report_finalizer_failure(result);
    }
}
struct ProviderClientCursor {
    wrapped: Arc<dyn CrossProcessCursor>,
    close_guard: guard::CloseGuard,
    _client: Arc<ProviderClientRoot>,
}
impl CrossProcessCursor for ProviderClientCursor {
    fn null_column_index(&self) -> Result<i32, CursorFailure> { self.wrapped.null_column_index() }
    fn extras(&self) -> Result<Option<crate::native_bundle_object::BundleReference>, CursorFailure> {
        self.wrapped.extras()
    }
    fn set_extras(&self, extras: Option<crate::native_bundle_object::BundleReference>) -> Result<(), CursorFailure> {
        self.wrapped.set_extras(extras)
    }
    fn column_index_or_throw(&self, name: &[u16]) -> Result<i32, CursorFailure> {
        self.wrapped.column_index_or_throw(name)
    }
    fn count(&self) -> Result<i32, CursorFailure> { self.wrapped.count() }
    fn position(&self) -> i32 { self.wrapped.position() }
    fn move_to(&self, position: i32) -> Result<bool, CursorFailure> { self.wrapped.move_to(position) }
    fn columns(&self) -> Result<Vec<Option<Vec<u16>>>, CursorFailure> { self.wrapped.columns() }
    fn column_index(&self, name: &[u16]) -> Result<i32, CursorFailure> { self.wrapped.column_index(name) }
    fn long(&self, column: i32) -> Result<i64, CursorFailure> { self.wrapped.long(column) }
    fn int(&self, column: i32) -> Result<i32, CursorFailure> { self.wrapped.int(column) }
    fn short(&self, column: i32) -> Result<i16, CursorFailure> { self.wrapped.short(column) }
    fn double(&self, column: i32) -> Result<f64, CursorFailure> { self.wrapped.double(column) }
    fn float(&self, column: i32) -> Result<f32, CursorFailure> { self.wrapped.float(column) }
    fn is_null(&self, column: i32) -> Result<bool, CursorFailure> { self.wrapped.is_null(column) }
    fn string(&self, column: i32) -> Result<Option<Vec<u16>>, CursorFailure> { self.wrapped.string(column) }
    fn cell(&self, column: i32) -> Result<Cell, CursorFailure> { self.wrapped.cell(column) }
    fn field_type(&self, column: i32) -> Result<i32, CursorFailure> { self.wrapped.field_type(column) }
    fn blob(&self, column: i32) -> Result<Option<Vec<u8>>, CursorFailure> { self.wrapped.blob(column) }
    fn window(&self) -> Result<Option<Arc<dyn CursorWindow>>, CursorFailure> { self.wrapped.window() }
    fn wants_all_on_move(&self) -> bool { self.wrapped.wants_all_on_move() }
    fn on_move(&self, old: i32, new: i32) -> Result<bool, CursorFailure> { self.wrapped.on_move(old, new) }
    fn register_observer(&self, observer: Arc<dyn CursorObserver>) -> Result<(), CursorFailure> {
        self.wrapped.register_observer(observer)
    }
    fn unregister_observer(&self, observer: &Arc<dyn CursorObserver>) -> Result<(), CursorFailure> {
        self.wrapped.unregister_observer(observer)
    }
    fn set_notification_uri(&self, resolver: Arc<dyn CursorNotificationResolver>, uri: native_uri_abi::UriReference)
        -> Result<(), CursorFailure> { self.wrapped.set_notification_uri(resolver, uri) }
    fn close(&self) -> Result<(), CursorFailure> {
        self.close_guard.close();
        self.wrapped.close()
    }
}
impl Drop for ProviderClientCursor {
    fn drop(&mut self) {
        report_finalizer_failure(warn_close_guard(&self.close_guard)
            .and_then(|()| self.close()));
    }
}
struct CursorWrapperInner {
    wrapped: Arc<dyn CrossProcessCursor>,
    provider: Option<ProviderLease>,
    provider_released: AtomicBool,
    close_guard: guard::CloseGuard,
}
impl CrossProcessCursor for CursorWrapperInner {
    fn null_column_index(&self) -> Result<i32, CursorFailure> { self.wrapped.null_column_index() }
    fn extras(&self) -> Result<Option<crate::native_bundle_object::BundleReference>, CursorFailure> {
        self.wrapped.extras()
    }
    fn set_extras(&self, extras: Option<crate::native_bundle_object::BundleReference>) -> Result<(), CursorFailure> {
        self.wrapped.set_extras(extras)
    }
    fn column_index_or_throw(&self, name: &[u16]) -> Result<i32, CursorFailure> {
        self.wrapped.column_index_or_throw(name)
    }
    fn count(&self) -> Result<i32, CursorFailure> { self.wrapped.count() }
    fn position(&self) -> i32 { self.wrapped.position() }
    fn move_to(&self, position: i32) -> Result<bool, CursorFailure> { self.wrapped.move_to(position) }
    fn columns(&self) -> Result<Vec<Option<Vec<u16>>>, CursorFailure> { self.wrapped.columns() }
    fn column_index(&self, name: &[u16]) -> Result<i32, CursorFailure> { self.wrapped.column_index(name) }
    fn long(&self, column: i32) -> Result<i64, CursorFailure> { self.wrapped.long(column) }
    fn int(&self, column: i32) -> Result<i32, CursorFailure> { self.wrapped.int(column) }
    fn short(&self, column: i32) -> Result<i16, CursorFailure> { self.wrapped.short(column) }
    fn double(&self, column: i32) -> Result<f64, CursorFailure> { self.wrapped.double(column) }
    fn float(&self, column: i32) -> Result<f32, CursorFailure> { self.wrapped.float(column) }
    fn is_null(&self, column: i32) -> Result<bool, CursorFailure> { self.wrapped.is_null(column) }
    fn string(&self, column: i32) -> Result<Option<Vec<u16>>, CursorFailure> { self.wrapped.string(column) }
    fn cell(&self, column: i32) -> Result<Cell, CursorFailure> { self.wrapped.cell(column) }
    fn field_type(&self, column: i32) -> Result<i32, CursorFailure> { self.wrapped.field_type(column) }
    fn blob(&self, column: i32) -> Result<Option<Vec<u8>>, CursorFailure> { self.wrapped.blob(column) }
    fn window(&self) -> Result<Option<Arc<dyn CursorWindow>>, CursorFailure> { self.wrapped.window() }
    fn wants_all_on_move(&self) -> bool { self.wrapped.wants_all_on_move() }
    fn on_move(&self, old: i32, new: i32) -> Result<bool, CursorFailure> { self.wrapped.on_move(old, new) }
    fn register_observer(&self, observer: Arc<dyn CursorObserver>) -> Result<(), CursorFailure> {
        self.wrapped.register_observer(observer)
    }
    fn unregister_observer(&self, observer: &Arc<dyn CursorObserver>) -> Result<(), CursorFailure> {
        self.wrapped.unregister_observer(observer)
    }
    fn set_notification_uri(&self, resolver: Arc<dyn CursorNotificationResolver>, uri: native_uri_abi::UriReference)
        -> Result<(), CursorFailure> { self.wrapped.set_notification_uri(resolver, uri) }
    fn close(&self) -> Result<(), CursorFailure> {
        self.close_guard.close();
        self.wrapped.close()?;
        if !self.provider_released.swap(true, Ordering::AcqRel) {
            if let Some(provider) = &self.provider { provider.release().map_err(failed)?; }
            // ActivityThread.releaseProvider(null) is its original false/no-op.
        }
        Ok(())
    }
}
impl Drop for CursorWrapperInner {
    fn drop(&mut self) {
        // Original warn precedes close; a reporter failure prevents close. The original
        // superclass CursorWrapper has no finalizer. Retiring fields is not permission
        // to execute a skipped releaseProvider or decrement its cached provider count.
        let result = warn_close_guard(&self.close_guard).and_then(|()| self.close());
        if let Some(provider) = &self.provider { provider.retire_without_release(); }
        report_finalizer_failure(result);
    }
}
impl NativeContentResolver {
    /// Original acquireProvider(Uri): inspect the same Uri's scheme/authority, then
    /// enter ActivityThread's existing provider-key path. The routing key is not a
    /// replacement Uri object and is never delivered to the actual Provider.
    pub(in crate::native_content_runtime) fn acquire_cursor_provider(&self, uri: &native_uri_abi::UriReference,
        default_user: i32, reference: ProviderReference) -> Result<Option<ProviderLease>, ContentError> {
        let uri = unsafe { crate::native_uri::retain_reference(uri) };
        if uri.scheme() != Some(&[99, 111, 110, 116, 101, 110, 116][..]) { return Ok(None); }
        let Some(authority) = uri.authority().map_err(ContentError::Original)? else { return Ok(None); };
        let (authority, user_id) = match authority.iter().rposition(|unit| *unit == b'@' as u16) {
            None => (&authority[..], default_user),
            Some(end) => {
                let user_id = match native_integer::parse_int(Some(&authority[..end])) {
                    Ok(user_id) => user_id,
                    Err(failure) if native_throwable_sdk::has_catch_membership(&failure,
                        native_throwable_sdk::CatchMembership::NumberFormat) => {
                        let tag: Vec<u16> = "ContentProvider".to_utf16_vec();
                        let message: Vec<u16> = "Error parsing userId.".to_utf16_vec();
                        let readout = native_throwable_sdk::borrowed_readout(&failure)
                            .ok_or_else(|| ContentError::Original(failure.clone()))?;
                        unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
                            &tag, &message, readout) }.map_err(|result| ContentError::Original(
                                crate::native_log_output::LogPrintFailure::into_callback_failure(result)))?;
                        USER_NULL
                    }
                    Err(failure) => return Err(ContentError::Original(failure)),
                };
                (&authority[end + 1..], user_id)
            }
        };
        // The current PackageManager authority transport is UTF-8. Preserve the
        // actual Uri unchanged; a non-representable transport key is a Native
        // missing receiver, not a fabricated Android InvalidUri/null result.
        let authority = String::from_utf16(authority).map_err(|_| ContentError::Operation(
            "Provider authority UTF-16 transport reader is not paired".to_owned()))?;
        if user_id < 0 { return Err(ContentError::InvalidUser(user_id)); }
        self.acquire_key_optional(ProviderKey { authority, user_id }, reference)
    }

    /// ContentResolver.getType first uses the original stable provider lease.
    pub(crate) fn get_type_utf16(
        &self,
        uri: &Arc<crate::native_uri::Uri>,
    ) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let uri_reference = crate::native_uri::sdk_reference(uri.clone());
        let provider = self.acquire_cursor_provider(
            &uri_reference, self.context_user_id(), ProviderReference::Stable,
        );
        let provider = match provider {
            Ok(Some(provider)) => provider,
            Ok(None) => return self.get_mime_type_filter(&uri_reference, uri),
            Err(error) if error.is_java_exception() == Some(true) => {
                return self.get_mime_type_filter(&uri_reference, uri);
            }
            Err(error) => return Err(error.into_callback_failure()),
        };
        match provider.endpoint().get_type_utf16(&self.inner.attribution, &uri_reference) {
            Ok(mime) => Ok(mime),
            Err(error) if error.is_remote() => Ok(None),
            Err(error) if error.is_exception() => {
                log::warn!(target: "ContentResolver", "Failed to get type for {} ({})",
                    String::from_utf16_lossy(&uri.spelling()), error.original);
                Ok(None)
            }
            Err(error) => Err(error.original),
        }
    }

    fn get_mime_type_filter(&self, original: &native_uri_abi::UriReference,
        uri: &crate::native_uri::Uri) -> Result<Option<Vec<u16>>, CallbackFailure> {
        if uri.scheme() != Some(&[99, 111, 110, 116, 101, 110, 116][..]) { return Ok(None); }
        let uri_without_user = crate::native_content_provider::uri_without_user(original)?;
        let uri_without_user = unsafe { crate::native_uri::retain_reference(&uri_without_user) };
        let user = crate::native_content_provider::user_id_from_uri(original, self.context_user_id())?;
        let result = self.inner.lifecycle.get_mime_type_filter(
            &uri_without_user, user, std::time::Duration::from_millis(self.inner.remote_type_timeout_millis));
        match result {
            Err(error) if native_binder_death::is_remote_callback_failure(&error) => Ok(None),
            result => result,
        }
    }

    /// The actual public SQL overload with cancellationSignal=null. It returns the live
    /// Cursor, not a snapshot. Input URI and Context user/attribution are the same resolver's.
    pub fn query_cursor(&self, query: &ContentCursorQuery, default_user: i32)
        -> Result<Option<Arc<dyn CrossProcessCursor>>, CursorFailure> {
        let unstable = match self.acquire_cursor_provider(&query.uri, default_user,
            ProviderReference::Unstable).map_err(failed)? {
            Some(provider) => provider, None => return Ok(None),
        };
        let mut stable = None;
        let mut cursor: Option<Arc<dyn CrossProcessCursor>> = None;
        let result: Result<Option<Arc<dyn CrossProcessCursor>>, CursorFailure> = (|| {
            let started = native_handler_runtime::uptime_millis() as i64;
            cursor = match unstable.endpoint().query_cursor(&self.inner.attribution, query) {
                Err(error) if native_binder_death::is_dead_object_callback_failure(&error.original) => {
                    endpoint_died(&self.inner, unstable.endpoint_id, true);
                    stable = self.acquire_cursor_provider(&query.uri, default_user,
                        ProviderReference::Stable).map_err(failed)?;
                    let Some(provider) = stable.as_ref() else { return Ok(None); };
                    provider.endpoint().query_cursor(&self.inner.attribution, query)?
                },
                result => result?,
            };
            let Some(current) = cursor.as_ref() else { return Ok(None); };
            current.count()?;
            let _duration = (native_handler_runtime::uptime_millis() as i64).wrapping_sub(started);
            // The original ENABLE_CONTENT_SAMPLE is the compile-time false constant.
            // No event logger/random state or query result is fabricated here.
            if stable.is_none() {
                stable = self.acquire_cursor_provider(&query.uri, default_user,
                    ProviderReference::Stable).map_err(failed)?;
            }
            let close_guard = open_cursor_guard(guard::Closer::CursorWrapperInnerClose)?;
            let wrapper: Arc<dyn CrossProcessCursor> = Arc::new(CursorWrapperInner {
                wrapped: cursor.take().unwrap(), provider: stable.take(),
                provider_released: AtomicBool::new(false), close_guard });
            Ok(Some(wrapper))
        })();
        let result = match result { Err(error) if error.is_remote() => Ok(None), result => result };
        // Original statement-order finally. A failing cursor.close prevents both later
        // release statements; a failed unstable release prevents the later stable one.
        // Dropping Rust handles must not execute these skipped Android operations.
        if let Some(cursor) = cursor {
            if let Err(error) = cursor.close() {
                unstable.retire_without_release();
                if let Some(provider) = stable.as_ref() { provider.retire_without_release(); }
                return Err(error);
            }
        }
        if let Err(error) = unstable.release() {
            if let Some(provider) = stable.as_ref() { provider.retire_without_release(); }
            return Err(failed(error));
        }
        if let Some(provider) = stable { provider.release().map_err(failed)?; }
        result
    }
}
