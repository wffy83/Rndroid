// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SyncManager's execution fields and constructor-reachable dispatch prefix.
//!
//! This is deliberately not a complete Sync execution implementation. Reached owner
//! dependencies which are still absent remain errors, at their original call sites.
//! In particular the original initial empty-account filter is not JobScheduler readiness.

#[cfg(native_services_image)]
use native_framework::native_system;
#[cfg(not(native_services_image))]
use native_system_sdk as native_system;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::sync_storage::{EndPoint, manager::{binder_failure, storage_failure, sync_window_diag, LocalSyncRequest, SyncExecution, SyncTarget,
    SyncManager, SyncRequest, SyncResult}, operation::{from_job_extras, PersistedSyncOperation}};
use crate::native_account_state::Account;
use native_framework::native_activity_thread_runtime::{NativeContextConnectivityManager,
    NativeServiceConnectionCallbacks, NativeServiceConnection, NativeSystemActivityThread,
    NativeApplicationContext, BindServiceRequest};
use native_framework::native_bundle::{Bundle, BundleWriteEntry, BundleWriteValue};
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use native_monitor_client::Monitor;
use native_framework::native_job_scheduler_client::JobScheduler;
use native_framework::native_binder_process::BinderCallingIdentity;
use once_cell::sync::{Lazy, OnceCell};
use std::sync::{Arc, Mutex, Weak};
use binder::Strong;
use native_framework::native_content_runtime::sync_adapter::{SyncAdapter, SyncContextCallbacks};
use native_framework::native_content_runtime::sync_types::SyncResult as AdapterResult;
use native_content_aidl::aidl::android::content::nativecontent::INativeSyncContext::INativeSyncContext;

#[derive(Debug)]
struct UnfinishedOwner(String);
impl std::fmt::Display for UnfinishedOwner {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "SyncManager execution requires {}", self.0)
    }
}
impl std::error::Error for UnfinishedOwner {}
fn pending<T>(owner: impl Into<String>) -> SyncResult<T> {
    Err(CallbackFailure::new(UnfinishedOwner(owner.into())))
}
fn missing(field: &str) -> CallbackFailure {
    binder_failure(binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
        Some(field)))
}
fn spec(target: &EndPoint) -> SyncTarget { SyncTarget { account: Some(target.account.clone()),
    authority: target.provider.clone(), user: target.user_id } }
fn now() -> i64 { native_framework::native_system_clock_client::elapsed_realtime() }
fn scheduler_failure(error: native_framework::native_job_scheduler_client::Error) -> CallbackFailure {
    match error {
        native_framework::native_job_scheduler_client::Error::Binder(status) => binder_failure(status),
        native_framework::native_job_scheduler_client::Error::Parcel(status) =>
            binder_failure(binder::Status::from(status)),
        error => CallbackFailure::new(error),
    }
}
fn ignore_checked_remote(result: SyncResult<()>) -> SyncResult<()> {
    match result { Ok(()) => Ok(()), Err(error) => {
        let status = native_framework::native_binder_death::failure::callback_failure_to_status(error);
        if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) { Ok(()) }
        else { Err(binder_failure(status)) }
    } }
}
fn original_log(error: &CallbackFailure, priority: i32, message: &str) -> SyncResult<()> {
    let readout = native_throwable_sdk::borrowed_readout(error)
        .ok_or_else(|| CallbackFailure::new(UnfinishedOwner("original Throwable logging readout".into())))?;
    unsafe { native_framework::native_log_output::write_exception_utf16(native_framework::native_log_output::SYSTEM,
        priority, &"SyncManager".to_utf16_vec(), &message.to_utf16_vec(), readout) }
        .map(|_| ()).map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)
}
fn pending_intent_failure(error: native_framework::native_pending_intent_client::PendingIntentClientError) -> CallbackFailure {
    match error {
        native_framework::native_pending_intent_client::PendingIntentClientError::BinderFailure { cause, .. } => {
            if let Some(original) = native_framework::native_binder_death::failure::uncaught_exception(&cause) {
                return unsafe { CallbackFailure::from_uncaught(original) };
            }
            let status = Arc::try_unwrap(cause).unwrap_or_else(|cause| binder::Status::from_ndk_fields(
                cause.exception_code() as i32, cause.raw_transaction_error(), cause.service_specific_error(),
                Some(&cause.exception_message()), cause.transaction_request_size()));
            binder_failure(native_framework::native_binder_death::remote_exception::rethrow_from_system_server(status))
        }, error => CallbackFailure::new(error),
    }
}
fn adapter_intent(manager: &SyncManager, package: &str, class: &str, user: i32) -> SyncResult<native_framework::native_intent::Intent> {
    use native_framework::native_pending_intent_client::*;
    let context = manager.context()?;
    // PendingIntent.getActivityAsUser evaluates getContentResolver even for this action-only
    // Intent, then enters the existing activity Binder. It never launches the Settings UI.
    context.content_resolver().map_err(|error| CallbackFailure::new(UnfinishedOwner(error)))?;
    let pending = NativePendingIntentManager::connect().map_err(pending_intent_failure)?.get(PendingIntentCreateRequest {
        kind: PendingIntentKind::Activity, package_name: context.package_name(), feature_id: None,
        activity_token: None, result_who: None, request_code: 0,
        intents: vec![PendingIntentItem { intent: native_framework::native_intent::Intent {
            action: Some("android.settings.SYNC_SETTINGS".to_owned()), ..Default::default() },
            owner_payload: Vec::new(), resolved_type: None }], flags: FLAG_IMMUTABLE,
        options: PendingIntentOptions::default(), user_id: user }).map_err(pending_intent_failure)?;
    Ok(native_framework::native_intent::Intent { action: Some("android.content.SyncAdapter".to_owned()),
        component: Some(native_framework::native_intent::ComponentName::new(package, class)),
        client_label: Some(0x0104_08eb), client_intent: pending.map(|value| value.as_binder()), ..Default::default() })
}

struct UnsyncableConnection { context: NativeApplicationContext, thread: Arc<NativeSystemActivityThread>,
    ready: Arc<dyn Fn() -> SyncResult<()> + Send + Sync> }
impl UnsyncableConnection {
    fn ready(&self) -> SyncResult<()> { let _identity = BinderCallingIdentity::clear(); (self.ready)() }
}
struct UnbindUnsyncable;
impl TypedEventDispatcher<(Arc<NativeSystemActivityThread>, NativeApplicationContext, NativeServiceConnection)> for UnbindUnsyncable {
    fn dispatch(&self, event: (Arc<NativeSystemActivityThread>, NativeApplicationContext, NativeServiceConnection)) {
        self.try_dispatch(event).expect("original Handler Runnable failed");
    }
    fn try_dispatch(&self, (thread, context, connection): (Arc<NativeSystemActivityThread>, NativeApplicationContext, NativeServiceConnection)) -> SyncResult<()> {
        thread.unbind_service_from_context(&context, &connection).map_err(|error| error.into_callback_failure())
    }
}
impl NativeServiceConnectionCallbacks for UnsyncableConnection {
    fn on_service_connected(&self, component: &native_framework::native_intent::ComponentName, endpoint: &binder::SpIBinder) -> Result<(), String> {
        self.on_service_connected_typed(component, endpoint).map_err(|error| error.to_string())
    }
    fn on_service_disconnected(&self, _: &native_framework::native_intent::ComponentName) -> Result<(), String> { Ok(()) }
    fn on_binding_died(&self, _: &native_framework::native_intent::ComponentName) -> Result<(), String> { Ok(()) }
    fn on_null_binding(&self, _: &native_framework::native_intent::ComponentName) -> Result<(), String> { Ok(()) }
    fn on_service_connected_typed(&self, _: &native_framework::native_intent::ComponentName, endpoint: &binder::SpIBinder) -> SyncResult<()> {
        let adapter = native_framework::native_content_runtime::sync_adapter::SyncAdapter::from_binder(endpoint.clone())
            .map_err(|error| error.original)?;
        let callback = self.ready.clone();
        match adapter.on_unsyncable_account(Arc::new(move |ready| { if ready {
            let _identity = BinderCallingIdentity::clear(); callback() } else { Ok(()) } })) {
            Ok(()) => Ok(()), Err(error) if error.remote => {
                original_log(&error.original, 6, "Could not call onUnsyncableAccountDone")?; self.ready()
            }, Err(error) => Err(error.original),
        }
    }
}

static LOCAL_SYNC_DELAY: Lazy<SyncResult<i64>> = Lazy::new(||
    native_framework::native_system_properties::get_long("sync.local_sync_delay", 30_000)
        .map_err(CallbackFailure::new));
pub(in crate::sync_storage) fn local_sync_delay() -> SyncResult<i64> { LOCAL_SYNC_DELAY.clone() }

#[derive(Clone)]
struct AccountAndUser { account: Account, user: i32 }

/// Original nullable EndPoint specification used for cancellation and account updates.
/// Persisted storage EndPoint remains concrete; null does not become an empty Account.
struct Target { account: Option<Account>, provider: Option<String>, user: i32 }
impl Target {
    fn user(user: i32) -> Self { Self { account: None, provider: None, user } }
}

enum Message {
    CleanupJobs,
    StartSync(PersistedSyncOperation),
    Schedule { operation: PersistedSyncOperation, delay: i64 },
    StopSync { operation: PersistedSyncOperation, reschedule: bool, backoff: bool },
    AccountsUpdated(Option<Target>),
    Cancel { target: SyncTarget, extras: Option<Bundle>, why: String },
    Periodic { target: EndPoint, extras: Bundle, period: i64, flex: i64 },
    RemovePeriodic { target: SyncTarget, extras: Option<Bundle>, why: String },
    Connected { context: Arc<ActiveSyncContext>, endpoint: binder::SpIBinder },
    Disconnected(Arc<ActiveSyncContext>),
    Finished { context: Arc<ActiveSyncContext>, result: Option<AdapterResult> },
    Monitor(Arc<ActiveSyncContext>),
}
impl Message {
    fn what(&self) -> i32 {
        match self { Self::CleanupJobs => 0,
            Self::StartSync(_) => 10, Self::Schedule { .. } => 12,
            Self::StopSync { .. } => 11, Self::AccountsUpdated(_) => 9, Self::Cancel { .. } => 6,
            Self::Periodic { .. } => 13, Self::RemovePeriodic { .. } => 14,
            Self::Connected { .. } => 4, Self::Disconnected(_) => 5,
            Self::Finished { .. } => 1, Self::Monitor(_) => 8 }
    }
    // Copy only the original scalar fields before send consumes its SAME delivery.
    fn diagnostic_fields(&self) -> Option<(Option<i32>, Option<i32>, Option<i32>)> {
        match self {
            Self::AccountsUpdated(target) => Some((target.as_ref().map(|target| target.user), None, None)),
            Self::Schedule { operation, .. } => Some((Some(operation.target.user_id),
                Some(operation.reason), Some(operation.job_id))),
            _ => None,
        }
    }
}

/// Original ASC state. Native binder/Context dispatcher leases below hold this same object;
/// backedges are weak, while queued messages and remote Binder endpoints keep it strong.
struct ActiveSyncContext {
    self_reference: Weak<ActiveSyncContext>, owner: Weak<SyncExecutionOwner>, manager: Weak<SyncManager>,
    operation: PersistedSyncOperation, history_id: i64, start_time: i64,
    // Retain the original timeout clock until its timeout consumer is connected.
    #[allow(dead_code)]
    timeout_start: i64,
    adapter_uid: i32, adapter: Mutex<Option<SyncAdapter>>, bound: Mutex<bool>, linked: Mutex<bool>,
    event_name: Mutex<Option<String>>, wake: Arc<native_framework::native_power_manager_client::PowerWakeLock>,
    sync_info: OnceCell<Arc<crate::sync_storage::owner::SyncInfo>>, endpoint: OnceCell<binder::Weak<dyn INativeSyncContext>>,
    death: OnceCell<native_framework::native_binder_death::BinderDeathRecipient>,
    last_poll: Mutex<(i64, i64)>,
    message_token: native_framework::native_handler_runtime::ObjectToken,
}
/// Leases associated with mActiveSyncContexts; no copied fields, authority or business state.
#[derive(Clone)]
struct ActiveBinding {
    context: Arc<ActiveSyncContext>,
    // This strong Binder lease is required even when no method reads the field.
    #[allow(dead_code)]
    endpoint: Strong<dyn INativeSyncContext>,
    connection: NativeServiceConnection,
}
impl std::ops::Deref for ActiveBinding { type Target = ActiveSyncContext;
    fn deref(&self) -> &Self::Target { &self.context } }
impl ActiveSyncContext {
    fn retained(&self) -> Arc<Self> { self.self_reference.upgrade().expect("live original ActiveSyncContext") }
    fn owner(&self) -> Arc<SyncExecutionOwner> { self.owner.upgrade().expect("process-lifetime original SyncHandler") }
    fn manager(&self) -> Arc<SyncManager> { self.manager.upgrade().expect("process-lifetime original SyncManager") }
    fn context_endpoint(&self) -> SyncResult<Strong<dyn INativeSyncContext>> {
        self.endpoint.get().expect("original ASC Binder published before bind").upgrade()
            .map_err(|error| binder_failure(binder::Status::from(error)))
    }
}
impl SyncContextCallbacks for ActiveSyncContext {
    fn send_heartbeat(&self) -> SyncResult<()> { Ok(()) } // Original API-34 heartbeat is no-op.
    fn on_finished(&self, result: Option<AdapterResult>) -> SyncResult<()> {
        self.manager().logger()?.log(format!("onFinished result={} endpoint={:?}",
            result.is_some(), self.operation.target))?;
        self.owner().post(Message::Finished { context: self.retained(), result })
    }
}
impl NativeServiceConnectionCallbacks for ActiveSyncContext {
    fn on_service_connected(&self, name: &native_framework::native_intent::ComponentName, endpoint: &binder::SpIBinder) -> Result<(), String> {
        self.on_service_connected_typed(name, endpoint).map_err(|error| error.to_string())
    }
    fn on_service_disconnected(&self, name: &native_framework::native_intent::ComponentName) -> Result<(), String> {
        self.on_service_disconnected_typed(name).map_err(|error| error.to_string())
    }
    fn on_binding_died(&self, _: &native_framework::native_intent::ComponentName) -> Result<(), String> { Ok(()) }
    fn on_null_binding(&self, _: &native_framework::native_intent::ComponentName) -> Result<(), String> { Ok(()) }
    fn on_service_connected_typed(&self, _: &native_framework::native_intent::ComponentName, endpoint: &binder::SpIBinder) -> SyncResult<()> {
        self.owner().post(Message::Connected { context: self.retained(), endpoint: endpoint.clone() })
    }
    fn on_service_disconnected_typed(&self, _: &native_framework::native_intent::ComponentName) -> SyncResult<()> {
        self.owner().post(Message::Disconnected(self.retained()))
    }
}
#[derive(Default)]
struct SyncTimeTracker { last_was_syncing: bool, when_started: i64, time_spent: i64 }

/// The original manager-owned state. No jobs, account authority or connectivity state are
/// mirrored from another owner. Running accounts start with AOSP's INITIAL_ACCOUNTS_ARRAY.
pub struct SyncExecutionOwner {
    monitor: Monitor,
    accounts_monitor: Monitor,
    running_accounts: Mutex<Vec<AccountAndUser>>,
    connectivity: Mutex<Option<NativeContextConnectivityManager>>,
    job_scheduler: Mutex<Option<JobScheduler>>,
    connected: Mutex<bool>,
    messages: OnceCell<TypedHandler<Delivery>>,
    manager_reference: OnceCell<Weak<SyncManager>>,
    active: Mutex<Vec<ActiveBinding>>,
    tracker: Mutex<SyncTimeTracker>,
    next_job_id: Mutex<i32>,
    self_reference: OnceCell<Weak<SyncExecutionOwner>>,
    wake_locks: Mutex<std::collections::BTreeMap<String, Arc<native_framework::native_power_manager_client::PowerWakeLock>>>,
}

impl Default for SyncExecutionOwner {
    fn default() -> Self { Self::new() }
}
impl SyncExecutionOwner {
    fn diagnostic(&self, manager: &SyncManager, phase: &str,
        detail: std::fmt::Arguments<'_>, failure: Option<&CallbackFailure>) {
        sync_window_diag(phase, Some(manager as *const SyncManager as usize),
            Some(self as *const Self as usize), detail, failure);
    }
    fn send_unsyncable(&self, manager: &SyncManager, package: &str, class: &str, user: i32,
        ready: Arc<dyn Fn() -> SyncResult<()> + Send + Sync>) -> SyncResult<()> {
        let callback = Arc::new(UnsyncableConnection { context: manager.context()?.clone(),
            thread: manager.sources().activity_thread(), ready });
        let connection = callback.thread.service_connection(callback.clone());
        let intent = adapter_intent(manager, package, class, user)?;
        let bound = callback.thread.bind_service_from_context(&callback.context, &connection,
            BindServiceRequest { intent, user_id: user, flags: 0x15, instance_name: None })
            .map_err(|error| error.into_callback_failure())?;
        if bound {
            let thread = callback.thread.clone(); let context = callback.context.clone();
            let handler = thread.main_thread_handler().queue().create_handler(false, false).typed(Arc::new(UnbindUnsyncable));
            match handler.send_delayed((thread, context, connection), 5000, MessageOptions::default()) {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), Err(error) => Err(CallbackFailure::new(error)),
            }
        } else { callback.ready() }
    }
    pub(in crate::sync_storage) fn post_start_sync(&self, op: PersistedSyncOperation) -> SyncResult<()> {
        self.post(Message::StartSync(op))
    }

    pub(in crate::sync_storage) fn post_stop_sync(&self, operation: PersistedSyncOperation,
        reschedule: bool, backoff: bool) -> SyncResult<()> {
        self.post(Message::StopSync { operation, reschedule, backoff })
    }
    /// Constructs only original fields. No Context lookup or JobScheduler initialization
    /// occurs here; those remain lazy and retain their original Binder identity boundaries.
    pub fn new() -> Self {
        Self { monitor: Monitor::new(), accounts_monitor: Monitor::new(),
            running_accounts: Mutex::new(Vec::new()), connectivity: Mutex::new(None),
            job_scheduler: Mutex::new(None),
            connected: Mutex::new(false), messages: OnceCell::new(), manager_reference: OnceCell::new(),
            active: Mutex::new(Vec::new()), tracker: Mutex::new(SyncTimeTracker::default()), next_job_id: Mutex::new(0),
            self_reference: OnceCell::new(), wake_locks: Mutex::new(std::collections::BTreeMap::new()) }
    }

    fn post(&self, message: Message) -> SyncResult<()> {
        let what = message.what();
        let options = MessageOptions { what, ..Default::default() };
        let fields = message.diagnostic_fields();
        let messages = self.messages.get().ok_or_else(|| missing("mSyncHandler")).map_err(|error| {
            if let Some((user, reason, job)) = fields { sync_window_diag("message.prepare_return", None,
                Some(self as *const Self as usize), format_args!("what={what} user={user:?} reason={reason:?} job_id={job:?} operation=handler_lookup"), Some(&error)); }
            error
        })?;
        let delivery = self.delivery(message).map_err(|error| {
            if let Some((user, reason, job)) = fields { sync_window_diag("message.prepare_return", None,
                Some(self as *const Self as usize), format_args!("what={what} user={user:?} reason={reason:?} job_id={job:?} operation=delivery_lease"), Some(&error)); }
            error
        })?;
        let manager = Arc::as_ptr(&delivery.manager) as usize;
        let result = messages.send(delivery, options);
        if let Some((user, reason, job)) = fields {
            let (outcome, failure) = match &result {
                Ok(()) => ("accepted", None),
                Err(HandlerError::QueueClosed) => ("queue_closed_ignored", None),
                Err(HandlerError::CallbackFailed(failure)) => ("callback_failed", Some(failure)),
                Err(HandlerError::NullTokenOnSharedHandler) => ("null_token_on_shared_handler", None),
            };
            sync_window_diag("message.send_return", Some(manager), Some(self as *const Self as usize),
                format_args!("what={what} user={user:?} reason={reason:?} job_id={job:?} outcome={outcome}"), failure);
        }
        match result {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn delivery(&self, message: Message) -> SyncResult<Delivery> {
        Ok(Delivery { manager: self.manager_reference.get().and_then(Weak::upgrade)
            .ok_or_else(|| missing("original SyncManager message lease"))?,
            owner: self.self_reference.get().and_then(Weak::upgrade)
                .ok_or_else(|| missing("original SyncHandler message lease"))?, message })
    }

    fn schedule(&self, manager: &SyncManager, request: SyncRequest, minimum_delay: i64)
        -> SyncResult<()> {
        let (reason, user) = (request.reason, request.user_id);
        let result = self.schedule_with_ready(manager, request, minimum_delay, true);
        if matches!(reason, -2 | -8) { self.diagnostic(manager, "schedule.request_return",
            format_args!("reason={reason} user={user} check_ready=true"), result.as_ref().err()); }
        result
    }
    fn schedule_with_ready(&self, manager: &SyncManager, request: SyncRequest, minimum_delay: i64, check_ready: bool)
        -> SyncResult<()> {
        let selected = matches!(request.reason, -2 | -8);
        if selected { self.diagnostic(manager, "schedule.request_enter", format_args!(
            "reason={} user={} account_present={} authority_present={} check_ready={check_ready}",
            request.reason, request.user_id, request.account.is_some(), request.authority.is_some()), None); }
        let extras = request.extras.clone().unwrap_or_else(Bundle::empty);
        extras.sync_size().map_err(CallbackFailure::new)?;
        let accounts = {
            let _monitor = self.accounts_monitor.enter();
            let running = self.running_accounts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match request.account.clone() {
                Some(account) if request.user_id != -1 =>
                    vec![AccountAndUser { account, user: request.user_id }],
                Some(account) => running.iter().filter(|entry| entry.account == account).cloned().collect(),
                None => running.clone(),
            }
        };
        if selected { self.diagnostic(manager, "schedule.accounts", format_args!(
            "reason={} user={} count={}", request.reason, request.user_id, accounts.len()), None); }
        if accounts.is_empty() {
            if selected { self.diagnostic(manager, "schedule.skip", format_args!(
                "reason={} user={} outcome=empty_accounts", request.reason, request.user_id), None); }
            return Ok(());
        }
        // The original reads these values only after selecting a nonempty account array.
        // In particular manual sync mutates the same Bundle reference passed by the caller,
        // even when upload takes precedence in the source classification.
        let upload_only = extras.sync_get_boolean("upload", false)
            .map_err(|status| binder_failure(binder::Status::from(status)))?;
        let manual_sync = extras.sync_get_boolean("force", false)
            .map_err(CallbackFailure::new)?;
        if manual_sync {
            extras.sync_put_boolean("ignore_backoff", true)
                .map_err(CallbackFailure::new)?;
            extras.sync_put_boolean("ignore_settings", true)
                .map_err(CallbackFailure::new)?;
        }
        let ignore_settings = extras.sync_get_boolean("ignore_settings", false)
            .map_err(CallbackFailure::new)?;
        let source = if upload_only { 1 } else if manual_sync { 3 }
            else if request.authority.is_none() { 2 }
            else if extras.sync_contains_key("feed").map_err(CallbackFailure::new)? { 5 }
            else { 0 };

        let adapters = manager.adapters().ok_or_else(|| missing("mSyncAdapters"))?;
        for account in &accounts {
            if request.user_id >= 0 && account.user >= 0 && request.user_id != account.user {
                if selected { self.diagnostic(manager, "schedule.skip", format_args!(
                    "reason={} user={} account_user={} outcome=user_mismatch", request.reason, request.user_id, account.user), None); }
                continue;
            }
            // RegisteredServicesCache owns the selected per-user service map. A missing
            // requested authority or an empty map has the original no-op outcome.
            let services = adapters.get_all_services(account.user)
                .map_err(|error| error.into_callback_failure())?;
            let mut authorities = Vec::new();
            for service in &services { let authority = &service.adapter.key.authority;
                if !authorities.contains(authority) { authorities.push(authority.clone()); } }
            if let Some(requested) = &request.authority { authorities.retain(|authority| authority == requested); }
            else { let mut capacity = 16usize; while authorities.len() > capacity * 3 / 4 { capacity *= 2; }
                authorities.sort_by_key(|authority| { let hash = authority.encode_utf16().fold(0u32,
                    |hash, unit| hash.wrapping_mul(31).wrapping_add(u32::from(unit)));
                    ((hash ^ (hash >> 16)) as usize) & (capacity - 1) }); }
            if selected { self.diagnostic(manager, "schedule.adapters", format_args!(
                "reason={} user={} services={} authorities={} outcome={}", request.reason, account.user,
                services.len(), authorities.len(), if authorities.is_empty() { "no_matching_adapter" } else { "candidates" }), None); }
            for authority in authorities {
                let mut syncable = manager.compute_syncable(Some(&account.account), Some(&authority), account.user, !check_ready)?;
                if selected { self.diagnostic(manager, "schedule.syncable", format_args!(
                    "reason={} user={} syncable={syncable}", request.reason, account.user), None); }
                if syncable == 0 { continue; }
                let service = adapters.get_service_info(&authority, &account.account.account_type, account.user)
                    .map_err(|error| error.into_callback_failure())?;
                let Some(service) = service else {
                    if selected { self.diagnostic(manager, "schedule.skip", format_args!(
                        "reason={} user={} outcome=adapter_absent", request.reason, account.user), None); }
                    continue;
                };
                if syncable == 3 {
                    manager.logger()?.log("scheduleSync: Not scheduling sync operation: isSyncable == SYNCABLE_NO_ACCOUNT_ACCESS".to_owned())?;
                    let final_extras = extras.shallow_copy().map_err(|error| binder_failure(binder::Status::from(error)))?;
                    // Preserve AOSP's requested userId, including USER_ALL, at these calls.
                    if !manager.sources().was_package_ever_launched(manager.package_internal()?, &service.package_name, request.user_id)? {
                        if selected { self.diagnostic(manager, "schedule.skip", format_args!(
                            "reason={} user={} outcome=account_access_package_not_launched", request.reason, account.user), None); }
                        continue;
                    }
                    let mut retry = request.clone(); retry.account = Some(account.account.clone());
                    retry.authority = Some(authority.clone()); retry.extras = Some(final_extras);
                    let retained = manager.retained_self();
                    manager.sources().request_account_access(&account.account, &service.package_name, request.user_id,
                        Arc::new(move |granted| { if granted { retained.execution_schedule_ready(retry.clone(), minimum_delay, true) } else { Ok(()) } }))?;
                    if selected { self.diagnostic(manager, "schedule.wait", format_args!(
                        "reason={} user={} outcome=account_access_callback", request.reason, account.user), None); }
                    continue;
                }
                if !check_ready && syncable < 0 && service.adapter.is_always_syncable {
                    manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?
                        .set_is_syncable(SyncTarget { account: Some(account.account.clone()), authority: Some(authority.clone()),
                            user: account.user }, 1, request.calling_uid, request.calling_pid).map_err(storage_failure)?;
                    syncable = 1;
                }
                if request.target_sync_state != -2 && request.target_sync_state != syncable {
                    if selected { self.diagnostic(manager, "schedule.skip", format_args!(
                        "reason={} user={} outcome=target_sync_state target={} actual={syncable}", request.reason, account.user, request.target_sync_state), None); }
                    continue;
                }
                if !service.adapter.supports_uploading && upload_only {
                    if selected { self.diagnostic(manager, "schedule.skip", format_args!(
                        "reason={} user={} outcome=upload_not_supported", request.reason, account.user), None); }
                    continue;
                }
                let target = EndPoint { account: account.account.clone(), provider: Some(authority.clone()), user_id: account.user };
                let storage = manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?;
                if !(syncable < 0 || ignore_settings || (storage.master_sync_automatically(account.user)
                    && storage.get_sync_automatically(&spec(&target)).map_err(storage_failure)?)) {
                    if selected { self.diagnostic(manager, "schedule.skip", format_args!(
                        "reason={} user={} outcome=sync_settings", request.reason, account.user), None); }
                    manager.logger()?.log(format!("scheduleSync: sync of {target:?} is not allowed, dropping request"))?; continue;
                }
                let _delay_until = storage.delay_until(&target);
                if syncable == -1 && check_ready {
                    let mut retry = request.clone(); retry.account = Some(account.account.clone()); retry.user_id = account.user;
                    retry.authority = Some(authority.clone()); retry.extras = Some(extras.shallow_copy()
                        .map_err(|error| binder_failure(binder::Status::from(error)))?);
                    let retained = manager.retained_self();
                    self.send_unsyncable(manager, &service.package_name, &service.class_name, account.user,
                        Arc::new(move || retained.execution_schedule_ready(retry.clone(), minimum_delay, false)))?;
                    if selected { self.diagnostic(manager, "schedule.wait", format_args!(
                        "reason={} user={} outcome=unsyncable_account_callback", request.reason, account.user), None); }
                } else {
                    let actual = if syncable == -1 { Bundle::from_typed_entries(&[BundleWriteEntry {
                        key: "initialize", value: BundleWriteValue::Boolean(true) }]).map_err(CallbackFailure::new)? } else { extras.clone() };
                    let op = PersistedSyncOperation::new(target, service.uid, Some(service.package_name.clone()), request.reason,
                        source, &actual, service.adapter.allow_parallel_syncs, false, -1, 0, 0, request.sync_exemption)?;
                    self.post(Message::Schedule { operation: op, delay: minimum_delay })?;
                }
            }
        }
        Ok(())
    }

    fn read_connection(&self, manager: &SyncManager) -> SyncResult<bool> {
        let connection = {
            let _monitor = self.monitor.enter();
            let cached = self.connectivity.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            match cached {
                Some(connection) => Some(connection),
                None => {
                    let connection = manager.context()?.connectivity_manager()?;
                    *self.connectivity.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = connection.clone();
                    connection
                },
            }
        };
        Ok(connection.ok_or_else(|| missing("getConnectivityManager()"))?
            .get_active_network_info()?.map_or(false, |network| network.is_connected()))
    }

    fn verify_job_scheduler(&self, manager: &SyncManager) -> SyncResult<()> {
        let _monitor = self.monitor.enter();
        if self.job_scheduler.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            return Ok(());
        }
        let _identity = BinderCallingIdentity::clear();
        let default = manager.sources().context_job_scheduler(manager.context()?)?;
        let named = default.for_namespace(Some("SyncManager"))
            .map_err(scheduler_failure)?;
        // Java assigns mJobScheduler before migration. An exception leaves it assigned,
        // so a later verify returns without replaying partially completed migration.
        *self.job_scheduler.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            = Some(named.clone());
        let storage = manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?;
        let (migrated, attributed) = storage.job_migration_flags();
        if !migrated {
            let jobs = default.get_all_pending_jobs().map_err(scheduler_failure)?
                .ok_or_else(|| missing("JobScheduler.getAllPendingJobs"))?;
            let mut all_migrated = true;
            for job in jobs.iter().rev() {
                if let Some(op) = from_job_extras(&job.extras())? {
                    named.schedule_as_package(job, op.owning_package.as_deref(),
                        op.target.user_id, Some(&op.wake_lock_name()))
                        .map_err(scheduler_failure)?;
                    default.cancel(job.fields().id).map_err(scheduler_failure)?;
                    all_migrated = false;
                }
            }
            storage.set_job_namespace_migrated(all_migrated)
                .map_err(storage_failure)?;
        }
        if !migrated || !attributed {
            let internal = manager.sources().job_scheduler_internal()?
                .ok_or_else(|| missing("JobSchedulerInternal"))?;
            let jobs = internal.system_scheduled_own_jobs("SyncManager")?;
            let mut all_attributed = true;
            for job in jobs.iter().rev() {
                if let Some(op) = from_job_extras(&job.extras())? {
                    named.schedule_as_package(job, op.owning_package.as_deref(),
                        op.target.user_id, Some(&op.wake_lock_name()))
                        .map_err(scheduler_failure)?;
                    all_attributed = false;
                }
            }
            storage.set_job_attribution_fixed(all_attributed)
                .map_err(storage_failure)?;
        }
        let jobs = named.get_all_pending_jobs().map_err(scheduler_failure)?
            .ok_or_else(|| missing("JobScheduler.getAllPendingJobs"))?;
        let mut periodic = 0;
        let mut oneshot = 0;
        for job in &jobs {
            match from_job_extras(&job.extras())? {
                Some(op) if op.is_periodic => periodic += 1,
                Some(op) => {
                    oneshot += 1;
                    storage.mark_pending(&op.target, true)
                        .map_err(storage_failure)?;
                },
                None => {
                    native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                        "SyncManager", "Non-sync job inside of SyncManager namespace")
                        .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
                },
            }
        }
        let stats = self.job_stats_for(manager)?;
        let summary = format!("Loaded persisted syncs: {periodic} periodic syncs, {oneshot} oneshot syncs, {} total system server jobs, {stats}", jobs.len());
        log::info!(target: "SyncManager", "{summary}");
        manager.logger()?.log(summary)?;
        let options = MessageOptions { what: 0, ..Default::default() };
        match self.messages.get().ok_or_else(|| missing("mSyncHandler"))?
            .send_at_front(self.delivery(Message::CleanupJobs)?, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn get_all_pending_syncs(&self, manager: &SyncManager)
        -> SyncResult<Vec<PersistedSyncOperation>> {
        self.verify_job_scheduler(manager)?;
        let scheduler = self.job_scheduler.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(|| missing("mJobScheduler"))?;
        let jobs = scheduler.get_all_pending_jobs().map_err(scheduler_failure)?
            .ok_or_else(|| missing("JobScheduler.getAllPendingJobs"))?;
        let mut syncs = Vec::new();
        for job in &jobs {
            match from_job_extras(&job.extras())? {
                Some(op) => syncs.push(op),
                None => {
                    native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                        "SyncManager", "Non-sync job inside of SyncManager's namespace")
                        .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
                },
            }
        }
        Ok(syncs)
    }

    fn job_stats_for(&self, manager: &SyncManager) -> SyncResult<String> {
        // SyncManager.getJobStats always prefixes the nullable LocalService result. The
        // JobStore diagnostics themselves contain only FirstLoad/LastSave counters.
        Ok(match manager.sources().job_scheduler_internal()? {
            Some(internal) => format!("JobStats: {}", internal.persist_stats()?),
            None => "JobStats: (JobSchedulerInternal==null)".to_owned(),
        })
    }

    fn cancel_job(&self, manager: &SyncManager, op: &PersistedSyncOperation,
        why: &str) -> SyncResult<()> {
        manager.logger()?.log(format!("cancelJob: jobId={} why={why}", op.job_id))?;
        let scheduler = self.job_scheduler.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(|| missing("mJobScheduler"))?;
        scheduler.cancel(op.job_id).map_err(scheduler_failure)
    }

    fn schedule_operation(&self, manager: &SyncManager, mut operation: PersistedSyncOperation, mut delay: i64) -> SyncResult<()> {
        use native_framework::native_job_info::JobInfoBuilder as Builder;
        self.diagnostic(manager, "job.prepare_enter", format_args!(
            "user={} reason={} job_id={} operation=verify_job_scheduler", operation.target.user_id, operation.reason, operation.job_id), None);
        self.verify_job_scheduler(manager)?;
        self.diagnostic(manager, "job.prepare_return", format_args!(
            "user={} reason={} job_id={} operation=verify_job_scheduler ok=true", operation.target.user_id, operation.reason, operation.job_id), None);
        let storage = manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?;
        if !operation.flag("ignore_backoff")? {
            let backoff = storage.backoff(&operation.target);
            if backoff.map_or(false, |(time, _)| time != -1) { operation.ej_downgraded = true; }
            let backoff_delay = backoff.map_or(0, |(time, _)| if time == -1 { 0 } else { time.wrapping_sub(now()) });
            delay = delay.max(backoff_delay).max(storage.delay_until(&operation.target).wrapping_sub(now()).max(0));
        }
        match delay.cmp(&0) {
            std::cmp::Ordering::Less => delay = 0,
            std::cmp::Ordering::Greater => operation.ej_downgraded = true,
            std::cmp::Ordering::Equal => {},
        }
        let pending = self.get_all_pending_syncs(manager)?;
        self.diagnostic(manager, "job.pending_query_return", format_args!(
            "user={} reason={} job_id={} count={}", operation.target.user_id, operation.reason, operation.job_id, pending.len()), None);
        if !operation.is_periodic {
            // Active object identity, not a reconstructed job/target, is the original first check.
            self.diagnostic(manager, "job.active_check_enter", format_args!(
                "user={} reason={} job_id={}", operation.target.user_id, operation.reason, operation.job_id), None);
            for active in self.active.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter() {
                if active.operation.key == operation.key { return Ok(()); }
            }
            self.diagnostic(manager, "job.active_check_return", format_args!(
                "user={} reason={} job_id={} duplicate=false", operation.target.user_id, operation.reason, operation.job_id), None);
            operation.expected_runtime = now().wrapping_add(delay);
            let mut winner: Option<usize> = None; let mut earliest = operation.expected_runtime;
            let mut duplicate_count = 0;
            for (index, other) in pending.iter().enumerate() {
                if !other.is_periodic && other.key == operation.key { duplicate_count += 1;
                    if earliest > other.expected_runtime { winner = Some(index); earliest = other.expected_runtime; } }
            }
            if duplicate_count > 1 {
                native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                    "SyncManager", &format!("duplicates found when scheduling a sync operation: owningUid={}; owningPackage={}; source={}; adapter={}",
                        operation.owning_uid, operation.owning_package.as_deref().unwrap_or("null"), operation.source,
                        operation.target.provider.as_deref().unwrap_or("null")))
                    .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            }
            let mut inherited = 0;
            if winner.map_or(false, |index| delay == 0 && pending[index].sync_exemption < operation.sync_exemption) {
                winner = None; inherited = operation.sync_exemption;
            }
            for (index, other) in pending.iter().enumerate() {
                if !other.is_periodic && other.key == operation.key && winner != Some(index) {
                    inherited = inherited.max(other.sync_exemption); self.cancel_job(manager, other, "scheduleSyncOperationH-duplicate")?;
                }
            }
            if winner.is_some() {
                self.diagnostic(manager, "job.schedule_skip", format_args!(
                    "user={} reason={} job_id={} outcome=existing_pending_job", operation.target.user_id, operation.reason, operation.job_id), None);
                return Ok(());
            }
            if inherited > 0 { operation.sync_exemption = inherited; }
        }
        if operation.job_id == -1 {
            let scheduler = self.job_scheduler.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone().ok_or_else(|| missing("mJobScheduler"))?;
            // Independent original query: every namespace JobInfo.id occupies the ID, even
            // when its Sync extras are absent, malformed or contain a different jobId.
            let jobs = scheduler.get_all_pending_jobs().map_err(scheduler_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut next = self.next_job_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            while jobs.iter().any(|job| job.fields().id == *next)
                || self.active.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|active| active.operation.job_id == *next) {
                *next = next.wrapping_add(1);
            } operation.job_id = *next;
        }
        self.diagnostic(manager, "job.builder_enter", format_args!(
            "user={} reason={} job_id={}", operation.target.user_id, operation.reason, operation.job_id), None);
        let mut builder = Builder::new(operation.job_id, Some(("android", "com.android.server.content.SyncJobService")));
        let extras = operation.to_job_extras()?; builder.set_extras(Some(&extras));
        builder.set_required_network_type(if operation.flag("allow_metered")? { 2 } else { 1 }).map_err(CallbackFailure::new)?;
        builder.set_requires_storage_not_low(true);
        builder.set_persisted(true);
        builder.set_bias(operation.job_bias()?);
        builder.set_flags(if operation.sync_exemption != 0 { 1 << 3 } else { 0 });
        if operation.is_periodic { builder.set_periodic(operation.period_millis, operation.flex_millis)?; }
        else { if delay > 0 { builder.set_minimum_latency(delay); }
            storage.mark_pending(&operation.target, true).map_err(storage_failure)?; }
        if operation.flag("require_charging")? { builder.set_requires_charging(true); }
        let expedited = operation.flag("schedule_as_expedited_job")? && !operation.ej_downgraded;
        if expedited { builder.set_expedited(true); }
        if operation.sync_exemption == 2 { manager.sources().device_idle_temp_whitelist(crate::sync_storage::paired_string_argument(
            operation.owning_package.as_deref(), "DeviceIdle.tempWhitelist")?,
            operation.owning_uid / 100_000, i64::from(manager.constants()?.exemption_whitelist_seconds()).wrapping_mul(1000))?; }
        manager.sources().report_sync_scheduled(crate::sync_storage::paired_string_argument(
            operation.owning_package.as_deref(), "AppStandby.reportSyncScheduled")?,
            operation.owning_uid / 100_000, operation.sync_exemption != 0)?;
        let (prefetch, negative) = manager.sources().job_builder_compatibility();
        let job = builder.build(prefetch, negative).map_err(native_framework::native_job_info::Error::into_callback_failure)?;
        self.diagnostic(manager, "job.builder_return", format_args!(
            "user={} reason={} job_id={} ok=true", operation.target.user_id, operation.reason, operation.job_id), None);
        let scheduler = self.job_scheduler.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone().ok_or_else(|| missing("mJobScheduler"))?;
        let mut result = scheduler.schedule_as_package(&job, operation.owning_package.as_deref(), operation.target.user_id,
            Some(&operation.wake_lock_name())).map_err(|error| {
                let failure = scheduler_failure(error);
                self.diagnostic(manager, "job.scheduler_return", format_args!(
                    "user={} reason={} job_id={} expedited_fallback=false result=UNKNOWN", operation.target.user_id,
                    operation.reason, operation.job_id), Some(&failure));
                failure
            })?;
        self.diagnostic(manager, "job.scheduler_return", format_args!(
            "user={} reason={} job_id={} expedited_fallback=false result={result}", operation.target.user_id,
            operation.reason, operation.job_id), None);
        if result == 0 && expedited {
            operation.ej_downgraded = true; builder.set_expedited(false);
            let extras = operation.to_job_extras()?; builder.set_extras(Some(&extras));
            let (prefetch, negative) = manager.sources().job_builder_compatibility();
            result = scheduler.schedule_as_package(&builder.build(prefetch, negative).map_err(native_framework::native_job_info::Error::into_callback_failure)?,
                operation.owning_package.as_deref(), operation.target.user_id, Some(&operation.wake_lock_name())).map_err(|error| {
                    let failure = scheduler_failure(error);
                    self.diagnostic(manager, "job.scheduler_return", format_args!(
                        "user={} reason={} job_id={} expedited_fallback=true result=UNKNOWN", operation.target.user_id,
                        operation.reason, operation.job_id), Some(&failure));
                    failure
                })?;
            self.diagnostic(manager, "job.scheduler_return", format_args!(
                "user={} reason={} job_id={} expedited_fallback=true result={result}", operation.target.user_id,
                operation.reason, operation.job_id), None);
        }
        if result == 0 { native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
            "SyncManager", &format!("Failed to schedule job for {}", operation.owning_package.as_deref().unwrap_or("null"))); }
        Ok(())
    }
    fn compute_operation_state(&self, manager: &SyncManager, operation: &PersistedSyncOperation) -> SyncResult<i32> {
        let target = &operation.target;
        let account_exists = { let _monitor = self.accounts_monitor.enter(); self.running_accounts.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|account| account.user == target.user_id && account.account == target.account) };
        let state = if !account_exists { 3 } else {
            let syncable = manager.compute_syncable(Some(&target.account), target.provider.as_deref(), target.user_id, true)?;
            if syncable == 3 { 2 } else if syncable == 0 { 4 } else {
                let storage = manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?;
                if !operation.flag("ignore_settings")? && syncable >= 0
                    && !(storage.master_sync_automatically(target.user_id) && storage.get_sync_automatically(&spec(target)).map_err(storage_failure)?) { 5 } else { 0 }
            }
        };
        if state != 0 { let message = match state { 2 => "SYNC_OP_STATE_INVALID_NO_ACCOUNT_ACCESS",
            3 => "SYNC_OP_STATE_INVALID: account doesn't exist.", 4 => "SYNC_OP_STATE_INVALID: NOT_SYNCABLE",
            _ => "SYNC_OP_STATE_INVALID: disallowed by settings/network" };
            native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM, "SyncManager", message)
                .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?; }
        Ok(state)
    }
    fn periodic(&self, manager: &SyncManager, target: EndPoint, extras: Bundle, period: i64, flex: i64) -> SyncResult<()> {
        use native_framework::native_job_info::JobInfoBuilder as Builder;
        self.verify_job_scheduler(manager)?;
        let period_ms = period.wrapping_mul(1000); let flex_ms = flex.wrapping_mul(1000);
        for old in self.get_all_pending_syncs(manager)? {
            if old.is_periodic && old.target == target && crate::sync_storage::operation::extras_equal(&old.extras, &extras, true)? {
                if old.period_millis != period_ms || old.flex_millis != flex_ms {
                    let mut changed = old.with_period(period_ms, flex_ms)?; changed.job_id = old.job_id;
                    let scheduler = self.job_scheduler.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone().unwrap();
                    let original = scheduler.get_pending_job(old.job_id).map_err(scheduler_failure)?
                        .ok_or_else(|| missing("JobScheduler.getPendingJob"))?;
                    let mut builder = Builder::from_job(&original); let extras = changed.to_job_extras()?;
                    builder.set_extras(Some(&extras)); builder.set_periodic(period_ms, flex_ms)?;
                    let (prefetch, negative) = manager.sources().job_builder_compatibility();
                    scheduler.schedule_as_package(&builder.build(prefetch, negative).map_err(native_framework::native_job_info::Error::into_callback_failure)?, changed.owning_package.as_deref(),
                        changed.target.user_id, Some(&changed.wake_lock_name())).map_err(scheduler_failure)?;
                } return Ok(());
            }
        }
        let service = manager.adapters().ok_or_else(|| missing("mSyncAdapters"))?
            .get_service_info(crate::sync_storage::paired_string_argument(target.provider.as_deref(), "SyncAdaptersCache.getServiceInfo")?,
                &target.account.account_type, target.user_id).map_err(|error| error.into_callback_failure())?;
        let Some(service) = service else { return Ok(()); };
        let operation = PersistedSyncOperation::new(target.clone(), service.uid, Some(service.package_name.clone()), -4, 4,
            &extras, service.adapter.allow_parallel_syncs, true, -1, period_ms, flex_ms, 0)?;
        let state = self.compute_operation_state(manager, &operation)?;
        if state == 2 {
            let user = operation.owning_uid / 100_000;
            if !manager.sources().was_package_ever_launched(manager.package_internal()?, crate::sync_storage::paired_string_argument(
                operation.owning_package.as_deref(), "PackageManager.wasPackageEverLaunched")?, user)? { return Ok(()); }
            manager.logger()?.log("requestAccountAccess for SYNC_OP_STATE_INVALID_NO_ACCOUNT_ACCESS".to_owned())?;
            let retained = manager.retained_self(); let retry = spec(&target); let saved = extras;
            manager.sources().request_account_access(&target.account, crate::sync_storage::paired_string_argument(
                operation.owning_package.as_deref(), "AccountManager.requestAccountAccess")?, user,
                Arc::new(move |granted| { if granted { retained.update_or_add_periodic_sync(retry.clone(), period, flex, Some(saved.clone())) } else { Ok(()) } }))?;
            return Ok(());
        }
        if state != 0 { manager.logger()?.log(format!("syncOpState={state}"))?; return Ok(()); }
        self.schedule_operation(manager, operation.clone(), 0)?;
        manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?
            .report_package_change(1, operation.owning_package.as_deref(), target.user_id).map_err(storage_failure)
    }
    fn set_authority_pending(&self, manager: &SyncManager, target: &EndPoint) -> SyncResult<bool> {
        let pending = self.get_all_pending_syncs(manager)?.iter().any(|operation| !operation.is_periodic && operation.target == *target);
        manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?.mark_pending(target, pending).map_err(storage_failure)?; Ok(pending)
    }
    fn reschedule_syncs(&self, manager: &SyncManager, target: &SyncTarget, why: &str) -> SyncResult<()> {
        manager.logger()?.log(format!("rescheduleSyncs() ep={:?} why={why}", target.authority))?;
        for operation in self.get_all_pending_syncs(manager)? { if !operation.is_periodic && target.matches(&operation.target) {
            self.cancel_job(manager, &operation, why)?; self.post(Message::Schedule { operation, delay: 0 })?;
        } } Ok(())
    }
    fn active_snapshot(&self) -> Vec<ActiveBinding> {
        self.active.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn still_active(&self, context: &Arc<ActiveSyncContext>) -> bool {
        self.active.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter()
            .any(|entry| Arc::ptr_eq(&entry.context, context))
    }
    fn monitor_context(&self, manager: &SyncManager, context: Arc<ActiveSyncContext>) -> SyncResult<()> {
        let bytes = manager.sources().uid_rx_bytes(context.adapter_uid)?.wrapping_add(manager.sources().uid_tx_bytes(context.adapter_uid)?);
        *context.last_poll.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = (bytes, now());
        let options = MessageOptions { what: 8, object_token: Some(context.message_token), ..Default::default() };
        match self.messages.get().ok_or_else(|| missing("mSyncHandler"))?.send_delayed(self.delivery(Message::Monitor(context))?, 60_000, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn close_active(&self, manager: &SyncManager, context: &Arc<ActiveSyncContext>) -> SyncResult<()> {
        let bound = { let mut bound = context.bound.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let was = *bound; if was { *bound = false; } was };
        if bound {
            manager.logger()?.log(format!("unbindService for {}", context.operation.job_id))?;
            let binding = self.active_snapshot().into_iter().find(|entry| Arc::ptr_eq(&entry.context, context))
                .expect("same active binding until original close completes");
            manager.sources().activity_thread().unbind_service_from_context(manager.context()?, &binding.connection)
                .map_err(|error| error.into_callback_failure())?;
            let event = context.event_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            // Normal bound path set mEventName before noteStart. The existing nullable Battery
            // object is dereferenced here, never replaced with a lookup or a successful no-op.
            let event = event.ok_or_else(|| missing("mEventName"))?;
            ignore_checked_remote(manager.sources().battery_sync_finish(manager.battery()?, &event, context.adapter_uid))?;
        }
        context.wake.release().map_err(binder_failure)?;
        context.wake.set_work_source_uid(None).map_err(binder_failure)?;
        self.active.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|entry| !Arc::ptr_eq(&entry.context, context));
        manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?
            .remove_active_sync(context.sync_info.get().ok_or_else(|| missing("mSyncInfo"))?).map_err(storage_failure)?;
        self.messages.get().unwrap().handler().remove_messages_with_token(8, Some(context.message_token)).map_err(CallbackFailure::new)?;
        Ok(())
    }
    fn dispatch_operation(&self, manager: &SyncManager, operation: PersistedSyncOperation) -> SyncResult<bool> {
        if operation.sync_exemption != 0 { manager.sources().report_exempted_sync_start(crate::sync_storage::paired_string_argument(
            operation.owning_package.as_deref(), "AppStandby.reportExemptedSyncStart")?, operation.owning_uid / 100_000)?; }
        let service = manager.adapters().ok_or_else(|| missing("mSyncAdapters"))?.get_service_info(
            crate::sync_storage::paired_string_argument(operation.target.provider.as_deref(), "SyncAdaptersCache.getServiceInfo")?,
            &operation.target.account.account_type, operation.target.user_id).map_err(|error| error.into_callback_failure())?;
        let Some(service) = service else {
            manager.logger()?.log(format!("dispatchSyncOperation() failed: no sync adapter info for {:?}", operation.target))?;
            manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?.remove_authority(&operation.target).map_err(storage_failure)?;
            return Ok(false);
        };
        let storage = manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?;
        let history = storage.insert_start_sync_event(&operation, native_system::current_time_millis()).map_err(storage_failure)?;
        let key = operation.wake_lock_name();
        let cached = self.wake_locks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&key).cloned();
        let wake = match cached { Some(wake) => wake, None => {
            let wake = Arc::new(manager.power()?.new_wake_lock(1, &format!("*sync*/{key}")).map_err(binder_failure)?);
            wake.set_reference_counted(false);
            self.wake_locks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key, wake.clone()); wake
        } };
        let start = now();
        let context = Arc::new_cyclic(|self_reference| ActiveSyncContext {
            self_reference: self_reference.clone(), owner: self.self_reference.get().unwrap().clone(), manager: Arc::downgrade(&manager.retained_self()),
            operation, history_id: history, start_time: start, timeout_start: start, adapter_uid: service.uid,
            adapter: Mutex::new(None), bound: Mutex::new(false), linked: Mutex::new(false), event_name: Mutex::new(None),
            wake: wake.clone(), sync_info: OnceCell::new(), endpoint: OnceCell::new(), death: OnceCell::new(),
            last_poll: Mutex::new((0, 0)), message_token: native_framework::native_handler_runtime::ObjectToken::new(),
        });
        wake.set_work_source_uid(Some(service.uid)).map_err(binder_failure)?; wake.acquire().map_err(binder_failure)?;
        let endpoint = native_framework::native_content_runtime::sync_adapter::sync_context_endpoint(context.clone());
        let _ = context.endpoint.set(Strong::downgrade(&endpoint));
        let weak = Arc::downgrade(&context);
        let _ = context.death.set(native_framework::native_binder_death::BinderDeathRecipient::new_fallible(move |_| {
            let context = weak.upgrade().expect("original linked ASC retained until unlink/death");
            context.owner().post(Message::Finished { context, result: None })
        }));
        let info = storage.add_active_sync(&context.operation, context.start_time).map_err(storage_failure)?;
        let _ = context.sync_info.set(info);
        let connection = manager.sources().activity_thread().service_connection(context.clone());
        let binding = ActiveBinding { context: context.clone(), endpoint, connection };
        self.active.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(binding.clone());
        self.monitor_context(manager, context.clone())?;
        let intent = adapter_intent(manager, &service.package_name, &service.class_name, context.operation.target.user_id)?;
        *context.bound.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        let bound = manager.sources().activity_thread().bind_service_from_context(manager.context()?, &binding.connection,
            BindServiceRequest { intent, user_id: context.operation.target.user_id, flags: 0x15, instance_name: None })
            .map_err(|error| error.into_callback_failure())?;
        manager.logger()?.log(format!("bindService() returned=true for {}", context.operation.job_id))?;
        if !bound { *context.bound.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = false;
            manager.logger()?.log(format!("dispatchSyncOperation() failed: bind failed. target: {}", service.class_name))?;
            native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                "SyncManager", &format!("Bind attempt failed - target: {}/{}", service.package_name, service.class_name));
            self.close_active(manager, &context)?; return Ok(false);
        }
        let event = context.operation.wake_lock_name();
        *context.event_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(event.clone());
        ignore_checked_remote(manager.sources().battery_sync_start(manager.battery()?, &event, context.adapter_uid))?;
        Ok(true)
    }
    fn run_bound(&self, manager: &SyncManager, context: Arc<ActiveSyncContext>, endpoint: binder::SpIBinder) -> SyncResult<()> {
        let run = || -> SyncResult<()> {
            *context.linked.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = true;
            context.death.get().unwrap().link(&endpoint).map_err(|error| binder_failure(error.original_link_exception_status()))?;
            if manager.logger()?.enabled() { manager.logger()?.log(format!("Sync start: account={:?} authority={} reason={} adapter={}",
                context.operation.target.account, context.operation.target.provider.as_deref().unwrap_or("null"), context.operation.reason,
                context.adapter.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()))?; }
            let adapter = SyncAdapter::from_binder(endpoint).map_err(|error| error.original)?;
            *context.adapter.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(adapter.clone());
            let extras = context.operation.extras.shallow_copy().map_err(|error| binder_failure(binder::Status::from(error)))?;
            adapter.start_sync(&context.context_endpoint()?, crate::sync_storage::paired_string_argument(
                context.operation.target.provider.as_deref(), "SyncAdapter.startSync")?, &context.operation.target.account, &extras)
                .map_err(|error| error.original)?;
            manager.logger()?.log("Sync is running now...".to_owned())
        };
        match run() { Ok(()) => Ok(()), Err(error) => {
            let status = native_framework::native_binder_death::failure::callback_failure_to_status(error);
            let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
            let error = binder_failure(status);
            if remote {
                manager.logger()?.log(format!("Sync failed with RemoteException: {error}"))?;
                original_log(&error, 3, "maybeStartNextSync: caught a RemoteException, rescheduling")?;
                self.close_active(manager, &context)?; self.increase_backoff(manager, &context.operation.target)?;
                self.schedule_operation(manager, context.operation.clone(), 0)
            } else if native_throwable_sdk::borrowed_readout(&error).map_or(false, |readout| readout.operations.runtime_exception) {
                manager.logger()?.log(format!("Sync failed with RuntimeException: {error}"))?;
                self.close_active(manager, &context)?;
                original_log(&error, 6, "Caught RuntimeException while starting the sync")
            } else { Err(error) }
        } }
    }
    fn start_sync(&self, manager: &SyncManager, operation: PersistedSyncOperation) -> SyncResult<()> {
        manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?.set_clock_valid();
        crate::sync_storage::job_service::SyncJobService::mark_sync_started(operation.job_id);
        if operation.is_periodic {
            if self.get_all_pending_syncs(manager)?.iter().any(|other| other.source_periodic_id == operation.job_id) {
                return crate::sync_storage::job_service::SyncJobService::call_job_finished(operation.job_id, false, "periodic sync, pending"); }
            if self.active_snapshot().iter().any(|other| other.operation.source_periodic_id == operation.job_id) {
                return crate::sync_storage::job_service::SyncJobService::call_job_finished(operation.job_id, false, "periodic sync, already running"); }
            let storage = manager.storage().unwrap();
            if storage.backoff(&operation.target).map_or(false, |(time, _)| time != -1 && time > now())
                || storage.delay_until(&operation.target) > now() { return self.defer_sync(manager, operation, 0, "backing off"); }
        }
        for active in self.active_snapshot() {
            if active.operation.conflicts(&operation)? {
                if active.operation.job_bias()? >= operation.job_bias()? {
                    return self.defer_sync(manager, operation, 10_000, "delay on conflict");
                }
                let deferred = active.operation.clone();
                self.finish_sync(manager, None, active.context)?;
                self.defer_sync(manager, deferred, 10_000, "preempted")?; break;
            }
        }
        let state = self.compute_operation_state(manager, &operation)?;
        if state != 0 { return crate::sync_storage::job_service::SyncJobService::call_job_finished(operation.job_id, false, &format!("invalid op state: {state}")); }
        let target = operation.target.clone(); let job_id = operation.job_id;
        if !self.dispatch_operation(manager, operation)? {
            crate::sync_storage::job_service::SyncJobService::call_job_finished(job_id, false, "dispatchSyncOperation() failed")?;
        }
        self.set_authority_pending(manager, &target).map(|_| ())
    }
    fn defer_sync(&self, manager: &SyncManager, operation: PersistedSyncOperation, delay: i64, why: &str) -> SyncResult<()> {
        manager.logger()?.log(format!("deferSyncH() sync. op={} delay={delay} why={why}", operation.job_id))?;
        crate::sync_storage::job_service::SyncJobService::call_job_finished(operation.job_id, false, why)?;
        if operation.is_periodic { if let Some(operation) = operation.one_time()? { self.schedule_operation(manager, operation, delay)?; } }
        else { self.cancel_job(manager, &operation, "deferSyncH()")?; self.schedule_operation(manager, operation, delay)?; } Ok(())
    }
    fn clear_backoff(&self, manager: &SyncManager, target: &EndPoint, why: &str) -> SyncResult<()> {
        let storage = manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?;
        if storage.backoff(target) == Some((-1, -1)) { return Ok(()); }
        storage.set_backoff(&spec(target), -1, -1).map_err(storage_failure)?;
        self.reschedule_syncs(manager, &spec(target), why)
    }
    fn increase_backoff(&self, manager: &SyncManager, target: &EndPoint) -> SyncResult<()> {
        let storage = manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?;
        let previous = storage.backoff(target); let time = now();
        if previous.map_or(false, |(until, _)| time < until) { return Ok(()); }
        let constants = manager.constants()?;
        let mut delay = previous.map_or(-1, |(_, delay)| ((delay as f32) * constants.retry_increase_factor()) as i64);
        if delay <= 0 {
            let initial = i64::from(constants.initial_retry_seconds()).wrapping_mul(1000);
            let spread = ((initial as f64) * 1.1) as i64 - initial;
            if spread > i64::from(i32::MAX) { return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"the difference between the maxValue and the minValue must be less than 2147483647".to_utf16_vec()))); }
            delay = initial.wrapping_add(i64::from(native_framework::JavaRandom::new(time).next_int(spread as i32)
                ?));
        }
        delay = delay.min(i64::from(constants.max_retry_seconds()).wrapping_mul(1000));
        storage.set_backoff(&spec(target), time.wrapping_add(delay), delay).map_err(storage_failure)?;
        self.reschedule_syncs(manager, &spec(target), "increaseBackoffSetting")
    }
    fn finish_sync(&self, manager: &SyncManager, result: Option<AdapterResult>, context: Arc<ActiveSyncContext>) -> SyncResult<()> {
        let mut operation = context.operation.clone(); let target = operation.target.clone();
        if *context.linked.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            let adapter = context.adapter.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone().ok_or_else(|| missing("mSyncAdapter"))?;
            context.death.get().unwrap().unlink(&adapter.as_binder()).map_err(|error| binder_failure(error.unlink_exception_status()))?;
            *context.linked.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = false;
        }
        let elapsed = now().wrapping_sub(context.start_time);
        manager.logger()?.log(format!("runSyncFinishedOrCanceledH() op={} result={}", operation.job_id, result.is_some()))?;
        let history;
        if let Some(result) = &result {
            self.close_active(manager, &context)?;
            if !operation.is_periodic { self.cancel_job(manager, &operation, "runSyncFinishedOrCanceledH()-finished")?; }
            if !result.has_error() {
                history = "success";
                self.clear_backoff(manager, &target, "sync success")?;
                if operation.source_periodic_id != -1 { for periodic in self.get_all_pending_syncs(manager)? {
                    if periodic.is_periodic && periodic.target == target
                        && operation.period_millis == periodic.period_millis && operation.flex_millis == periodic.flex_millis
                        && crate::sync_storage::operation::extras_equal(&operation.extras, &periodic.extras, true)? {
                        self.schedule_operation(manager, periodic, 0)?; break;
                    }
                } }
            } else {
                native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
                    "SyncManager", &format!("failed sync operation {} {:?}", operation.key, result));
                operation.retries = operation.retries.wrapping_add(1);
                if operation.retries > manager.constants()?.max_retries_with_standby_exemption() { operation.sync_exemption = 0; }
                self.increase_backoff(manager, &target)?;
                if operation.is_periodic {
                    if let Some(operation) = operation.one_time()? { self.post(Message::Schedule { operation, delay: 0 })?; }
                } else {
                    operation.remove_extra("ignore_backoff")?; operation.ej_downgraded = true;
                    if !operation.flag("do_not_retry")? || result.sync_already_in_progress {
                        if operation.flag("upload")? && !result.sync_already_in_progress {
                            operation.remove_extra("upload")?; self.schedule_operation(manager, operation.clone(), 0)?;
                        } else if !result.too_many_retries {
                            if result.made_some_progress() { self.schedule_operation(manager, operation.clone(), 0)?; }
                            else if result.sync_already_in_progress { self.schedule_operation(manager, operation.clone(), 10_000)?; }
                            else if result.has_soft_error() { self.schedule_operation(manager, operation.clone(), 0)?; }
                        }
                    }
                }
                history = if result.sync_already_in_progress { "already-in-progress" }
                    else if result.stats.num_auth_exceptions > 0 { "authentication-error" }
                    else if result.stats.num_io_exceptions > 0 { "io-error" }
                    else if result.stats.num_parse_exceptions > 0 { "parse-error" }
                    else if result.stats.num_conflict_detected_exceptions > 0 { "conflict" }
                    else if result.too_many_deletions { "too-many-deletions" }
                    else if result.too_many_retries { "too-many-retries" } else { "internal-error" };
            }
            let absolute = result.delay_until.wrapping_mul(1000); let wall = native_system::current_time_millis();
            let until = if absolute > wall { now().wrapping_add(absolute.wrapping_sub(wall)) } else { 0 };
            manager.storage().unwrap().set_delay_until(&target, until).map_err(storage_failure)?;
            self.reschedule_syncs(manager, &spec(&target), &format!("delayUntil newDelayUntilTime: {until}"))?;
        } else {
            if !operation.is_periodic { self.cancel_job(manager, &operation, "runSyncFinishedOrCanceledH()-canceled")?; }
            let adapter = context.adapter.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(adapter) = adapter { match adapter.cancel_sync(&context.context_endpoint()?) {
                Ok(()) => manager.logger()?.log("Canceled".to_owned())?, Err(error) if error.remote => {
                    manager.logger()?.log(format!("RemoteException {}", error.original))?;
                }, Err(error) => return Err(error.original),
            } }
            history = "canceled"; self.close_active(manager, &context)?;
        }
        manager.storage().unwrap().stop_sync_event(context.history_id, elapsed, history, 0, 0,
            operation.owning_package.as_deref(), target.user_id).map_err(storage_failure)?;
        if result.as_ref().map_or(false, |result| result.too_many_deletions) {
            // The separately unapproved real too-many-deletes Activity/Notification path is
            // not replaced by a false activity availability or a fabricated notification.
            return pending("original SyncActivityTooManyDeletes availability/notification consumer (P1)");
        } else {
            let hash = |text: &str| text.encode_utf16().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)));
            let account_hash = 17i32.wrapping_mul(31).wrapping_add(hash(&target.account.name)).wrapping_mul(31).wrapping_add(hash(&target.account.account_type));
            manager.notification()?.cancel_as_user(Some(&(account_hash ^ hash(target.provider.as_deref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?)).to_string()), 18, target.user_id)?;
        }
        if result.as_ref().map_or(false, |result| result.full_sync_requested) {
            let operation = PersistedSyncOperation::new(target, operation.owning_uid, operation.owning_package, operation.reason,
                operation.source, &Bundle::empty(), operation.allow_parallel, false, -1, 0, 0, operation.sync_exemption)?;
            self.schedule_operation(manager, operation, 0)?;
        }
        Ok(())
    }

    fn cleanup_jobs(&self, manager: &SyncManager) -> SyncResult<()> {
        let ops = self.get_all_pending_syncs(manager)?;
        let mut seen = std::collections::BTreeSet::new();
        for original in &ops {
            if !seen.insert(original.key.clone()) { continue; }
            // AOSP walks the original snapshot once for each first-seen key. Jobs already
            // cancelled remain in that snapshot and are cancelled again for later matches.
            for duplicate in &ops {
                if std::ptr::eq(original, duplicate) || original.key != duplicate.key {
                    continue;
                }
                manager.logger()?.log(format!("Removing duplicate sync: {}", duplicate.job_id))?;
                self.cancel_job(manager, duplicate, &format!(
                    "cleanupJobs() x={} y={}", original.job_id, duplicate.job_id))?;
            }
        }
        Ok(())
    }

    fn handle(&self, manager: &SyncManager, message: Message) -> SyncResult<()> {
        let fields = message.diagnostic_fields();
        if let Some((user, reason, job)) = fields { self.diagnostic(manager, "dispatch.connection_enter",
            format_args!("what={} user={user:?} reason={reason:?} job_id={job:?}", message.what()), None); }
        let connected = self.read_connection(manager)?;
        *self.connected.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = connected;
        if let Some((user, reason, job)) = fields { self.diagnostic(manager, "dispatch.connection_return",
            format_args!("what={} user={user:?} reason={reason:?} job_id={job:?} connected={connected}", message.what()), None); }
        match message {
            Message::CleanupJobs => self.cleanup_jobs(manager),
            Message::Schedule { operation, delay } => self.schedule_operation(manager, operation, delay),
            Message::StartSync(operation) => self.start_sync(manager, operation),
            Message::StopSync { operation, reschedule, backoff } => {
                if let Some(context) = self.active_snapshot().into_iter().find(|active| active.operation.job_id == operation.job_id) {
                    self.finish_sync(manager, None, context.context)?;
                    if backoff { self.increase_backoff(manager, &operation.target)?; }
                    if reschedule { let operation = if operation.is_periodic { operation.one_time()? } else { Some(operation) };
                        if let Some(operation) = operation { self.schedule_operation(manager, operation, 0)?; } }
                }
                Ok(())
            },
            Message::AccountsUpdated(target) => {
                let _monitor = self.accounts_monitor.enter();
                self.diagnostic(manager, "accounts.authority_enter", format_args!("what=9"), None);
                let accounts = manager.sources().sync_account_authority()?;
                let old = self.running_accounts.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                self.diagnostic(manager, "accounts.running_query_enter", format_args!("what=9"), None);
                let running = accounts.running_accounts()?.into_iter()
                    .map(|(account, user)| AccountAndUser { account, user: user as i32 })
                    .collect::<Vec<_>>();
                *self.running_accounts.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = running.clone();
                self.diagnostic(manager, "accounts.running_commit", format_args!("what=9 count={}", running.len()), None);
                manager.logger()?.log(format!("updateRunningAccountsH: {} accounts", running.len()))?;
                let storage = manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?;
                // UserManager.getAliveUsers already excludes partial users in the retained
                // Context manager. A removed account invokes authority callbacks before
                // storage deletes or persists it.
                self.diagnostic(manager, "accounts.stale_users_query_enter", format_args!("what=9"), None);
                for user in manager.user_manager()?.alive_user_ids().map_err(binder_failure)? {
                    self.diagnostic(manager, "accounts.stale_query_enter", format_args!("what=9 user={user}"), None);
                    let op_package = manager.context()?.op_package_name().map_err(binder_failure)?;
                    let current = accounts.accounts_for_user(user as u32, &op_package)?;
                    self.diagnostic(manager, "accounts.stale_remove_enter", format_args!("what=9 user={user} count={}", current.len()), None);
                    storage.remove_stale_accounts(Some(&current), user)
                        .map_err(storage_failure)?;
                    self.diagnostic(manager, "accounts.stale_remove_return", format_args!("what=9 user={user} ok=true"), None);
                }
                for context in self.active_snapshot() {
                    if !running.iter().any(|account| account.user == context.operation.target.user_id
                        && account.account == context.operation.target.account) {
                        native_framework::native_log_output::debug_record(native_framework::native_log_output::MAIN,
                            "SyncManager", "canceling sync since the account is no longer running");
                        let job_id = context.operation.job_id;
                        self.post(Message::Finished { context: context.context, result: None })?;
                        self.diagnostic(manager, "accounts.active_cancel_post_return", format_args!(
                            "what=9 job_id={job_id} post_return=true accepted=UNKNOWN"), None);
                    }
                }
                if let Some(target) = &target {
                    let added = running.iter().any(|new| !old.iter().any(|previous|
                        previous.user == new.user && previous.account == new.account));
                    self.diagnostic(manager, "accounts.backup_decision", format_args!(
                        "what=9 user={} target_present=true account_added={added}", target.user), None);
                    if added {
                        manager.sources().account_added_backup(manager.context()?, target.user)?;
                        self.diagnostic(manager, "accounts.backup_return", format_args!("what=9 user={} ok=true", target.user), None);
                    }
                } else {
                    self.diagnostic(manager, "accounts.backup_decision", format_args!("what=9 target_present=false"), None);
                }
                // AOSP exits mAccountsLock before querying the persisted JobStore.
                drop(_monitor);
                self.diagnostic(manager, "accounts.all_query_enter", format_args!("what=9"), None);
                let all = accounts.all_accounts()?.into_iter()
                    .map(|(account, user)| AccountAndUser { account, user: user as i32 })
                    .collect::<Vec<_>>();
                self.diagnostic(manager, "accounts.all_query_return", format_args!("what=9 count={}", all.len()), None);
                self.diagnostic(manager, "accounts.jobs_query_enter", format_args!("what=9"), None);
                let pending = self.get_all_pending_syncs(manager)?;
                self.diagnostic(manager, "accounts.jobs_query_return", format_args!("what=9 count={}", pending.len()), None);
                for op in pending {
                    if !all.iter().any(|entry| entry.user == op.target.user_id
                        && entry.account == op.target.account) {
                        manager.logger()?.log(format!("canceling stale sync job {}", op.job_id))?;
                        self.diagnostic(manager, "accounts.stale_job_cancel_enter", format_args!("what=9 job_id={}", op.job_id), None);
                        self.cancel_job(manager, &op, "updateRunningAccountsH()")?;
                        self.diagnostic(manager, "accounts.stale_job_cancel_return", format_args!("what=9 job_id={} ok=true", op.job_id), None);
                    }
                }
                if let Some(target) = target {
                    self.schedule(manager, SyncRequest { account: target.account,
                        user_id: target.user, reason: -2, authority: target.provider,
                        extras: None, target_sync_state: -1, sync_exemption: 0,
                        calling_uid: native_framework::native_process_uid::my_uid(),
                        calling_pid: -4, calling_package: None }, 0)?;
                } else {
                    self.diagnostic(manager, "accounts.schedule_skip", format_args!("what=9 outcome=no_target"), None);
                }
                Ok(())
            },
            Message::Cancel { target, extras, why } => {
                for context in self.active_snapshot() {
                    if !target.matches(&context.operation.target) { continue; }
                    if let Some(extras) = &extras { if !crate::sync_storage::operation::extras_equal(&context.operation.extras, extras, false)? { continue; } }
                    crate::sync_storage::job_service::SyncJobService::call_job_finished(context.operation.job_id, false, &why)?;
                    self.finish_sync(manager, None, context.context)?;
                }
                Ok(())
            },
            Message::Periodic { target, extras, period, flex } => self.periodic(manager, target, extras, period, flex),
            Message::RemovePeriodic { target, extras, why } => {
                let extras = extras.unwrap_or_else(Bundle::empty);
                for periodic in self.get_all_pending_syncs(manager)? {
                    if !periodic.is_periodic || !target.matches(&periodic.target)
                        || !crate::sync_storage::operation::extras_equal(&periodic.extras, &extras, true)? { continue; }
                    for operation in self.get_all_pending_syncs(manager)? {
                        if operation.job_id == periodic.job_id || operation.source_periodic_id == periodic.job_id {
                            if let Some(active) = self.active_snapshot().into_iter().find(|active| active.operation.job_id == periodic.job_id) {
                                crate::sync_storage::job_service::SyncJobService::call_job_finished(periodic.job_id, false, "removePeriodicSyncInternalH")?;
                                self.finish_sync(manager, None, active.context)?;
                            }
                            self.cancel_job(manager, &operation, &why)?;
                        }
                    }
                } Ok(())
            },
            Message::Connected { context, endpoint } => {
                if self.still_active(&context) { self.run_bound(manager, context, endpoint) } else { Ok(()) }
            },
            Message::Disconnected(context) => {
                if !self.still_active(&context) { return Ok(()); }
                let adapter = context.adapter.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                if let Some(adapter) = adapter { match adapter.cancel_sync(&context.context_endpoint()?) {
                    Ok(()) => manager.logger()?.log("Canceled".to_owned())?,
                    Err(error) if error.remote => manager.logger()?.log(format!("RemoteException {}", error.original))?,
                    Err(error) => return Err(error.original),
                } }
                let mut result = AdapterResult::default(); result.stats.num_io_exceptions = result.stats.num_io_exceptions.wrapping_add(1);
                crate::sync_storage::job_service::SyncJobService::call_job_finished(context.operation.job_id, false, "service disconnected")?;
                self.finish_sync(manager, Some(result), context)
            },
            Message::Finished { context, result } => {
                if !self.still_active(&context) { return Ok(()); }
                crate::sync_storage::job_service::SyncJobService::call_job_finished(context.operation.job_id, false, "sync finished")?;
                self.finish_sync(manager, result, context)
            },
            Message::Monitor(context) => {
                let transferred = manager.sources().uid_rx_bytes(context.adapter_uid)?.wrapping_add(manager.sources().uid_tx_bytes(context.adapter_uid)?);
                let old = context.last_poll.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0;
                if transferred.wrapping_sub(old) <= 10 {
                    native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN, "SyncManager",
                        &format!("Detected sync making no progress for {}. cancelling.", context.operation.key));
                    crate::sync_storage::job_service::SyncJobService::call_job_finished(context.operation.job_id, false, "no network activity")?;
                    self.finish_sync(manager, None, context)
                } else { self.monitor_context(manager, context) }
            },
        }
    }

    fn update_time_tracker(&self) {
        let syncing = !self.active.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty();
        let mut tracker = self.tracker.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if syncing == tracker.last_was_syncing { return; }
        let now = native_framework::native_system_clock_client::elapsed_realtime();
        if syncing { tracker.when_started = now; }
        else { tracker.time_spent = tracker.time_spent.wrapping_add(now.wrapping_sub(tracker.when_started)); }
        tracker.last_was_syncing = syncing;
    }
}

// Each queued message retains its original manager/handler through dispatch/cancellation.
// The resident dispatcher has no strong owner back-edge or permanent self-cycle.
struct Delivery { manager: Arc<SyncManager>, owner: Arc<SyncExecutionOwner>, message: Message }
struct Dispatcher;
impl TypedEventDispatcher<Delivery> for Dispatcher {
    fn dispatch(&self, delivery: Delivery) {
        self.try_dispatch(delivery).expect("SyncHandler dispatch uses fallible Runtime entry");
    }
    fn try_dispatch(&self, delivery: Delivery) -> SyncResult<()> {
        let Delivery { manager, owner, message } = delivery;
        if matches!(message, Message::CleanupJobs) {
            // AOSP posts cleanup as a Runnable, not SyncHandler.handleMessage.
            return owner.cleanup_jobs(&manager);
        }
        let fields = message.diagnostic_fields();
        let what = message.what();
        if let Some((user, reason, job)) = fields { owner.diagnostic(&manager, "dispatch.enter",
            format_args!("what={what} user={user:?} reason={reason:?} job_id={job:?}"), None); }
        // SyncHandler.handleMessage acquires outside try and releases in finally. A release
        // exception replaces a pending dispatch error, as in Java; neither is swallowed.
        let wake_lock = manager.wake_lock().ok_or_else(|| missing("mSyncManagerWakeLock")).map_err(|failure| {
            if let Some((user, reason, job)) = fields { owner.diagnostic(&manager, "dispatch.return",
                format_args!("what={what} user={user:?} reason={reason:?} job_id={job:?} operation=wake_lock_lookup finally_entered=false"), Some(&failure)); }
            failure
        })?;
        wake_lock.acquire().map_err(|status| {
            let failure = binder_failure(status);
            if let Some((user, reason, job)) = fields {
                owner.diagnostic(&manager, "dispatch.acquire_return",
                    format_args!("what={what} user={user:?} reason={reason:?} job_id={job:?} ok=false"), Some(&failure));
                owner.diagnostic(&manager, "dispatch.return",
                    format_args!("what={what} user={user:?} reason={reason:?} job_id={job:?} operation=acquire finally_entered=false"), Some(&failure));
            }
            failure
        })?;
        if let Some((user, reason, job)) = fields { owner.diagnostic(&manager, "dispatch.acquire_return",
            format_args!("what={what} user={user:?} reason={reason:?} job_id={job:?} ok=true"), None); }
        let result = owner.handle(&manager, message);
        if let Some((user, reason, job)) = fields { owner.diagnostic(&manager, "dispatch.body_return",
            format_args!("what={what} user={user:?} reason={reason:?} job_id={job:?} ok={}", result.is_ok()), result.as_ref().err()); }
        owner.update_time_tracker();
        if let Some((user, reason, job)) = fields { owner.diagnostic(&manager, "dispatch.tracker_return",
            format_args!("what={what} user={user:?} reason={reason:?} job_id={job:?} ok=true"), None); }
        wake_lock.release().map_err(|status| {
            let failure = binder_failure(status);
            if let Some((user, reason, job)) = fields {
                owner.diagnostic(&manager, "dispatch.release_return",
                    format_args!("what={what} user={user:?} reason={reason:?} job_id={job:?} ok=false"), Some(&failure));
                owner.diagnostic(&manager, "dispatch.return",
                    format_args!("what={what} user={user:?} reason={reason:?} job_id={job:?} winner=release ok=false"), Some(&failure));
            }
            failure
        })?;
        if let Some((user, reason, job)) = fields {
            owner.diagnostic(&manager, "dispatch.release_return",
                format_args!("what={what} user={user:?} reason={reason:?} job_id={job:?} ok=true"), None);
            owner.diagnostic(&manager, "dispatch.return",
                format_args!("what={what} user={user:?} reason={reason:?} job_id={job:?} winner=body ok={}", result.is_ok()), result.as_ref().err());
        }
        result
    }
}

impl SyncExecution for SyncExecutionOwner {
    fn clear_scheduled(&self, manager: &SyncManager, target: SyncTarget) -> SyncResult<()> {
        for operation in self.get_all_pending_syncs(manager)? { if !operation.is_periodic && target.matches(&operation.target) {
            self.cancel_job(manager, &operation, "clearScheduledSyncOperations")?;
            manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?.mark_pending(&operation.target, false).map_err(storage_failure)?;
        } }
        manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?.set_backoff(&target, -1, -1).map_err(storage_failure)
    }
    fn cancel_scheduled(&self, manager: &SyncManager, target: SyncTarget, extras: Bundle) -> SyncResult<()> {
        for operation in self.get_all_pending_syncs(manager)? { if !operation.is_periodic && target.matches(&operation.target)
            && crate::sync_storage::operation::extras_equal(&operation.extras, &extras, false)? {
            self.cancel_job(manager, &operation, "cancelScheduledSyncOperation")?;
        } }
        let pending = self.get_all_pending_syncs(manager)?.iter().any(|op| !op.is_periodic && target.matches(&op.target));
        manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?
            .mark_pending_target(&target, pending).map_err(storage_failure)?;
        if !pending { manager.storage().unwrap().set_backoff(&target, -1, -1).map_err(storage_failure)?; } Ok(())
    }
    fn cancel_active(&self, target: SyncTarget, extras: Option<Bundle>, why: &str) -> SyncResult<()> {
        self.post(Message::Cancel { target, extras, why: why.to_owned() })
    }
    fn update_periodic(&self, target: SyncTarget, period: i64, flex: i64, extras: Option<Bundle>) -> SyncResult<()> {
        let target = EndPoint { account: target.account.ok_or_else(|| missing("target.account"))?,
            provider: target.authority, user_id: target.user };
        self.post(Message::Periodic { target, extras: extras.unwrap_or_else(Bundle::empty), period, flex })
    }
    fn remove_periodic(&self, target: SyncTarget, extras: Option<Bundle>, why: &str) -> SyncResult<()> {
        self.post(Message::RemovePeriodic { target, extras, why: why.to_owned() })
    }
    fn periodic_syncs(&self, manager: &SyncManager, target: SyncTarget)
        -> SyncResult<Vec<native_framework::native_content_runtime::sync_types::SyncRequest>> {
        self.get_all_pending_syncs(manager)?.into_iter().filter(|op| op.is_periodic && target.matches(&op.target))
            .map(|op| Ok(native_framework::native_content_runtime::sync_types::SyncRequest {
                account: Some(op.target.account), authority: op.target.provider,
                extras: Some(op.extras.shallow_copy().map_err(|error| binder_failure(binder::Status::from(error)))?),
                is_periodic: true, run_time_seconds: op.period_millis / 1000, flex_time_seconds: 0 })).collect()
    }
    fn post_start_sync(&self, operation: PersistedSyncOperation) -> SyncResult<()> {
        SyncExecutionOwner::post_start_sync(self, operation)
    }
    fn post_stop_sync(&self, operation: PersistedSyncOperation,
        reschedule: bool, backoff: bool) -> SyncResult<()> {
        SyncExecutionOwner::post_stop_sync(self, operation, reschedule, backoff)
    }
    fn attach_handler(self: Arc<Self>, manager: Arc<SyncManager>, handler: &Handler) {
        let _ = self.self_reference.set(Arc::downgrade(&self));
        let _ = self.manager_reference.set(Arc::downgrade(&manager));
        let _ = self.messages.set(handler.typed(Arc::new(Dispatcher)));
    }
    fn schedule_sync(&self, manager: &SyncManager, request: SyncRequest) -> SyncResult<()> {
        self.schedule(manager, request, 0)
    }
    fn schedule_sync_with_ready(&self, manager: &SyncManager, request: SyncRequest, delay: i64, check_ready: bool) -> SyncResult<()> {
        let (reason, user) = (request.reason, request.user_id);
        let result = self.schedule_with_ready(manager, request, delay, check_ready);
        if matches!(reason, -2 | -8) { self.diagnostic(manager, "schedule.request_return",
            format_args!("reason={reason} user={user} check_ready={check_ready}"), result.as_ref().err()); }
        result
    }
    fn schedule_local_sync(&self, manager: &SyncManager, request: LocalSyncRequest) -> SyncResult<()> {
        let extras = Bundle::from_typed_entries(&[BundleWriteEntry {
            key: "upload", value: BundleWriteValue::Boolean(true) }])
            .map_err(CallbackFailure::new)?;
        let delay = local_sync_delay()?;
        self.schedule(manager, SyncRequest { account: None, user_id: request.user_id,
            reason: request.uid as i32, authority: Some(request.authority), extras: Some(extras),
            target_sync_state: -2, sync_exemption: request.exemption, calling_uid: request.uid as i32,
            calling_pid: request.pid, calling_package: Some(request.package) }, delay)
    }
    fn add_periodic(&self, _manager: &SyncManager, target: &EndPoint, extras: Bundle,
        period: i64, flex: i64) -> SyncResult<()> {
        self.post(Message::Periodic { target: target.clone(), extras, period, flex })
    }
    fn remove_authority(&self, manager: &SyncManager, target: &EndPoint, why: &str) -> SyncResult<()> {
        manager.logger()?.log(format!("removeSyncsForAuthority: {target:?}{why}"))?;
        for op in self.get_all_pending_syncs(manager)? {
            if op.target == *target {
                self.cancel_job(manager, &op, why)?;
            }
        }
        Ok(())
    }
    fn connectivity_changed(&self, manager: &SyncManager) -> SyncResult<()> {
        let was_connected = *self.connected.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let connected = self.read_connection(manager)?;
        *self.connected.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = connected;
        if connected && !was_connected {
            manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?.clear_all_backoffs().map_err(storage_failure)?;
            self.reschedule_syncs(manager, &SyncTarget { account: None, authority: None, user: -1 }, "network reconnect")?;
        }
        Ok(())
    }
    fn user_broadcast(&self, manager: &SyncManager, action: &str, user: i32) -> SyncResult<()> {
        match action {
            "android.intent.action.USER_UNLOCKED" => {
                self.diagnostic(manager, "unlock.authority_enter", format_args!("action=USER_UNLOCKED user={user}"), None);
                let accounts = manager.sources().sync_account_authority()?;
                self.diagnostic(manager, "unlock.validate_enter", format_args!("action=USER_UNLOCKED user={user}"), None);
                accounts.validate_accounts(user as u32)?;
                self.diagnostic(manager, "unlock.validate_return", format_args!("action=USER_UNLOCKED user={user} ok=true"), None);
                self.diagnostic(manager, "unlock.invalidate_enter", format_args!("action=USER_UNLOCKED user={user}"), None);
                manager.adapters().ok_or_else(|| missing("mSyncAdapters"))?
                    .invalidate_cache(user).map_err(|error| error.into_callback_failure())?;
                self.diagnostic(manager, "unlock.invalidate_return", format_args!("action=USER_UNLOCKED user={user} ok=true"), None);
                self.post(Message::AccountsUpdated(Some(Target::user(user))))?;
                self.diagnostic(manager, "unlock.accounts_query_enter", format_args!("action=USER_UNLOCKED user={user} reason=-8"), None);
                let op_package = manager.context()?.op_package_name().map_err(binder_failure)?;
                let current = accounts.accounts_for_user(user as u32, &op_package)?;
                self.diagnostic(manager, "unlock.accounts_query_return", format_args!("action=USER_UNLOCKED user={user} reason=-8 count={}", current.len()), None);
                for account in current {
                    self.schedule(manager, SyncRequest { account: Some(account), user_id: user,
                        reason: -8, authority: None, extras: None, target_sync_state: -1,
                        sync_exemption: 0, calling_uid: native_framework::native_process_uid::my_uid(),
                        calling_pid: -3, calling_package: None }, 0)?;
                }
                Ok(())
            },
            "android.intent.action.USER_STOPPED" => {
                self.post(Message::AccountsUpdated(None))?;
                manager.logger()?.log(format!(
                    "sendCancelSyncsMessage() ep=ALL ACCS/ALL PDRS:u{user} why=onUserStopped"))?;
                self.post(Message::Cancel { target: SyncTarget { account: None, authority: None, user },
                    extras: None, why: "onUserStopped".to_owned() })
            },
            "android.intent.action.USER_REMOVED" => {
                manager.logger()?.log(format!("onUserRemoved: u{user}"))?;
                self.post(Message::AccountsUpdated(None))?;
                manager.storage().ok_or_else(|| missing("mSyncStorageEngine"))?
                    .remove_stale_accounts(None, user)
                    .map_err(storage_failure)?;
                for op in self.get_all_pending_syncs(manager)? {
                    if op.target.user_id == user {
                        self.cancel_job(manager, &op, &format!("user removed u{user}"))?;
                    }
                }
                Ok(())
            },
            _ => Ok(()),
        }
    }
    fn accounts_updated(&self, _manager: &SyncManager, user: i32) -> SyncResult<()> {
        self.post(Message::AccountsUpdated(Some(Target::user(user))))
    }
    fn job_stats(&self) -> SyncResult<String> {
        let Some(manager) = SyncManager::instance() else {
            return Ok("JobStats: (JobSchedulerInternal==null)".into());
        };
        self.job_stats_for(&manager)
    }
}
