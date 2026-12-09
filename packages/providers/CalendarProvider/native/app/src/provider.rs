// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CalendarProvider2's original superclass, fields, startup/listeners and Thread subclasses.
//! SQLite, AccountManager, ContentObserver and Handler remain their shared Framework owners.
use crate::{calendar_cache::CalendarCache, confidence::CalendarConfidenceChecker,
    database::CalendarDatabaseHelper, error::{text, Error, Result}, instance_range::InstanceRange,
    metadata::MetaData};
use native_account_sdk::{Account, AccountsUpdateListener, OnAccountsUpdateListener};
use native_application_abi::{Reference, SourceBinding};
use native_content_provider_client::ContentProvider;
use native_context_sdk::{BroadcastDelivery, BroadcastPendingResult, Context,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, ReceiverCallbackError};
use native_database_cursor_client::Cursor;
use native_handler_runtime::CallbackFailure;
use native_provider_access_stats_client::ProviderAccessStats;
use native_sqlite_runtime_client::Database;
use std::{ffi::c_void, sync::{Arc, Mutex, Weak}};

pub(crate) const CLASS: &str = "com.android.providers.calendar.CalendarProvider2";
pub(crate) const TAG: &str = "CalendarProvider2";
#[derive(Default)]
pub(crate) struct Fields {
    pub(crate) attached: Option<Context>,
    pub(crate) code_source_binding: Option<SourceBinding>,
    pub(crate) context: Option<Context>,
    pub(crate) resolver: Option<native_context_sdk::ContentResolver>,
    pub(crate) open_helper: Option<Arc<CalendarDatabaseHelper>>,
    pub(crate) helper: Option<Arc<CalendarDatabaseHelper>>,
    pub(crate) db: Option<Arc<Database>>,
    pub(crate) metadata: Option<Arc<MetaData>>,
    pub(crate) range: Option<Arc<InstanceRange>>,
    pub(crate) confidence: Option<Arc<CalendarConfidenceChecker>>,
    pub(crate) cache: Option<Arc<CalendarCache>>,
    // Original constructor state retained for the not-yet-issued enterprise readers.
    pub(crate) _cross_profile_context: Option<Context>,
    pub(crate) listener: Option<AccountsUpdateListener>,
    pub(crate) _parent_user: i32,
    pub(crate) defer_reminders: bool,
}
pub(crate) struct CalendarProvider2 {
    pub(crate) base: ContentProvider,
    pub(crate) stats: ProviderAccessStats,
    pub(crate) fields: Mutex<Fields>,
    intent_receiver: NativeBroadcastReceiverObject,
}
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
pub(crate) fn required<T>(value: Option<T>) -> Result<T> {
    value.ok_or_else(|| native_throwable_sdk::null_pointer_failure().into())
}
#[derive(Debug)]
struct Boundary(&'static str);
impl std::fmt::Display for Boundary {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { out.write_str(self.0) }
}
impl std::error::Error for Boundary {}
fn boundary(message: &'static str) -> Error { CallbackFailure::new(Boundary(message)).into() }
#[derive(Debug)]
struct ThreadConstruction(native_thread_client::ConstructionError);
impl std::fmt::Display for ThreadConstruction {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "original Thread constructor failed (code {})", self.0.code())?;
        let description = self.0.description();
        if let Some(class) = description.class_name() { write!(out, ": {class}")?; }
        if let Some(message) = description.message() { write!(out, ": {}", String::from_utf16_lossy(message))?; }
        Ok(())
    }
}
impl std::error::Error for ThreadConstruction {}
#[derive(Debug)]
struct ThreadStart(native_thread_client::StartResult);
impl std::fmt::Display for ThreadStart {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "original Thread.start failed (code {}, native error {})", self.0.code, self.0.native_error)?;
        let description = native_thread_client::start_failure_description(&self.0);
        if let Some(class) = description.class_name() { write!(out, ": {class}")?; }
        if let Some(message) = description.message() { write!(out, ": {}", String::from_utf16_lossy(message))?; }
        Ok(())
    }
}
impl std::error::Error for ThreadStart {}
impl CalendarProvider2 {
    pub(crate) fn new() -> Result<Arc<Self>> {
        crate::diagnostic(|| "provider.new.enter".into());
        let result: Result<Arc<Self>> = (|| {
        let base = ContentProvider::new()?;
        let stats = ProviderAccessStats::new()?;
        // This is the original anonymous receiver's inward enclosing-object edge.
        // Actual registration publishes its complete same Provider through outward_reference.
        Ok(Arc::new_cyclic(|weak| Self { base, stats, fields: Mutex::new(Fields::default()),
            intent_receiver: NativeBroadcastReceiverObject::new("com.android.providers.calendar.CalendarProvider2$1",
                Box::new(IntentReceiver(weak.clone()))) }))
        })();
        crate::diagnostic(|| match &result {
            Ok(provider) => format!("provider.new.return result=nonnull provider_local={:p}",
                Arc::as_ptr(provider)),
            Err(_) => "provider.new.return result=error".into(),
        });
        result
    }
    pub(crate) fn superclass_reference(&self) -> native_content_provider_abi::Reference {
        self.base.as_reference()
    }
    pub(crate) fn helper(&self) -> Result<Arc<CalendarDatabaseHelper>> {
        let value = lock(&self.fields).helper.clone(); required(value)
    }
    pub(crate) fn database(&self) -> Result<Arc<Database>> {
        let value = lock(&self.fields).db.clone(); required(value)
    }
    pub(crate) fn set_database(&self, database: Arc<Database>) {
        let old = lock(&self.fields).db.replace(database);
        drop(old);
    }
    pub(crate) fn cache(&self) -> Result<Arc<CalendarCache>> {
        let value = lock(&self.fields).cache.clone(); required(value)
    }
    pub(crate) fn metadata(&self) -> Result<Arc<MetaData>> {
        let value = lock(&self.fields).metadata.clone(); required(value)
    }
    pub(crate) fn range(&self) -> Result<Arc<InstanceRange>> {
        let value = lock(&self.fields).range.clone(); required(value)
    }
    pub(crate) fn resolver(&self) -> Result<native_context_sdk::ContentResolver> {
        let value = lock(&self.fields).resolver.clone(); required(value)
    }
    /// Original complete object identity for a real escaped listener/receiver, not a new ID.
    pub(crate) fn reference(self: &Arc<Self>) -> Reference {
        // API: M:android.accounts.AccountManager#addOnAccountsUpdatedListener(android.accounts.OnAccountsUpdateListener,android.os.Handler,boolean)
        unsafe extern "C" fn retain(value: *const c_void) { Arc::increment_strong_count(value.cast::<CalendarProvider2>()); }
        // API: M:android.accounts.AccountManager#addOnAccountsUpdatedListener(android.accounts.OnAccountsUpdateListener,android.os.Handler,boolean)
        unsafe extern "C" fn release(value: *const c_void) { drop(Arc::from_raw(value.cast::<CalendarProvider2>())); }
        unsafe { Reference::from_raw_parts(Arc::into_raw(self.clone()).cast(), retain, release) }
    }
    fn code_source(&self) -> Result<Reference> {
        let binding = lock(&self.fields).code_source_binding.clone();
        binding.and_then(|binding| binding.rooted()).ok_or_else(|| boundary(
            "Calendar Provider lost the original LoadedApk/image code source for escaped work"))
    }
    pub(crate) fn attach(self: &Arc<Self>, context: &native_application_abi::Context,
        code_source_binding: SourceBinding) -> Result<bool> {
        crate::diagnostic(|| format!("provider.attach.enter provider_local={:p}", Arc::as_ptr(self)));
        let result: Result<bool> = (|| {
        let attached = Context::from_borrowed(context);
        lock(&self.fields).attached = Some(attached.clone());
        // Pure lifetime metadata for the already constructed SAME receiver. This
        // is a weak LoadedApk/image issuer binding, not an inward strong code root.
        // Registration acquires target and independent code roots before escaping.
        self.intent_receiver.bind_source_binding(&code_source_binding)?;
        lock(&self.fields).code_source_binding = Some(code_source_binding);
        // SQLiteContentProvider.onCreate runs BEFORE setAppOps and initialize's catch.
        let code_source = self.code_source()?;
        let helper = CalendarDatabaseHelper::get_instance(&attached, &code_source)?;
        lock(&self.fields).open_helper = Some(helper);
        // AppOpsManager.OP_READ_CALENDAR / OP_WRITE_CALENDAR, not Contacts ops.
        self.base.set_app_ops(8, 9);
        match self.initialize() {
            Ok(()) => Ok(true),
            Err(error) if error.is_runtime_exception() => {
                self.log_exception(6, "Cannot start provider", &error)?;
                Ok(false)
            }
            Err(error) => Err(error),
        }
        })();
        crate::diagnostic(|| format!("provider.attach.return provider_local={:p} result={}",
            Arc::as_ptr(self), match &result {
                Ok(true) => "true", Ok(false) => "false", Err(_) => "error",
            }));
        result
    }
    fn initialize(self: &Arc<Self>) -> Result<()> {
        let attached = lock(&self.fields).attached.clone();
        let context = required(attached)?;
        lock(&self.fields).context = Some(context.clone());
        let resolver = context.content_resolver().map_err(|error| error.into_callback_failure())?;
        lock(&self.fields).resolver = Some(resolver);
        let open_helper = lock(&self.fields).open_helper.clone();
        let helper = required(open_helper)?;
        lock(&self.fields).helper = Some(helper.clone());
        let database = Arc::new(helper.writable()?);
        self.set_database(database);
        let metadata = Arc::new(MetaData::new(helper.clone()));
        lock(&self.fields).metadata = Some(metadata.clone());
        lock(&self.fields).range = Some(Arc::new(InstanceRange::new(helper.clone(), metadata)));
        let confidence = Arc::new(CalendarConfidenceChecker::new(context.clone())?);
        lock(&self.fields).confidence = Some(confidence);
        // A Native diagnostic selection, committed before any receiver or task can
        // enter the deferred original reminder group. No original settings are changed.
        let core = native_system_properties_read_sdk::get_boolean("ro.boot.native_core_diagnostic", false)?
            || native_system_properties_read_sdk::get_boolean("ro.boot.native_core_diagnostic_ams_ready", false)?;
        lock(&self.fields).defer_reminders = core && context.registration_user_id() == 0;
        let registration = native_context_sdk::ReceiverRegistrationSpec {
            filter: native_context_sdk::IntentFilter { actions: vec![
                "android.intent.action.TIMEZONE_CHANGED".into(), "android.intent.action.DEVICE_STORAGE_OK".into(),
                "android.intent.action.TIME_SET".into()], ..Default::default() },
            required_permission: None, flags: 0,
        };
        context.register_receiver(&self.intent_receiver, registration, None)
            .map_err(|error| error.into_callback_failure())?;
        lock(&self.fields).cache = Some(Arc::new(CalendarCache::new(helper)));
        // Original CrossProfileCalendarHelper constructor stores only this same Context.
        lock(&self.fields)._cross_profile_context = Some(context.clone());
        if lock(&self.fields).defer_reminders {
            native_log_output::warning_record(native_log_output::MAIN, TAG,
                "Native core-recovery diagnostic: independent Calendar reminders/alarms group is deferred; no alarm/job is created or reported scheduled");
        } else {
            return Err(boundary("CalendarAlarmManager normal reminder/alarms owner is not implemented"));
        }
        let manager = context.user_manager().map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let process_user = native_user_handle::get_user_id(native_process_uid::my_uid());
        let parent = manager.profile_parent_id(process_user).map_err(|error| error.into_callback_failure())?;
        lock(&self.fields)._parent_user = parent.unwrap_or(-10_000);
        self.start_thread(ThreadKind::PostInitialize)
    }
    pub(crate) fn reminder_entry(&self, operation: &str) -> Result<()> {
        if lock(&self.fields).defer_reminders {
            native_log_output::warning_record(native_log_output::MAIN, TAG, &format!(
                "Native core-recovery diagnostic: Calendar reminder/alarms {operation} explicitly deferred; normal behavior unfinished"));
            Ok(())
        } else { Err(boundary("Calendar reminder/alarms normal operation is not implemented")) }
    }
    pub(crate) fn query(self: &Arc<Self>, uri: &native_uri_client::Uri,
        projection: Option<&[Option<Vec<u16>>]>, selection: Option<&[u16]>,
        arguments: Option<&[Option<Vec<u16>>]>, order: Option<&[u16]>) -> Result<Option<Cursor>> {
        crate::diagnostic(|| format!("query.enter provider_local={:p} op=unresolved",
            Arc::as_ptr(self)));
        let result: Result<Option<Cursor>> = (|| {
        let confidence = lock(&self.fields).confidence.clone();
        let confidence = required(confidence)?;
        confidence.check_last_check_time(|| self.reminder_entry("checkNextAlarmCheckRightNow"))?;
        let uid = native_binder_process::calling_uid() as i32;
        self.stats.increment_query(uid)?;
        let identity = native_binder_process::BinderCallingIdentity::clear();
        crate::diagnostic(|| format!("query.identity_cleared provider_local={:p}", Arc::as_ptr(self)));
        let result = self.query_internal(uri, projection, selection, arguments, order, uid);
        drop(identity);
        crate::diagnostic(|| format!("query.identity_restored provider_local={:p}", Arc::as_ptr(self)));
        let finished = self.stats.finish(uid);
        crate::diagnostic(|| format!("query.stats_finished provider_local={:p} result={}",
            Arc::as_ptr(self), if finished.is_ok() { "ok" } else { "error" }));
        finished?;
        result
        })();
        crate::diagnostic(|| match &result {
            Ok(Some(cursor)) => format!("query.return provider_local={:p} result=nonnull cursor_local={:p}",
                Arc::as_ptr(self), cursor.as_c_reference().data),
            Ok(None) => format!("query.return provider_local={:p} result=null", Arc::as_ptr(self)),
            Err(_) => format!("query.return provider_local={:p} result=error", Arc::as_ptr(self)),
        });
        result
    }
    fn verify_accounts(self: &Arc<Self>) -> Result<()> {
        let attached = lock(&self.fields).attached.clone();
        let context = required(attached)?;
        let manager = context.account_manager()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let listener = {
            let mut fields = lock(&self.fields);
            fields.listener.get_or_insert_with(|| AccountsUpdateListener::new(Arc::new(
                AccountsListener(Arc::downgrade(self))))).clone()
        };
        // null Handler is the original AccountManager constructor's existing main Handler.
        let code_source = self.code_source()?;
        manager.add_on_accounts_updated_listener(Some(&listener), None, false, None,
            &self.reference(), &code_source)?;
        let manager = context.account_manager()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.accounts_updated(&manager.get_accounts()?)
    }
    fn accounts_updated(&self, accounts: &[Account]) -> Result<()> {
        let helper = self.helper()?;
        let database = Arc::new(helper.writable()?);
        self.set_database(database.clone());
        crate::account_cleanup::remove_stale_accounts(&database, &helper, accounts,
            || self.reminder_entry("sendUpdateNotification(false): ProviderChanged alarm"))
    }
    pub(crate) fn log_exception(&self, priority: i32, message: &str, error: &Error) -> Result<()> {
        if !native_log_output::is_loggable(TAG, priority) { return Ok(()); }
        let readout = native_throwable_sdk::borrowed_readout(error.original())
            .ok_or_else(|| error.original().clone())?;
        // SAME original error and code are retained by error through the complete print.
        unsafe { native_log_output::write_exception_utf16(native_log_output::MAIN, priority,
            &text(TAG), &text(message), readout)?; }
        Ok(())
    }
    fn start_thread(self: &Arc<Self>, kind: ThreadKind) -> Result<()> {
        let code_source = self.code_source()?;
        let target = Box::into_raw(Box::new(ThreadTarget { provider: self.clone(), kind }));
        let body = native_thread_client::Run { context: target.cast(), invoke: thread_run, release: thread_release };
        let thread = match unsafe { native_thread_client::Thread::create_unnamed_with_source(Some(body), Some(&code_source)) } {
            Ok(thread) => thread,
            Err(error) => {
                unsafe { thread_release(body.context); }
                return Err(match error.uncaught() {
                    Some(original) => unsafe { CallbackFailure::from_uncaught(original) }.into(),
                    None => CallbackFailure::new(ThreadConstruction(error)).into(),
                });
            }
        };
        let started = unsafe { thread.start() };
        if started.code != 0 {
            return Err(match native_thread_client::start_failure_uncaught(&started) {
                Some(original) => unsafe { CallbackFailure::from_uncaught(original) }.into(),
                None => CallbackFailure::new(ThreadStart(started)).into(),
            });
        }
        Ok(())
    }
}
struct AccountsListener(Weak<CalendarProvider2>);
impl OnAccountsUpdateListener for AccountsListener {
    fn on_accounts_updated(&self, accounts: Vec<Account>) -> std::result::Result<(), CallbackFailure> {
        self.0.upgrade().ok_or_else(|| CallbackFailure::new(Boundary(
            "registered Calendar listener lost its original whole Provider")))?
            .start_thread(ThreadKind::AccountsUpdated(accounts)).map_err(Error::into_callback_failure)
    }
}
struct IntentReceiver(Weak<CalendarProvider2>);
impl NativeBroadcastReceiver for IntentReceiver {
    fn outward_reference(&self) -> std::result::Result<Option<Reference>, CallbackFailure> {
        self.0.upgrade().map(|provider| Some(provider.reference())).ok_or_else(|| CallbackFailure::new(Boundary(
            "Calendar intent receiver lost its original whole Provider")))
    }
    fn on_receive(&self, _: &NativeBroadcastReceiverObject, delivery: &BroadcastDelivery,
        _: &mut BroadcastPendingResult, _: &Reference) -> std::result::Result<(), ReceiverCallbackError> {
        let provider = self.0.upgrade().ok_or_else(|| ReceiverCallbackError::Original(CallbackFailure::new(
            Boundary("accepted Calendar receiver lost its original whole Provider"))))?;
        let action = delivery.intent.action.as_deref();
        let result = (|| -> Result<()> {
            if native_log_output::is_loggable(TAG, 3) {
                native_log_output::debug_nullable(native_log_output::MAIN, Some(&text(TAG)),
                    Some(&text(&format!("onReceive() {}", action.unwrap_or("null")))))?;
            }
            match action {
                Some("android.intent.action.TIMEZONE_CHANGED" | "android.intent.action.DEVICE_STORAGE_OK") => {
                    provider.start_thread(ThreadKind::TimezoneChecker)?;
                    provider.reminder_entry("checkNextAlarm(false)")
                }
                Some("android.intent.action.TIME_SET") => provider.reminder_entry("checkNextAlarm(false)"),
                _ => Ok(()),
            }
        })();
        result.map_err(|error| ReceiverCallbackError::Original(error.into_callback_failure()))
    }
}
enum ThreadKind { PostInitialize, TimezoneChecker, AccountsUpdated(Vec<Account>) }
struct ThreadTarget { provider: Arc<CalendarProvider2>, kind: ThreadKind }
// API: M:java.lang.Thread#run()
unsafe extern "C" fn thread_release(target: *mut c_void) { drop(Box::from_raw(target.cast::<ThreadTarget>())); }
// API: M:java.lang.Thread#run()
unsafe extern "C" fn thread_run(target: *mut c_void, _: *const c_void) -> native_thread_client::UncaughtFailure {
    let target = &*target.cast::<ThreadTarget>();
    let result = (|| -> Result<()> {
        native_process_priority_client::set_current_thread_priority(10).map_err(|error| unsafe {
            CallbackFailure::from_uncaught(error.into_uncaught()) })?;
        if let ThreadKind::AccountsUpdated(accounts) = &target.kind {
            return target.provider.accounts_updated(accounts);
        }
        if let ThreadKind::PostInitialize = &target.kind { target.provider.verify_accounts()?; }
        match target.provider.update_timezone_fields() {
            Err(error) if matches!(&target.kind, ThreadKind::PostInitialize)
                && native_throwable_sdk::catch_membership(error.original())
                    == Some(native_throwable_sdk::CatchMembership::IllegalState) => Ok(()),
            result => result,
        }
    })();
    result.map_or_else(|error| error.into_callback_failure().into_future_completion().clone_failure(),
        |_| native_thread_client::UncaughtFailure::success())
}
