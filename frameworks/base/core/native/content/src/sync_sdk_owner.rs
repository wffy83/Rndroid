// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original AbstractThreadedSyncAdapter's API boundary; all business fields and threads
//! are in this same Framework Content owner, never compiled into a pure APP client.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_content_runtime::{sync_adapter::{AbstractThreadedSyncAdapter, ThreadedSyncCallbacks}, sync_types};
use crate::native_sync_adapter_sdk::{AccountView, AdapterCallbacks, AdapterReference, Construction,
    ObjectReference, SyncResult, SyncStats};
use crate::native_account_framework_values::Account;
use crate::native_bundle::Bundle;
use native_handler_runtime::CallbackFailure;
use binder::unstable_api::{AIBinder, AsNative};
use std::{ffi::c_void, sync::Arc};
struct Callbacks(AdapterCallbacks);
unsafe impl Send for Callbacks {}
unsafe impl Sync for Callbacks {}
impl Drop for Callbacks { fn drop(&mut self) { unsafe { (self.0.object.release)(self.0.object.data); } } }
fn complete(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}

/// Requests the original one-shot Sync through the Framework ContentResolver.
/// # Safety
/// Non-null Account and Bundle handles are borrowed from their owners for this call.
/// A non-null authority borrows its complete UTF-8 byte range.
// API: M:android.content.ContentResolver#requestSync(android.accounts.Account,String,android.os.Bundle)
#[cfg(native_framework_libcore)]
#[no_mangle]
pub unsafe extern "C" fn native_content_resolver_sdk_request_sync(account: *const c_void,
    authority: *const u8, authority_len: usize, extras: *const c_void) -> *mut c_void {
    let result = (|| {
        let account = if account.is_null() { None } else {
            Some(crate::native_account_framework_values::AccountObject::sync_value(account)?)
        };
        let authority = if authority.is_null() { None } else {
            Some(std::str::from_utf8(std::slice::from_raw_parts(authority, authority_len))
                .map_err(CallbackFailure::new)?)
        };
        let extras = if extras.is_null() { None } else {
            let object = crate::native_bundle_object::BundleReference::from_owner_reference(extras);
            let mut parcel = binder::binder_impl::Parcel::new();
            object.write_to_parcel(&mut parcel.borrowed(), 0)?;
            parcel.borrowed_ref().set_data_position(0).map_err(|status|
                native_binder_failure_sdk::status_to_callback_failure(status.into()))?;
            Some(Bundle::read_original_body(parcel.borrowed_ref())?)
        };
        super::sync_adapter::request_sync(account.as_ref(), authority, extras.as_ref(), ||
            crate::native_activity_thread_current_abi::current_package_name()
                .map(|name| String::from_utf16_lossy(&name)))
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn account_view(object: &Arc<Account>, name: &[u16], kind: &[u16]) -> AccountView {
    AccountView { object: ObjectReference { data: Arc::as_ptr(object).cast(), retain: retain_account, release: release_account },
        name: name.as_ptr(), name_length: name.len(), account_type: kind.as_ptr(), type_length: kind.len() }
}
// API: M:android.content.AbstractThreadedSyncAdapter#onPerformSync(android.accounts.Account,android.os.Bundle,String,android.content.ContentProviderClient,android.content.SyncResult)
unsafe extern "C" fn retain_account(data: *const c_void) { Arc::increment_strong_count(data.cast::<Account>()); }
// API: M:android.content.AbstractThreadedSyncAdapter#onPerformSync(android.accounts.Account,android.os.Bundle,String,android.content.ContentProviderClient,android.content.SyncResult)
unsafe extern "C" fn release_account(data: *const c_void) { drop(Arc::from_raw(data.cast::<Account>())); }
// API: M:android.content.AbstractThreadedSyncAdapter#onPerformSync(android.accounts.Account,android.os.Bundle,String,android.content.ContentProviderClient,android.content.SyncResult)
unsafe extern "C" fn retain_bundle(data: *const c_void) { Arc::increment_strong_count(data.cast::<Bundle>()); }
// API: M:android.content.AbstractThreadedSyncAdapter#onPerformSync(android.accounts.Account,android.os.Bundle,String,android.content.ContentProviderClient,android.content.SyncResult)
unsafe extern "C" fn release_bundle(data: *const c_void) { drop(Arc::from_raw(data.cast::<Bundle>())); }
fn bundle_view(bundle: &Arc<Bundle>) -> ObjectReference {
    ObjectReference { data: Arc::as_ptr(bundle).cast(), retain: retain_bundle, release: release_bundle }
}
fn result_view(value: &sync_types::SyncResult) -> SyncResult {
    SyncResult { already_in_progress: value.sync_already_in_progress, too_many_deletions: value.too_many_deletions,
        too_many_retries: value.too_many_retries, database_error: value.database_error, full_sync_requested: value.full_sync_requested,
        partial_sync_unavailable: value.partial_sync_unavailable, more_records_to_get: value.more_records_to_get,
        delay_until: value.delay_until, stats: SyncStats { auth: value.stats.num_auth_exceptions, io: value.stats.num_io_exceptions,
            parse: value.stats.num_parse_exceptions, conflict: value.stats.num_conflict_detected_exceptions,
            inserts: value.stats.num_inserts, updates: value.stats.num_updates, deletes: value.stats.num_deletes,
            entries: value.stats.num_entries, skipped: value.stats.num_skipped_entries } }
}
fn update_result(value: SyncResult, result: &mut sync_types::SyncResult) {
    result.sync_already_in_progress = value.already_in_progress; result.too_many_deletions = value.too_many_deletions;
    result.too_many_retries = value.too_many_retries; result.database_error = value.database_error;
    result.full_sync_requested = value.full_sync_requested; result.partial_sync_unavailable = value.partial_sync_unavailable;
    result.more_records_to_get = value.more_records_to_get; result.delay_until = value.delay_until;
    result.stats = sync_types::SyncStats { num_auth_exceptions: value.stats.auth, num_io_exceptions: value.stats.io,
        num_parse_exceptions: value.stats.parse, num_conflict_detected_exceptions: value.stats.conflict,
        num_inserts: value.stats.inserts, num_updates: value.stats.updates, num_deletes: value.stats.deletes,
        num_entries: value.stats.entries, num_skipped_entries: value.stats.skipped };
}
impl ThreadedSyncCallbacks for Callbacks {
    fn on_perform_sync(&self, account: &Arc<Account>, extras: &Arc<Bundle>, authority: &str,
        provider: &crate::native_content_runtime::ProviderLeaseClient, result: &mut sync_types::SyncResult) -> Result<(), CallbackFailure> {
        let name: Vec<u16> = account.name.to_utf16_vec();
        let kind: Vec<u16> = account.account_type.to_utf16_vec();
        let account = account_view(account, &name, &kind); let extras = bundle_view(extras);
        let authority: Vec<u16> = authority.to_utf16_vec(); let provider = provider.as_c_reference();
        let mut fields = result_view(result);
        let outcome = unsafe { (self.0.perform)(self.0.object.data, &account, &extras, authority.as_ptr(), authority.len(), &provider, &mut fields) };
        update_result(fields, result); complete(outcome)
    }
    fn on_security_exception(&self, account: &Arc<Account>, extras: &Arc<Bundle>, authority: &str,
        result: &mut sync_types::SyncResult) -> Result<(), CallbackFailure> {
        let name: Vec<u16> = account.name.to_utf16_vec();
        let kind: Vec<u16> = account.account_type.to_utf16_vec();
        let account = account_view(account, &name, &kind); let extras = bundle_view(extras);
        let authority: Vec<u16> = authority.to_utf16_vec(); let mut fields = result_view(result);
        let outcome = unsafe { (self.0.security)(self.0.object.data, &account, &extras, authority.as_ptr(), authority.len(), &mut fields) };
        update_result(fields, result); complete(outcome)
    }
    fn on_unsyncable_account(&self) -> Result<bool, CallbackFailure> {
        let mut ready = true; complete(unsafe { (self.0.unsyncable)(self.0.object.data, &mut ready) })?; Ok(ready)
    }
    fn on_sync_canceled(&self) -> Option<Result<(), CallbackFailure>> {
        let outcome = unsafe { (self.0.canceled)(self.0.object.data, std::ptr::null()) };
        outcome.overridden.then(|| complete(outcome.failure))
    }
    fn on_sync_canceled_thread(&self, thread: &native_thread_client::Thread) -> Option<Result<(), CallbackFailure>> {
        let outcome = unsafe { (self.0.canceled)(self.0.object.data, thread.as_ptr()) };
        outcome.overridden.then(|| complete(outcome.failure))
    }
}
// API: C:android.content.AbstractThreadedSyncAdapter#<init>(android.content.Context,boolean), C:android.content.AbstractThreadedSyncAdapter#<init>(android.content.Context,boolean,boolean)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<AbstractThreadedSyncAdapter>()); }
// API: C:android.content.AbstractThreadedSyncAdapter#<init>(android.content.Context,boolean), C:android.content.AbstractThreadedSyncAdapter#<init>(android.content.Context,boolean,boolean)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<AbstractThreadedSyncAdapter>())); }
// API: M:android.content.AbstractThreadedSyncAdapter#getContext()
unsafe extern "C" fn get_context(data: *const c_void, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const native_application_abi::Context)) {
    receive(output, (*data.cast::<AbstractThreadedSyncAdapter>()).context().map_or(std::ptr::null(), |context| context));
}
extern "C" { fn AIBinder_incStrong(binder: *mut AIBinder); }
// API: M:android.content.AbstractThreadedSyncAdapter#getSyncAdapterBinder()
unsafe extern "C" fn get_binder(data: *const c_void) -> *mut AIBinder {
    let mut binder = (*data.cast::<AbstractThreadedSyncAdapter>()).binder();
    let raw = binder.as_native_mut(); AIBinder_incStrong(raw); raw
}
fn reference(data: *const c_void) -> AdapterReference {
    AdapterReference { object: ObjectReference { data, retain, release }, context: get_context, binder: get_binder }
}
/// Same nullable Context and same APP override lease; no Context dereference or worker at construction.
///
/// # Safety
/// A non-null `context` must point to a live Context for this call. The callback reference
/// must denote a live owner, and its thread-safe operations must remain resident until all
/// references retained by the adapter have been released. Callback argument spans are borrowed;
/// non-null callback failures transfer one owned CallbackFailure to the Framework.
// API: C:android.content.AbstractThreadedSyncAdapter#<init>(android.content.Context,boolean), C:android.content.AbstractThreadedSyncAdapter#<init>(android.content.Context,boolean,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_abstract_threaded_sync_adapter_sdk_new(context: *const native_application_abi::Context,
    auto_initialize: bool, parallel: bool, callbacks: AdapterCallbacks) -> Construction {
    (callbacks.object.retain)(callbacks.object.data);
    match AbstractThreadedSyncAdapter::new(context.as_ref().cloned(), auto_initialize, parallel, Arc::new(Callbacks(callbacks))) {
        Ok(owner) => Construction { reference: reference(Arc::into_raw(owner).cast()), failure: std::ptr::null_mut() },
        Err(error) => Construction { reference: reference(std::ptr::null()), failure: error.into_owned_handle() },
    }
}
