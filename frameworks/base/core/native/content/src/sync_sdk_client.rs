// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure AbstractThreadedSyncAdapter API projection. The Framework owns the Stub, thread
//! map, provider acquisition and sync lifecycle; this client owns only API/override leases.

#[cfg(not(native_framework_libcore))]
extern crate self as native_sync_adapter_sdk;

use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};
use binder::{SpIBinder, unstable_api::{AIBinder, new_spibinder}};

/// Opaque original object reference with producer-resident retain and release operations.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ObjectReference {
    /// Original producer-owned object; clients never interpret its Rust layout.
    pub data: *const c_void,
    /// Acquires one independent reference to the same original object.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Releases one previously acquired original object reference.
    pub release: unsafe extern "C" fn(*const c_void),
}
/// One retained original object lease, released through the same producer on Drop.
pub struct ObjectLease(ObjectReference);
unsafe impl Send for ObjectLease {}
unsafe impl Sync for ObjectLease {}
impl ObjectLease {
    /// Retains the original object without extending any separately borrowed argument spans.
    ///
    /// # Safety
    /// The reference denotes a live producer object, and its operations remain resident until
    /// this lease and every clone have been released.
    pub unsafe fn borrow(reference: ObjectReference) -> Self { (reference.retain)(reference.data); Self(reference) }
    /// Borrows this lease's object reference; its operations do not transfer ownership.
    pub fn reference(&self) -> ObjectReference { self.0 }
}
impl Clone for ObjectLease { fn clone(&self) -> Self { unsafe { Self::borrow(self.0) } } }
impl Drop for ObjectLease { fn drop(&mut self) { unsafe { (self.0.release)(self.0.data); } } }
/// Borrowed Account fields for one synchronous callback, with the same original object lease.
/// Retaining `object` does not retain these independently borrowed UTF-16 spans.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AccountView {
    /// Reference to the same original Account passed to the worker callback.
    pub object: ObjectReference,
    /// Borrowed original name's UTF-16 units, valid during the synchronous callback.
    pub name: *const u16,
    /// Number of UTF-16 units in the borrowed name.
    pub name_length: usize,
    /// Borrowed original account type's UTF-16 units, valid during the callback.
    pub account_type: *const u16,
    /// Number of UTF-16 units in the borrowed account type.
    pub type_length: usize
}
impl AccountView {
    /// Borrows the original name's UTF-16 units without decoding or normalization.
    ///
    /// # Safety
    /// The producing callback's name buffer remains live and readable for `name_length`
    /// units for the entire use of the returned slice.
    pub unsafe fn name(&self) -> &[u16] { if self.name_length == 0 { &[] } else { std::slice::from_raw_parts(self.name, self.name_length) } }
    /// Borrows the original account type's UTF-16 units without decoding or normalization.
    ///
    /// # Safety
    /// The producing callback's type buffer remains live and readable for `type_length`
    /// units for the entire use of the returned slice.
    pub unsafe fn account_type(&self) -> &[u16] { if self.type_length == 0 { &[] } else { std::slice::from_raw_parts(self.account_type, self.type_length) } }
}
/// Stable projection of the original mutable SyncStats fields used by the adapter result.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SyncStats {
    /// Original authentication-exception count.
    pub auth: i64,
    /// Original I/O-exception count.
    pub io: i64,
    /// Original parse-exception count.
    pub parse: i64,
    /// Original conflict-detection exception count.
    pub conflict: i64,
    /// Original inserted-record count.
    pub inserts: i64,
    /// Original updated-record count.
    pub updates: i64,
    /// Original deleted-record count.
    pub deletes: i64,
    /// Original processed-entry count.
    pub entries: i64,
    /// Original skipped-entry count.
    pub skipped: i64
}
/// Synchronous mutable projection of the original SyncResult and its embedded statistics.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SyncResult {
    /// Original indication that an equivalent sync is already running.
    pub already_in_progress: bool,
    /// Original excessive-deletion indication.
    pub too_many_deletions: bool,
    /// Original excessive-retry indication.
    pub too_many_retries: bool,
    /// Original database-error indication.
    pub database_error: bool,
    /// Original request to schedule a full sync after this completion.
    pub full_sync_requested: bool,
    /// Original indication that partial sync is unavailable.
    pub partial_sync_unavailable: bool,
    /// Original indication that more records remain to be fetched.
    pub more_records_to_get: bool,
    /// Original wall-clock delay-until value, in seconds.
    pub delay_until: i64,
    /// Original statistics updated by the same synchronous callback.
    pub stats: SyncStats
}
/// Result of selecting an APP cancellation override versus the original base method.
#[repr(C)]
pub struct CancelResult {
    /// True only when the APP supplied the selected virtual cancellation implementation.
    pub overridden: bool,
    /// Null on success; otherwise transfers the override's original owned CallbackFailure.
    pub failure: *mut c_void
}
/// APP override table retained by the same original Framework adapter instance.
/// Arguments are synchronous borrows; non-null failures transfer one original owned lease.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AdapterCallbacks {
    /// Original callback owner and the resident operations protecting its lifetime.
    pub object: ObjectReference,
    // API: M:android.content.AbstractThreadedSyncAdapter#onPerformSync(android.accounts.Account,android.os.Bundle,String,android.content.ContentProviderClient,android.content.SyncResult)
    /// Invokes the original perform override with the same Account, Bundle, provider and result.
    pub perform: unsafe extern "C" fn(*const c_void, *const AccountView, *const ObjectReference,
        *const u16, usize, *const native_content_resolver_abi::Provider, *mut SyncResult) -> *mut c_void,
    // API: M:android.content.AbstractThreadedSyncAdapter#onSecurityException(android.accounts.Account,android.os.Bundle,String,android.content.SyncResult)
    /// Invokes the original security override at its caught-SecurityException callback point.
    pub security: unsafe extern "C" fn(*const c_void, *const AccountView, *const ObjectReference,
        *const u16, usize, *mut SyncResult) -> *mut c_void,
    // API: M:android.content.AbstractThreadedSyncAdapter#onUnsyncableAccount()
    /// Writes the original unsyncable-account result or transfers the same callback failure.
    pub unsyncable: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
    // API: M:android.content.AbstractThreadedSyncAdapter#onSyncCanceled(), M:android.content.AbstractThreadedSyncAdapter#onSyncCanceled(Thread)
    /// Selects the no-argument override for null Thread, otherwise the original Thread override.
    pub canceled: unsafe extern "C" fn(*const c_void, *const c_void) -> CancelResult,
}
/// Owned reference to one original adapter instance and its public getter operations.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AdapterReference {
    /// Original adapter object with independent retain/release operations.
    pub object: ObjectReference,
    // API: M:android.content.AbstractThreadedSyncAdapter#getContext()
    /// Delivers the same nullable Context as a synchronous borrow under this adapter lease.
    pub context: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const native_application_abi::Context)),
    // API: M:android.content.AbstractThreadedSyncAdapter#getSyncAdapterBinder()
    /// Returns one retained AIBinder reference to the same original adapter Stub.
    pub binder: unsafe extern "C" fn(*const c_void) -> *mut AIBinder,
}
/// Original constructor completion: either an owned adapter or an owned failure, never both.
#[repr(C)]
pub struct Construction {
    /// Owned adapter reference on success; unused when failure is non-null.
    pub reference: AdapterReference,
    /// Null on success; otherwise transfers the original constructor's CallbackFailure.
    pub failure: *mut c_void
}
extern "C" {
    fn native_abstract_threaded_sync_adapter_sdk_new(context: *const native_application_abi::Context,
        auto_initialize: bool, parallel: bool, callbacks: AdapterCallbacks) -> Construction;
}
/// Actual APP overrides called through the original Framework adapter's lifecycle.
pub trait SyncAdapterCallbacks: Send + Sync + 'static {
    /// Performs one original sync with synchronously borrowed arguments and mutable result.
    fn on_perform_sync(&self, account: &AccountView, extras: ObjectReference, authority: &[u16],
        provider: &native_content_resolver_abi::Provider, result: &mut SyncResult) -> Result<(), CallbackFailure>;
    /// Original security callback; the inherited base implementation has no effect.
    fn on_security_exception(&self, _account: &AccountView, _extras: ObjectReference,
        _authority: &[u16], _result: &mut SyncResult) -> Result<(), CallbackFailure> { Ok(()) }
    /// Returns the original unsyncable-account decision; the inherited base returns true.
    fn on_unsyncable_account(&self) -> Result<bool, CallbackFailure> { Ok(true) }
    /// None selects the original base method at its original virtual-call point.
    fn on_sync_canceled(&self) -> Option<Result<(), CallbackFailure>> { None }
    /// Thread-specific cancellation override; None selects the original base method.
    fn on_sync_canceled_thread(&self, _thread: &native_thread_client::Thread) -> Option<Result<(), CallbackFailure>> { None }
}
struct Callbacks(Arc<dyn SyncAdapterCallbacks>);
fn transfer(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: C:android.content.AbstractThreadedSyncAdapter#<init>(android.content.Context,boolean), C:android.content.AbstractThreadedSyncAdapter#<init>(android.content.Context,boolean,boolean)
unsafe extern "C" fn retain_callbacks(data: *const c_void) { Arc::increment_strong_count(data.cast::<Callbacks>()); }
// API: C:android.content.AbstractThreadedSyncAdapter#<init>(android.content.Context,boolean), C:android.content.AbstractThreadedSyncAdapter#<init>(android.content.Context,boolean,boolean)
unsafe extern "C" fn release_callbacks(data: *const c_void) { drop(Arc::from_raw(data.cast::<Callbacks>())); }
// API: M:android.content.AbstractThreadedSyncAdapter#onPerformSync(android.accounts.Account,android.os.Bundle,String,android.content.ContentProviderClient,android.content.SyncResult)
unsafe extern "C" fn perform(data: *const c_void, account: *const AccountView, extras: *const ObjectReference,
    authority: *const u16, length: usize, provider: *const native_content_resolver_abi::Provider, result: *mut SyncResult) -> *mut c_void {
    transfer((*data.cast::<Callbacks>()).0.on_perform_sync(&*account, *extras,
        if length == 0 { &[] } else { std::slice::from_raw_parts(authority, length) }, &*provider, &mut *result))
}
// API: M:android.content.AbstractThreadedSyncAdapter#onSecurityException(android.accounts.Account,android.os.Bundle,String,android.content.SyncResult)
unsafe extern "C" fn security(data: *const c_void, account: *const AccountView, extras: *const ObjectReference,
    authority: *const u16, length: usize, result: *mut SyncResult) -> *mut c_void {
    transfer((*data.cast::<Callbacks>()).0.on_security_exception(&*account, *extras,
        if length == 0 { &[] } else { std::slice::from_raw_parts(authority, length) }, &mut *result))
}
// API: M:android.content.AbstractThreadedSyncAdapter#onUnsyncableAccount()
unsafe extern "C" fn unsyncable(data: *const c_void, ready: *mut bool) -> *mut c_void {
    match (*data.cast::<Callbacks>()).0.on_unsyncable_account() {
        Ok(value) => { ready.write(value); std::ptr::null_mut() }, Err(error) => error.into_owned_handle(),
    }
}
// API: M:android.content.AbstractThreadedSyncAdapter#onSyncCanceled(), M:android.content.AbstractThreadedSyncAdapter#onSyncCanceled(Thread)
unsafe extern "C" fn canceled(data: *const c_void, thread: *const c_void) -> CancelResult {
    let callback = &(*data.cast::<Callbacks>()).0;
    let result = if thread.is_null() { callback.on_sync_canceled() }
        else { callback.on_sync_canceled_thread(&native_thread_client::Thread::acquire(thread)) };
    CancelResult { overridden: result.is_some(), failure: result.map_or(std::ptr::null_mut(), transfer) }
}
/// One original class instance. Drop releases its original object, not a fabricated unbind.
pub struct AbstractThreadedSyncAdapter(AdapterReference);
unsafe impl Send for AbstractThreadedSyncAdapter {}
unsafe impl Sync for AbstractThreadedSyncAdapter {}
impl AbstractThreadedSyncAdapter {
    /// Constructs the original class with the same nullable Context and retained APP overrides.
    /// Construction does not dereference Context, start a worker or fabricate a Service.
    pub fn new(context: Option<&native_application_abi::Context>, auto_initialize: bool,
        parallel: bool, callbacks: Arc<dyn SyncAdapterCallbacks>) -> Result<Self, CallbackFailure> {
        let data = Arc::into_raw(Arc::new(Callbacks(callbacks))).cast();
        let callbacks = AdapterCallbacks { object: ObjectReference { data, retain: retain_callbacks, release: release_callbacks },
            perform, security, unsyncable, canceled };
        let result = unsafe { native_abstract_threaded_sync_adapter_sdk_new(
            context.map_or(std::ptr::null(), |context| context), auto_initialize, parallel, callbacks) };
        unsafe { release_callbacks(data); }
        if result.failure.is_null() { Ok(Self(result.reference)) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(result.failure) }) }
    }
    /// Returns a retained projection of the same nullable Context supplied to construction.
    pub fn context(&self) -> Option<native_application_abi::Context> {
        // API: M:android.content.AbstractThreadedSyncAdapter#getContext()
        unsafe extern "C" fn receive(data: *mut c_void, context: *const native_application_abi::Context) {
            *data.cast::<Option<native_application_abi::Context>>() = context.as_ref().cloned();
        }
        let mut context = None;
        unsafe { (self.0.context)(self.0.object.data, (&mut context as *mut Option<native_application_abi::Context>).cast(), receive); }
        context
    }
    /// Returns the same original ISyncAdapter Stub with one retained Binder reference.
    pub fn binder(&self) -> SpIBinder {
        unsafe { new_spibinder((self.0.binder)(self.0.object.data)) }.expect("retained original ISyncAdapter Stub")
    }
}
impl Clone for AbstractThreadedSyncAdapter { fn clone(&self) -> Self {
    unsafe { (self.0.object.retain)(self.0.object.data); } Self(self.0)
} }
impl Drop for AbstractThreadedSyncAdapter { fn drop(&mut self) { unsafe { (self.0.object.release)(self.0.object.data); } } }
