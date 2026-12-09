// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original Framework ContentResolver Sync calls and ISync* endpoints. The same content
//! service cache and owner-specific Binder are used; no Storage shortcut or account authority.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[cfg(native_framework_libcore)]
use crate::{native_event_log_client, native_process_uid, native_trace_client};
#[cfg(native_framework_libcore)]
use crate::native_system_clock_client;
#[cfg(native_framework_libcore)]
use crate::native_build_time;

use crate::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_content_runtime::sync_types::{self, SyncRequest};
use crate::native_account_framework_values::Account;
use crate::native_bundle::Bundle;
use native_handler_runtime::CallbackFailure;
use native_content_aidl::aidl::android::content::nativecontent::INativeContentService::INativeContentService;
use binder::{SpIBinder, Strong, Interface, BinderFeatures};
use std::sync::{Arc, Mutex};
use native_content_aidl::aidl::android::content::nativecontent::{
    INativeSyncAdapter::{BnNativeSyncAdapter, INativeSyncAdapter},
    INativeSyncContext::{BnNativeSyncContext, INativeSyncContext},
    INativeSyncAdapterUnsyncableAccountCallback::{BnNativeSyncAdapterUnsyncableAccountCallback,
        INativeSyncAdapterUnsyncableAccountCallback}, NativeSyncResult::NativeSyncResult};
type Result<T> = std::result::Result<T, CallbackFailure>;
extern "C" {
    fn native_content_resolver_get_service(failure: *mut *mut std::ffi::c_void)
        -> *mut binder::unstable_api::AIBinder;
}
fn service() -> Result<Strong<dyn INativeContentService>> {
    let mut failure = std::ptr::null_mut();
    let raw = unsafe { native_content_resolver_get_service(&mut failure) };
    if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
    let binder: SpIBinder = unsafe { binder::unstable_api::new_spibinder(raw) }
        .expect("original service accessor returned success and a retained Binder");
    binder.into_interface::<dyn INativeContentService>().map_err(|error|
        native_binder_failure_sdk::status_to_callback_failure(binder::Status::from(error)))
}
fn ipc<T>(result: binder::Result<T>) -> Result<T> {
    result.map_err(|status| {
        let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
            native_binder_death::remote_exception::rethrow_from_system_server(status)
        } else { status };
        native_binder_failure_sdk::status_to_callback_failure(status)
    })
}
fn user() -> i32 { native_process_uid::my_uid() / 100_000 }
pub fn get_is_syncable_as_user(account: Option<&Account>, authority: Option<&str>, user: i32) -> Result<i32> {
    let account = account.map(sync_types::account_to_wire); let authority = authority.map(|value| sync_types::text(Some(value)));
    ipc(service()?.r#getIsSyncableAsUser(account.as_ref(), authority.as_ref(), user))
}
pub fn get_is_syncable(account: Option<&Account>, authority: Option<&str>) -> Result<i32> {
    get_is_syncable_as_user(account, authority, user())
}
pub fn set_is_syncable_as_user(account: Option<&Account>, authority: Option<&str>, value: i32, user: i32) -> Result<()> {
    let account = account.map(sync_types::account_to_wire); let authority = authority.map(|value| sync_types::text(Some(value)));
    ipc(service()?.r#setIsSyncableAsUser(account.as_ref(), authority.as_ref(), value, user))
}
pub fn set_is_syncable(account: Option<&Account>, authority: Option<&str>, value: i32) -> Result<()> {
    set_is_syncable_as_user(account, authority, value, user())
}
pub fn get_sync_automatically_as_user(account: Option<&Account>, authority: Option<&str>, user: i32) -> Result<bool> {
    let account = account.map(sync_types::account_to_wire); let authority = authority.map(|value| sync_types::text(Some(value)));
    ipc(service()?.r#getSyncAutomaticallyAsUser(account.as_ref(), authority.as_ref(), user))
}
pub fn set_sync_automatically_as_user(account: Option<&Account>, authority: Option<&str>, enabled: bool, user: i32) -> Result<()> {
    let account = account.map(sync_types::account_to_wire); let authority = authority.map(|value| sync_types::text(Some(value)));
    ipc(service()?.r#setSyncAutomaticallyAsUser(account.as_ref(), authority.as_ref(), enabled, user))
}
pub fn request_sync_as_user(request: &SyncRequest, user: i32,
    read_current_package: impl FnOnce() -> Option<String>) -> Result<()> {
    let request = request.to_wire()?;
    let service = service()?;
    // Java evaluates the getContentService receiver before currentPackageName's argument.
    // The same ActivityThread owner is read here, not when a request/Context was constructed.
    let current_package = read_current_package();
    ipc(service.r#syncAsUser(&request, user, current_package.as_deref()))
}
pub fn request_sync(account: Option<&Account>, authority: Option<&str>, extras: Option<&Bundle>,
    read_current_package: impl FnOnce() -> Option<String>) -> Result<()> {
    let extras = extras.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
        &"Must specify extras.".to_utf16_vec())))?;
    sync_types::validate_sync_extras(Some(extras))?;
    let request = SyncRequest { account: account.cloned(), authority: authority.map(str::to_owned),
        extras: Some(extras.shallow_copy().map_err(|error| native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(error)))?), is_periodic: false, run_time_seconds: 0, flex_time_seconds: 0 };
    request_sync_as_user(&request, user(), read_current_package)
}
pub fn cancel_sync_as_user(account: Option<&Account>, authority: Option<&str>, user: i32) -> Result<()> {
    let account = account.map(sync_types::account_to_wire); let authority = authority.map(|value| sync_types::text(Some(value)));
    ipc(service()?.r#cancelSyncAsUser(account.as_ref(), authority.as_ref(), user))
}
pub fn cancel_request(request: &SyncRequest) -> Result<()> { ipc(service()?.r#cancelRequest(&request.to_wire()?)) }
pub fn add_periodic_sync(account: Option<&Account>, authority: Option<&str>, extras: Option<&Bundle>, period: i64) -> Result<()> {
    sync_types::validate_sync_extras(extras)?;
    let extras = extras.expect("validated non-null extras");
    for key in ["force", "do_not_retry", "ignore_backoff", "ignore_settings", "initialize", "expedited", "schedule_as_expedited_job"] {
        if extras.sync_get_boolean(key, false).map_err(CallbackFailure::new)? {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"illegal extras were set".to_utf16_vec())));
        }
    }
    let account = account.map(sync_types::account_to_wire); let authority = authority.map(|value| sync_types::text(Some(value)));
    let extras: Vec<_> = sync_types::extras_to_wire(extras)?.into_iter().map(Some).collect();
    ipc(service()?.r#addPeriodicSync(account.as_ref(), authority.as_ref(), Some(&extras), period))
}
pub fn remove_periodic_sync(account: Option<&Account>, authority: Option<&str>, extras: Option<&Bundle>) -> Result<()> {
    sync_types::validate_sync_extras(extras)?;
    let account = account.map(sync_types::account_to_wire); let authority = authority.map(|value| sync_types::text(Some(value)));
    let extras: Vec<_> = sync_types::extras_to_wire(extras.expect("validated non-null extras"))?
        .into_iter().map(Some).collect();
    ipc(service()?.r#removePeriodicSync(account.as_ref(), authority.as_ref(), Some(&extras)))
}
pub fn get_periodic_syncs(account: Option<&Account>, authority: Option<&str>) -> Result<Vec<SyncRequest>> {
    let account = account.map(sync_types::account_to_wire); let authority = authority.map(|value| sync_types::text(Some(value)));
    ipc(service()?.r#getPeriodicSyncs(account.as_ref(), authority.as_ref()))?.iter()
        .map(SyncRequest::from_wire).collect()
}

/// Checked Remote classification is supplied by the original Framework Binder owner, never
/// inferred from a StatusCode. Local Runtime/Error failures retain the same owned lease.
pub struct SyncAdapterFailure { pub original: CallbackFailure, pub remote: bool }
impl SyncAdapterFailure {
    fn from_status(status: binder::Status) -> Self {
        let remote = native_binder_death::is_remote_aidl_exception_status(&status);
        Self { original: native_binder_failure_sdk::status_to_callback_failure(status), remote }
    }
}
#[derive(Clone)]
enum SyncAdapterEndpoint { Local(Strong<dyn INativeSyncAdapter>), Proxy(SpIBinder) }
#[derive(Clone)]
pub struct SyncAdapter(SyncAdapterEndpoint);
impl SyncAdapter {
    pub fn from_binder(endpoint: SpIBinder) -> std::result::Result<Self, SyncAdapterFailure> {
        // queryLocalInterface equivalence: inspect only the local Binder class, never
        // associateClass (which issues a remote getInterfaceDescriptor transaction).
        match binder::binder_impl::Binder::<BnNativeSyncAdapter>::try_from(endpoint.clone()) {
            Ok(local) => Ok(Self(SyncAdapterEndpoint::Local(Strong::<dyn INativeSyncAdapter>::new(Box::new(local))))),
            Err(_) => Ok(Self(SyncAdapterEndpoint::Proxy(endpoint))),
        }
    }
    pub fn as_binder(&self) -> SpIBinder {
        match &self.0 { SyncAdapterEndpoint::Local(local) => local.as_binder(),
            SyncAdapterEndpoint::Proxy(endpoint) => endpoint.clone() }
    }
    fn transact(&self, code: u32, write: impl FnOnce(binder::binder_impl::BorrowedParcel<'_>)
        -> binder::Result<()>) -> std::result::Result<(), SyncAdapterFailure> {
        let endpoint = self.as_binder();
        let descriptor: Vec<u16> = "android.content.nativecontent.INativeSyncAdapter".to_utf16_vec();
        native_binder_death::proxy::transact_with_descriptor_typed(&endpoint, &descriptor,
            binder::binder_impl::FIRST_CALL_TRANSACTION + code, binder::binder_impl::FLAG_ONEWAY,
            false, write).map(|_| ()).map_err(SyncAdapterFailure::from_status)
    }
    pub fn start_sync(&self, context: &Strong<dyn INativeSyncContext>, authority: &str,
        account: &Account, extras: &Bundle) -> std::result::Result<(), SyncAdapterFailure> {
        let authority = sync_types::text(Some(authority)); let account = sync_types::account_to_wire(account);
        let extras = sync_types::extras_to_wire(extras).map_err(|original| SyncAdapterFailure { original, remote: false })?;
        match &self.0 {
            SyncAdapterEndpoint::Local(local) => local.r#startSync(context, &authority, &account, &extras)
                .map_err(SyncAdapterFailure::from_status),
            SyncAdapterEndpoint::Proxy(_) => self.transact(1, |mut parcel| {
                parcel.write(context)?; parcel.write(&authority)?;
                parcel.write(&account)?; parcel.write(&extras)?; Ok(())
            }),
        }
    }
    pub fn cancel_sync(&self, context: &Strong<dyn INativeSyncContext>) -> std::result::Result<(), SyncAdapterFailure> {
        match &self.0 {
            SyncAdapterEndpoint::Local(local) => local.r#cancelSync(context).map_err(SyncAdapterFailure::from_status),
            SyncAdapterEndpoint::Proxy(_) => self.transact(2, |mut parcel| parcel.write(context).map_err(binder::Status::from)),
        }
    }
    pub fn on_unsyncable_account(&self, callback: Arc<dyn Fn(bool) -> Result<()> + Send + Sync>)
        -> std::result::Result<(), SyncAdapterFailure> {
        let callback = BnNativeSyncAdapterUnsyncableAccountCallback::new_binder(UnsyncableCallback(callback), BinderFeatures::default());
        match &self.0 {
            SyncAdapterEndpoint::Local(local) => local.r#onUnsyncableAccount(&callback).map_err(SyncAdapterFailure::from_status),
            SyncAdapterEndpoint::Proxy(_) => self.transact(0, |mut parcel| parcel.write(&callback).map_err(binder::Status::from)),
        }
    }
}
struct UnsyncableCallback(Arc<dyn Fn(bool) -> Result<()> + Send + Sync>);
impl Interface for UnsyncableCallback {}
impl INativeSyncAdapterUnsyncableAccountCallback for UnsyncableCallback {
    fn r#onUnsyncableAccountDone(&self, ready: bool) -> binder::Result<()> {
        (self.0)(ready).map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
}
pub trait SyncContextCallbacks: Send + Sync {
    fn send_heartbeat(&self) -> Result<()>;
    fn on_finished(&self, result: Option<sync_types::SyncResult>) -> Result<()>;
}
struct ContextEndpoint(Arc<dyn SyncContextCallbacks>);
impl Interface for ContextEndpoint {}
impl INativeSyncContext for ContextEndpoint {
    fn r#sendHeartbeat(&self) -> binder::Result<()> {
        self.0.send_heartbeat().map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
    fn r#onFinished(&self, result: Option<&NativeSyncResult>) -> binder::Result<()> {
        self.0.on_finished(result.map(sync_types::SyncResult::from_wire))
            .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
}
pub fn sync_context_endpoint(callbacks: Arc<dyn SyncContextCallbacks>) -> Strong<dyn INativeSyncContext> {
    BnNativeSyncContext::new_binder(ContextEndpoint(callbacks), BinderFeatures::default())
}

/// Original Framework SyncContext: one ISyncContext identity, with its own heartbeat field.
pub struct SyncContext { endpoint: Option<Strong<dyn INativeSyncContext>>, last_heartbeat: Mutex<i64> }
impl SyncContext {
    pub fn new(endpoint: Option<Strong<dyn INativeSyncContext>>) -> Self {
        Self { endpoint, last_heartbeat: Mutex::new(0) }
    }
    pub fn as_binder(&self) -> Option<SpIBinder> { self.endpoint.as_ref().map(|endpoint| endpoint.as_binder()) }
    pub fn set_status_text(&self, _message: Option<&str>) -> Result<()> {
        let now = native_system_clock_client::elapsed_realtime();
        { let mut last = self.last_heartbeat.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if now < last.wrapping_add(1000) { return Ok(()); } *last = now; }
        self.endpoint.as_ref().map_or(Ok(()), |endpoint| ignore_remote(endpoint.r#sendHeartbeat()))
    }
    pub fn on_finished(&self, result: Option<&sync_types::SyncResult>) -> Result<()> {
        self.endpoint.as_ref().map_or(Ok(()), |endpoint| {
            let result = result.map(sync_types::SyncResult::to_wire);
            ignore_remote(endpoint.r#onFinished(result.as_ref()))
        })
    }
}
fn ignore_remote(result: binder::Result<()>) -> Result<()> {
    match result { Ok(()) => Ok(()), Err(error) => {
        let error = SyncAdapterFailure::from_status(error);
        if error.remote { Ok(()) } else { Err(error.original) }
    } }
}

/// Actual APP overrides of the original Framework class. None means the original base
/// implementation; it is not an invented successful callback or alternate adapter state.
pub trait ThreadedSyncCallbacks: Send + Sync {
    fn on_perform_sync(&self, account: &Arc<Account>, extras: &Arc<Bundle>, authority: &str,
        provider: &crate::native_content_runtime::ProviderLeaseClient, result: &mut sync_types::SyncResult) -> Result<()>;
    fn on_security_exception(&self, _account: &Arc<Account>, _extras: &Arc<Bundle>, _authority: &str,
        _result: &mut sync_types::SyncResult) -> Result<()> { Ok(()) }
    fn on_unsyncable_account(&self) -> Result<bool> { Ok(true) }
    fn on_sync_canceled(&self) -> Option<Result<()>> { None }
    fn on_sync_canceled_thread(&self, _thread: &native_thread_client::Thread) -> Option<Result<()>> { None }
}

pub struct AbstractThreadedSyncAdapter {
    state: Arc<ThreadedState>, endpoint: Strong<dyn INativeSyncAdapter>,
}
struct ThreadedState {
    context: Option<native_application_abi::Context>, callbacks: Arc<dyn ThreadedSyncCallbacks>,
    auto_initialize: bool, parallel: bool, starts: std::sync::atomic::AtomicI32,
    threads_monitor: native_monitor_client::Monitor,
    threads: Mutex<Vec<(Option<Account>, SyncThreadEntry)>>,
}
struct SyncThreadEntry { thread: native_thread_client::Thread, worker: Arc<SyncWorker> }
// The Stub retains the same original fields; those fields do not retain the Stub. This
// folds Java's inner-class back-edge without losing the Binder-held class lifetime.
struct ThreadedEndpoint(Arc<ThreadedState>);
impl Interface for ThreadedEndpoint {}
impl INativeSyncAdapter for ThreadedEndpoint {
    fn r#onUnsyncableAccount(&self, callback: &Strong<dyn INativeSyncAdapterUnsyncableAccountCallback>) -> binder::Result<()> {
        let owner = self.0.clone();
        if !system_caller() { return Ok(()); }
        let callback = callback.clone();
        let main = native_handler_runtime::Looper::main_handler().ok_or_else(||
            native_binder_failure_sdk::callback_failure_to_status(diagnostic("original main Handler absent")))?;
        match native_handler_runtime::HandlerExecutor::new(&main).execute_fallible(move || {
            let ready = match owner.callbacks.on_unsyncable_account() {
                Ok(ready) => ready,
                Err(error) => {
                    if !native_throwable_sdk::borrowed_readout(&error).map_or(false, |readout| readout.operations.runtime_exception) {
                        return Err(error);
                    }
                    log_caught(6, "Exception while calling onUnsyncableAccount, assuming 'true'", &error)?;
                    true
                },
            };
            match callback.r#onUnsyncableAccountDone(ready) {
                Ok(()) => Ok(()), Err(status) => {
                    let failure = SyncAdapterFailure::from_status(status);
                    if !failure.remote { return Err(failure.original); }
                    log_caught(6, "Could not report result of onUnsyncableAccount", &failure.original)
                },
            }
        }) {
            Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_handler_runtime::HandlerError::CallbackFailed(error)) =>
                Err(native_binder_failure_sdk::callback_failure_to_status(error)),
            Err(error) => Err(native_binder_failure_sdk::callback_failure_to_status(CallbackFailure::new(error))),
        }
    }
    fn r#startSync(&self, context: &Strong<dyn INativeSyncContext>, authority: &sync_types::Text,
        account: &sync_types::WireAccount, extras: &[sync_types::WireExtra]) -> binder::Result<()> {
        // Account CREATOR belongs to the original Stub decode before the method's UID guard.
        let account = sync_types::account_from_wire(account)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        let authority = sync_types::string(authority).and_then(|value|
            value.ok_or_else(native_throwable_sdk::null_pointer_failure))
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        let extras = sync_types::extras_from_wire(extras)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        if !system_caller() { return Ok(()); }
        let owner = self.0.clone();
        owner.start_sync(Arc::new(SyncContext::new(Some(context.clone()))), authority, account, extras)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
    fn r#cancelSync(&self, context: &Strong<dyn INativeSyncContext>) -> binder::Result<()> {
        if !system_caller() { return Ok(()); }
        let owner = self.0.clone();
        owner.cancel_sync(&context.as_binder()).map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
}
fn system_caller() -> bool {
    if binder::ThreadState::get_calling_uid() == 1000 { return true; }
    use native_event_log_client::{write_event_array, EventItem};
    write_event_array(0x534e4554, Some(&[EventItem::String("203229608"), EventItem::Int32(-1), EventItem::String("")]));
    false
}
fn diagnostic(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
fn log_caught(priority: i32, message: &str, failure: &CallbackFailure) -> Result<()> {
    let readout = native_throwable_sdk::borrowed_readout(failure)
        .ok_or_else(|| diagnostic("original caught Sync Throwable print readout unavailable"))?;
    unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, priority,
        &"SyncAdapter".to_utf16_vec(), &message.to_utf16_vec(), readout) }
        .map(|_| ()).map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
}
static ENABLE_LOG: once_cell::sync::OnceCell<bool> = once_cell::sync::OnceCell::new();
fn enable_log() -> Result<bool> {
    ENABLE_LOG.get_or_try_init(|| Ok(native_build_time::is_debuggable().map_err(CallbackFailure::new)?
        && crate::native_log_output::is_loggable("SyncAdapter", 3))).copied()
}
impl AbstractThreadedSyncAdapter {
    pub fn new(context: Option<native_application_abi::Context>, auto_initialize: bool,
        parallel: bool, callbacks: Arc<dyn ThreadedSyncCallbacks>) -> Result<Arc<Self>> {
        let _ = enable_log()?;
        let state = Arc::new(ThreadedState { context, callbacks, auto_initialize, parallel,
            starts: std::sync::atomic::AtomicI32::new(0), threads_monitor: native_monitor_client::Monitor::new(),
            threads: Mutex::new(Vec::new()) });
        let endpoint = BnNativeSyncAdapter::new_binder(ThreadedEndpoint(state.clone()), BinderFeatures::default());
        Ok(Arc::new(Self { state, endpoint }))
    }
    pub fn context(&self) -> Option<&native_application_abi::Context> { self.state.context.as_ref() }
    pub fn binder(&self) -> SpIBinder { self.endpoint.as_binder() }
}
impl ThreadedState {
    fn start_sync(self: &Arc<Self>, context: Arc<SyncContext>, authority: String, account: Account, extras: Bundle) -> Result<()> {
        if enable_log()? { extras.sync_size().map_err(|status| native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(status)))?;
            crate::native_log_output::debug_record(crate::native_log_output::MAIN, "SyncAdapter", &format!(
                "startSync() start {authority} Account {{name={}, type={}}} {}", account.name, account.account_type, bundle_text(&extras)?)); }
        let outcome = (|| {
            let key = self.parallel.then(|| account.clone());
            let already;
            { let _monitor = self.threads_monitor.enter();
                already = self.threads.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|(candidate, _)| *candidate == key);
                if !already {
                    if self.auto_initialize && extras.sync_get_boolean("initialize", false)
                        .map_err(|status| native_binder_failure_sdk::status_to_callback_failure(binder::Status::from(status)))? {
                        let initialized = (|| { if get_is_syncable(Some(&account), Some(&authority))? < 0 {
                            set_is_syncable(Some(&account), Some(&authority), 1)?; } Ok(()) })();
                        context.on_finished(Some(&sync_types::SyncResult::default()))?;
                        return initialized;
                    }
                    let number = self.starts.fetch_add(1, std::sync::atomic::Ordering::SeqCst).wrapping_add(1);
                    let worker = Arc::new(SyncWorker { owner: Arc::downgrade(self),
                        // One queued Thread.start lease, taken at actual run entry and cleared
                        // on failed start. No permanent Thread-map/adapter strong back-edge.
                        pending: Mutex::new(Some(self.clone())), context: context.clone(), authority,
                        account: Arc::new(account), extras: Arc::new(extras), key: key.clone() });
                    let payload = Arc::into_raw(worker.clone()).cast_mut().cast();
                    let body = native_thread_client::Run { context: payload, invoke: run_worker, release: release_worker };
                    let thread = match unsafe { native_thread_client::Thread::create_named(
                        &format!("SyncAdapterThread-{number}").to_utf16_vec(), 0, Some(body)) } {
                        Ok(thread) => thread,
                        Err(error) => { unsafe { release_worker(payload); }
                            worker.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                            return Err(match error.uncaught() { Some(error) => unsafe { CallbackFailure::from_uncaught(error) },
                                None => diagnostic("original SyncThread constructor Throwable unavailable") }); },
                    };
                    self.threads.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push((key, SyncThreadEntry { thread: thread.clone(), worker: worker.clone() }));
                    let started = unsafe { thread.start() };
                    if started.code != 0 {
                        worker.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                        return Err(match native_thread_client::start_failure_uncaught(&started) {
                            Some(error) => unsafe { CallbackFailure::from_uncaught(error) },
                            None => diagnostic("original SyncThread.start Throwable unavailable"),
                        });
                    }
                } else if enable_log()? {
                    crate::native_log_output::debug_record(crate::native_log_output::MAIN, "SyncAdapter", "  alreadyInProgress");
                }
            }
            if already {
                context.on_finished(Some(&sync_types::SyncResult::already_in_progress()))?;
            }
            Ok(())
        })();
        let outcome = (|| { if let Err(error) = &outcome {
            if enable_log()? { log_caught(3, "startSync() caught exception", error)?; }
        } outcome })();
        if enable_log()? { crate::native_log_output::debug_record(crate::native_log_output::MAIN, "SyncAdapter", "startSync() finishing"); }
        outcome
    }
    fn cancel_sync(&self, context: &SpIBinder) -> Result<()> {
        let outcome = self.cancel_sync_inner(context);
        let outcome = (|| { if let Err(error) = &outcome {
            if enable_log()? { log_caught(3, "cancelSync() caught exception", error)?; }
        } outcome })();
        if enable_log()? { crate::native_log_output::debug_record(crate::native_log_output::MAIN, "SyncAdapter", "cancelSync() finishing"); }
        outcome
    }
    fn cancel_sync_inner(&self, context: &SpIBinder) -> Result<()> {
        let selected = { let _monitor = self.threads_monitor.enter();
            self.threads.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter()
                .find(|(_, entry)| entry.worker.context.as_binder().as_ref() == Some(context))
                .map(|(_, entry)| (entry.thread.clone(), entry.worker.clone())) };
        if let Some((thread, worker)) = selected {
            if enable_log()? { crate::native_log_output::debug_record(crate::native_log_output::MAIN, "SyncAdapter", &format!(
                "cancelSync() {} Account {{name={}, type={}}}", worker.authority, worker.account.name, worker.account.account_type)); }
            if self.parallel { match self.callbacks.on_sync_canceled_thread(&thread) {
                Some(result) => result?, None => interrupt_thread(&thread)?,
            } } else { match self.callbacks.on_sync_canceled() {
                Some(result) => result?, None => {
                    let _monitor = self.threads_monitor.enter();
                    let thread = self.threads.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter()
                        .find(|(key, _)| key.is_none()).map(|(_, entry)| entry.thread.clone());
                    if let Some(thread) = thread { interrupt_thread(&thread)?; }
                },
            } }
        } else if enable_log()? { crate::native_log_output::warning_record(crate::native_log_output::MAIN, "SyncAdapter", "cancelSync() unknown context"); }
        Ok(())
    }
}
fn interrupt_thread(thread: &native_thread_client::Thread) -> Result<()> {
    let failure = thread.interrupt();
    if failure.payload.is_null() { return Ok(()); }
    unsafe { Err(CallbackFailure::from_uncaught(native_thread_client::UncaughtFailure {
        error: failure, thread_death: false, print_stack: None,
        readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE })) }
}
struct SyncWorker { owner: std::sync::Weak<ThreadedState>,
    pending: Mutex<Option<Arc<ThreadedState>>>, context: Arc<SyncContext>,
    authority: String, account: Arc<Account>, extras: Arc<Bundle>, key: Option<Account> }
// API: M:android.content.AbstractThreadedSyncAdapter#onPerformSync(android.accounts.Account,android.os.Bundle,String,android.content.ContentProviderClient,android.content.SyncResult)
unsafe extern "C" fn release_worker(context: *mut std::ffi::c_void) {
    drop(Arc::from_raw(context.cast::<SyncWorker>()));
}
// API: M:android.content.AbstractThreadedSyncAdapter#onPerformSync(android.accounts.Account,android.os.Bundle,String,android.content.ContentProviderClient,android.content.SyncResult)
unsafe extern "C" fn run_worker(context: *mut std::ffi::c_void, thread: *const std::ffi::c_void) -> native_thread_client::UncaughtFailure {
    let worker = &*context.cast::<SyncWorker>();
    let owner = worker.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
        .or_else(|| worker.owner.upgrade());
    let result = owner.ok_or_else(|| diagnostic("released original SyncThread adapter owner"))
        .and_then(|owner| worker.run(&owner, &native_thread_client::Thread::acquire(thread)));
    match result { Ok(()) => native_thread_client::UncaughtFailure::success(),
        Err(error) => original_uncaught(error) }
}
impl SyncWorker {
    fn run(&self, owner: &ThreadedState, thread: &native_thread_client::Thread) -> Result<()> {
        crate::native_process_priority::set_current_thread_priority(10)
            .map_err(|error| unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) })?;
        if enable_log()? { crate::native_log_output::debug_record(crate::native_log_output::MAIN, "SyncAdapter", "Thread started"); }
        native_trace_client::trace_begin(128, Some(&self.authority));
        let mut result = sync_types::SyncResult::default(); let mut provider = None;
        let performed = (|| {
            if thread.is_interrupted() {
                if enable_log()? { crate::native_log_output::debug_record(crate::native_log_output::MAIN, "SyncAdapter", "Already canceled"); }
                return Ok(());
            }
            if enable_log()? { crate::native_log_output::debug_record(crate::native_log_output::MAIN, "SyncAdapter", "Calling onPerformSync..."); }
            let resolver = context_resolver(owner.context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
            match resolver.acquire_stable(&self.authority, native_process_uid::my_uid() / 100_000) {
                Ok(acquired) => provider = Some(acquired),
                Err(crate::native_content_runtime::ContentError::ProviderNotFound { .. }) => {},
                Err(error) => return Err(error.into_callback_failure()),
            }
            if let Some(provider) = provider.as_ref() { owner.callbacks.on_perform_sync(
                &self.account, &self.extras, &self.authority, provider, &mut result)?; }
            else { result.database_error = true; }
            if enable_log()? { crate::native_log_output::debug_record(crate::native_log_output::MAIN, "SyncAdapter", "onPerformSync done"); }
            Ok(())
        })();
        let performed = (|| { match performed {
            Err(error) => {
                if native_throwable_sdk::catch_membership(&error)
                    == Some(native_throwable_sdk::CatchMembership::Security) {
                    if enable_log()? { log_caught(3, "SecurityException", &error)?; }
                    match owner.callbacks.on_security_exception(&self.account, &self.extras, &self.authority, &mut result) {
                        Ok(()) => { result.database_error = true; Ok(()) }, Err(error) => Err(error),
                    }
                } else {
                    // Unknown Native producers keep their original failure; neither a local
                    // diagnostic variant nor a synthetic wire category invents a catch class.
                    if native_throwable_sdk::catch_membership(&error).is_some()
                        && native_throwable_sdk::borrowed_readout(&error).map_or(false, |readout|
                            readout.operations.runtime_exception || readout.operations.java_error)
                        && enable_log()? { log_caught(3, "caught exception", &error)?; }
                    Err(error)
                }
            }, result => result,
        } })();
        // The original finally has sequential failure precedence. A failure in onFinished
        // leaves the map entry, while the worker's finite owner lease still releases.
        native_trace_client::trace_end(128);
        if let Some(provider) = provider.as_ref() { provider.release().map_err(crate::native_content_runtime::ContentError::into_callback_failure)?; }
        drop(provider);
        if !thread.is_interrupted() { self.context.on_finished(Some(&result))?; }
        { let _monitor = owner.threads_monitor.enter();
            owner.threads.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|(key, _)| *key != self.key); }
        if enable_log()? { crate::native_log_output::debug_record(crate::native_log_output::MAIN, "SyncAdapter", "Thread finished"); }
        performed
    }
}
fn context_resolver(context: &native_application_abi::Context) -> Result<crate::native_content_runtime::ContentResolverClient> {
    // API: M:android.content.Context#getContentResolver()
    unsafe extern "C" fn receive(out: *mut std::ffi::c_void, resolver: native_content_resolver_abi::Resolver) {
        *out.cast::<Option<crate::native_content_runtime::ContentResolverClient>>() = Some(crate::native_content_runtime::ContentResolverClient::from_owned(resolver));
    }
    let (mut resolver, mut failure) = (None, std::ptr::null_mut());
    let code = unsafe { (context.content_resolver)(context.object.as_ptr(),
        (&mut resolver as *mut Option<crate::native_content_runtime::ContentResolverClient>).cast(), receive, &mut failure) };
    if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
    if code != 0 { return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
        "Context resolver failed without its owned failure"))); }
    resolver.ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
        "Context resolver success omitted its original reference")))
}
fn bundle_text(bundle: &Bundle) -> Result<String> {
    use crate::native_bundle::SyncValue;
    let entries = sync_types::entries(bundle)?; let mut out = String::from("Bundle[{");
    for (index, (key, value)) in entries.iter().enumerate() {
        if index != 0 { out.push_str(", "); } out.push_str(key.as_deref().unwrap_or("null")); out.push('=');
        match value {
            SyncValue::Null => out.push_str("null"), SyncValue::String(value) => out.push_str(value),
            SyncValue::Integer(value) => out.push_str(&value.to_string()), SyncValue::Long(value) => out.push_str(&value.to_string()),
            SyncValue::Float(value) => out.push_str(&native_float_client::to_string(*value)),
            SyncValue::Double(value) => out.push_str(&native_float_client::to_string_double(*value)),
            SyncValue::Boolean(value) => out.push_str(if *value { "true" } else { "false" }),
            SyncValue::Account(account) => out.push_str(&format!("Account {{name={}, type={}}}", account.name, account.account_type)),
        }
    } out.push_str("}]"); Ok(out)
}
fn original_uncaught(failure: CallbackFailure) -> native_thread_client::UncaughtFailure {
    if let Some(original) = failure.uncaught() { return original; }
    native_thread_client::UncaughtFailure { error: native_thread_client::Failure {
        payload: Box::into_raw(Box::new(failure)).cast(), destroy: Some(release_opaque), describe: None },
        thread_death: false, print_stack: Some(print_opaque), readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE }
}
// API: M:android.content.AbstractThreadedSyncAdapter#onPerformSync(android.accounts.Account,android.os.Bundle,String,android.content.ContentProviderClient,android.content.SyncResult)
unsafe extern "C" fn release_opaque(context: *mut std::ffi::c_void) { drop(Box::from_raw(context.cast::<CallbackFailure>())); }
// API: M:android.content.AbstractThreadedSyncAdapter#onPerformSync(android.accounts.Account,android.os.Bundle,String,android.content.ContentProviderClient,android.content.SyncResult)
unsafe extern "C" fn print_opaque(_: *const std::ffi::c_void, _: *const native_throwable_print_abi::PrintStreamOrWriter)
    -> native_throwable_print_abi::CallResult {
    native_throwable_print_abi::CallResult::FormatCode(native_throwable_print_abi::FormatCode::UnsupportedReadout)
}
