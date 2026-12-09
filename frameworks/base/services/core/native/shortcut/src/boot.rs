// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ShortcutService's captured Context, original URI owner and phase-480 configuration.
//! No advanced ShortcutEnvironment/AppSearch/Bitmap/FileIntegrity is manufactured here.
#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[cfg(native_services_image)]
use crate::native_user_manager_internal as native_user_manager_internal_client;
#[cfg(target_os = "android")]
use native_framework::native_role_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, Handler};
use native_framework::{native_content_settings_client, native_key_value_list_parser,
    native_activity_manager_framework_client, native_log_output, native_throwable_sdk};
use crate::native_shortcut_state::{ShortcutAuthority, ShortcutBootHooks, ShortcutConfiguration, ShortcutError,
    ShortcutUserRuntime, ShortcutUserRuntimeFields};
use crate::native_uri_grants_internal_client::UriGrantsManagerInternal;
use std::sync::{Arc, Mutex, Weak};
#[path = "manifest.rs"]
mod manifest;
#[path = "resources.rs"]
mod resources;

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn original(error: CallbackFailure) -> ShortcutError { ShortcutError::Original(error) }

/// Original final mUriGrantsManagerInternal/mUriPermissionOwner fields. Only the constructor
/// calls newUriPermissionOwner; Role callback reads this same strong Binder allocation.
struct UriFields { manager: UriGrantsManagerInternal, token: binder::SpIBinder }
struct HandlerFields { handler: Handler, owner: Weak<ShortcutAuthority> }
/// Required fields are assigned one statement at a time. A failed later capture does not
/// retract earlier fields from the already-published same Shortcut LocalService allocation.
#[derive(Default)]
#[allow(dead_code)] // Advanced operations consume the same captured fields when selected.
struct Managers {
    package: Option<binder::SpIBinder>,
    package_internal: Option<crate::native_package_service::PackageManagerLocalServiceLease>,
    user_internal: Option<native_user_manager_internal_client::UserManagerInternal>,
    usage_internal: Option<Arc<native_framework::native_local_services::LocalService>>,
    activity_internal: Option<ActivityManagerInternal>,
    uri_manager: Option<binder::SpIBinder>,
    uri_internal: Option<UriGrantsManagerInternal>,
    role: Option<Arc<native_framework::native_context_impl::NativeContextRoleManager>>,
}
#[derive(Default)]
struct WtfFields { count: i32, last: Option<native_throwable_sdk::Throwable> }

// These are the actual ShortcutUser fields, not an AppSearch implementation or a second cache.
// The Context's cached manager remains nullable. Only a real later AppSearch producer may add
// its actual AndroidFuture to this original per-user list.
trait InFlightSession: Send + Sync {
    fn is_done(&self) -> bool;
    fn cancel(&self, may_interrupt: bool) -> Result<bool, CallbackFailure>;
}
impl<T: Send + Sync + std::fmt::Display + 'static> InFlightSession
    for native_framework::native_android_future::AndroidFuture<T> {
    fn is_done(&self) -> bool {
        native_framework::native_android_future::AndroidFuture::is_done(self)
    }
    fn cancel(&self, may_interrupt: bool) -> Result<bool, CallbackFailure> {
        native_framework::native_android_future::AndroidFuture::cancel(self, may_interrupt)
    }
}
struct UserFields {
    _context: NativeApplicationContext,
    _app_search: Option<native_framework::native_app_search_manager::AppSearchManager>,
    _executor: native_framework::native_handler_runtime::HandlerExecutor,
    monitor: native_framework::native_monitor_client::Monitor,
    in_flight: Mutex<Vec<Arc<dyn InFlightSession>>>,
}
impl ShortcutUserRuntimeFields for UserFields {
    fn package_app_search_action(&self, source: crate::native_shortcut_state::ShortcutPackageSource,
        action: crate::native_shortcut_state::ShortcutAppSearchAction) -> Result<(), ShortcutError> {
        use native_framework::Exceptional;
        // runAsSystem encloses fromAppSearch and thenAccept, including its synchronous
        // completion path. This does not change the calling thread or queue work inline.
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let future = self.from_app_search(&source).map_err(original)?;
        let executor=self._executor.clone();
        // Only successful initialization/schema invokes the original action;
        // failed futures retain their same exceptional completion.
        let _dependent=future.then_accept(move |session| {
            let operation=(|| ->Result<(),CallbackFailure> {
                let session=session.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let _source=&source;
                match action {
                    crate::native_shortcut_state::ShortcutAppSearchAction::Save(shortcuts)=>{
                        app_search_diagnostic("save.action",format_args!("count={}",shortcuts.len()));
                        // Original thenAccept checks the same captured collection
                        // again and reads each retained canonical object NOW.
                        if shortcuts.is_empty() { return Ok(()); }
                        let values=native_framework::native_shortcut_info::appsearch::to_generic_documents(
                            &shortcuts,&native_framework::native_app_search_manager::model_factory::SHORTCUT_MODEL_FACTORY)?;
                        let documents=values.into_iter().map(native_framework::native_app_search_manager::model_factory::document)
                            .collect::<Result<Vec<_>,_>>()?;
                        session.put(Some(&documents),Some(Arc::new(executor)),Some(Arc::new(SaveCallback)))
                    },
                    crate::native_shortcut_state::ShortcutAppSearchAction::RemoveIds(ids)=>{
                        let name=source.package.fields().package_name.to_utf16_vec();
                        let mut set=native_framework::native_array_set::Utf16StringSet::new();
                        for id in ids { set.try_add(id.to_utf16_vec())?; }
                        let ids=set.iter().map(<[u16]>::to_vec).collect::<Vec<_>>();
                        let request=native_framework::native_app_search_manager::model::RemoveByDocumentIdRequest::
                            from_original_collections(Some(&name),&ids)?;
                        session.remove(Some(&request),Some(Arc::new(executor)),Some(Arc::new(RemoveIdsCallback)))
                    },
                    crate::native_shortcut_state::ShortcutAppSearchAction::RemoveAll=>{
                        let name=source.package.fields().package_name.to_utf16_vec();
                        let maximum=source.service().max_activity_shortcuts();
                        let spec=native_framework::native_app_search_manager::model::SearchSpec::new(
                            vec!["Shortcut".to_utf16_vec()],vec![name],1,maximum)?;
                        session.remove_by_query(Some(&[]),Some(&spec),Some(Arc::new(executor)),
                            Some(Arc::new(|result:native_framework::native_app_search_manager::model::AppSearchResult<()>| {
                                if !result.is_success() {
                                    let mut message="Failed to remove shortcuts from AppSearch. ".to_utf16_vec();
                                    message.extend(result.error_message.unwrap_or_else(||"null".to_utf16_vec()));
                                    log_app_search_message(Some(&message))?;
                                }
                                Ok(())
                            })))
                    },
                }
            })();
            app_search_diagnostic("action.return",format_args!("ok={}",operation.is_ok()));
            operation.map_err(|cause|Exceptional::from_stage_failure(cause.into_future_completion())
                .unwrap_or_else(|_|unreachable!("failure carrier cannot be normal")))
        });
        Ok(())
    }
    fn cancel_all_in_flight_tasks(&self) -> Result<(), ShortcutError> {
        let _monitor = self.monitor.enter();
        let count = lock(&self.in_flight).len();
        for index in 0..count {
            let task = lock(&self.in_flight)[index].clone();
            task.cancel(true).map_err(original)?;
        }
        let retired = std::mem::take(&mut *lock(&self.in_flight));
        drop(retired);
        Ok(())
    }
}

fn log_app_search_message(message:Option<&[u16]>)->Result<(),CallbackFailure> {
    native_log_output::error_nullable(native_log_output::SYSTEM,
        Some(&"ShortcutService".to_utf16_vec()),message)
        .map(|_|())
}
// Stack-only diagnostic text over already-returned scalar values. No
// Throwable/readout, document projection, traversal or callback is requested.
fn app_search_diagnostic(phase:&str,detail:std::fmt::Arguments<'_>){
    let enabled=native_framework::native_system_properties::get_boolean(
        "ro.boot.native_core_diagnostic",false).unwrap_or(false)
        ||native_framework::native_system_properties::get_boolean(
            "ro.boot.native_core_diagnostic_ams_ready",false).unwrap_or(false);
    if enabled{native_log_output::info_record(native_log_output::SYSTEM,"NativeAppSearchDiag",
        &format!("client=Shortcut phase={phase} {detail}"));}
}
struct SaveCallback;
impl native_framework::native_app_search_manager::BatchCallback for SaveCallback {
    fn on_result(&self,result:native_framework::native_app_search_manager::model::BatchResult)->Result<(),CallbackFailure> {
        app_search_diagnostic("save.callback",format_args!("successes={} failures={}",
            result.successes.len(),result.failures.len()));
        if !result.is_success() { for (_,result) in result.failures {
            log_app_search_message(result.error_message.as_deref())?;
        }}
        app_search_diagnostic("save.callback.return",format_args!("ok=true"));
        Ok(())
    }
    fn on_system_error(&self,error:native_framework::Exceptional)
        ->Result<(),CallbackFailure> {
        app_search_diagnostic("save.system_error",format_args!(""));
        let cause=native_framework::native_android_future::failure(error);
        let readout=native_throwable_sdk::borrowed_readout(&cause).ok_or_else(||cause.clone())?;
        unsafe { native_log_output::write_exception_utf16(native_log_output::SYSTEM,3,
            &"ShortcutService".to_utf16_vec(),
            &"Error persisting shortcuts".to_utf16_vec(),readout) }
            .map(|_|()).map_err(native_log_output::LogPrintFailure::into_callback_failure)
    }
}
struct RemoveIdsCallback;
impl native_framework::native_app_search_manager::BatchCallback for RemoveIdsCallback {
    fn on_result(&self,result:native_framework::native_app_search_manager::model::BatchResult)->Result<(),CallbackFailure> {
        if !result.is_success() { for (key,result) in result.failures {
            let mut message="Failed deleting ".to_utf16_vec();
            message.extend(key);message.extend(", error message:".encode_utf16());
            message.extend(result.error_message.unwrap_or_else(||"null".to_utf16_vec()));
            log_app_search_message(Some(&message))?;
        }}
        Ok(())
    }
    fn on_system_error(&self,error:native_framework::Exceptional)
        ->Result<(),CallbackFailure> {
        log_exception("Error removing shortcuts",&native_framework::native_android_future::failure(error))
    }
}

type AppSearchFuture = native_framework::native_android_future::AndroidFuture<
    native_framework::native_app_search_manager::AppSearchSession>;
impl UserFields {
    /// Actual ShortcutUser.getAppSearch prefix. AndroidFuture is the original
    /// standalone object: its resident inward list entry does not strongly point
    /// back to User. Bound Package functions below carry their own original sp root.
    fn get_app_search(&self, source: &crate::native_shortcut_state::ShortcutPackageSource,
        context: &native_framework::native_app_search_manager::SearchContext) -> Result<AppSearchFuture, CallbackFailure> {
        use native_framework::native_android_future as future_owner;
        let future = AppSearchFuture::new()?;
        {
            let _monitor = self.monitor.enter();
            let mut retained = std::mem::take(&mut *lock(&self.in_flight));
            // No future/cause destruction while borrowing the storage Vec. The
            // original User monitor still covers removeIf and subsequent add.
            retained.retain(|future| !future.is_done());
            retained.push(Arc::new(future.inward_reference()));
            *lock(&self.in_flight) = retained;
        }
        if self._app_search.is_none() {
            let cause = native_throwable_sdk::runtime_exception_declared("java.lang.RuntimeException", Some(
                &"app search manager is null".to_utf16_vec()))?
                .into_callback_failure();
            future.complete_exceptionally(future_owner::exceptional(&cause)?)?;
            return Ok(future);
        }
        let user = source.user().fields().user_id;
        if !source.service().app_search_user_unlocking_or_unlocked(user)
            .map_err(ShortcutError::into_callback_failure)? {
            let cause = native_throwable_sdk::runtime_exception_declared("java.lang.RuntimeException", Some(
                &format!("User {user} is ").to_utf16_vec()))?
                .into_callback_failure();
            future.complete_exceptionally(future_owner::exceptional(&cause)?)?;
            return Ok(future);
        }
        let _identity=native_framework::native_binder_process::BinderCallingIdentity::clear();
        let manager=self._app_search.as_ref().expect("same nullable check above");
        let complete=future.clone();
        manager.create_search_session(Some(context),Some(Arc::new(self._executor.clone())),
            Some(Arc::new(move |result:native_framework::native_app_search_manager::model::AppSearchResult<
                native_framework::native_app_search_manager::AppSearchSession>| {
                app_search_diagnostic("session.callback",format_args!("code={}",result.code));
                let completed=if !result.is_success() {
                    let cause=native_throwable_sdk::runtime_exception_declared("java.lang.RuntimeException",
                        result.error_message.as_deref())?.into_callback_failure();
                    complete.complete_exceptionally(future_owner::exceptional(&cause)?)?
                } else { complete.complete(result.value)? };
                app_search_diagnostic("session.future.return",format_args!("completed={completed}"));
                Ok(())
            })))?;
        Ok(future)
    }

    fn setup_schema(source:&crate::native_shortcut_state::ShortcutPackageSource,
        session:Option<Arc<native_framework::native_app_search_manager::AppSearchSession>>,
        executor:native_framework::native_handler_runtime::HandlerExecutor)
        ->Result<AppSearchFuture,CallbackFailure> {
        use native_framework::native_app_search_manager::{model::{SetSchemaRequest,Visibility},model_factory};
        use native_framework::native_shortcut_info::appsearch;
        let factory=&model_factory::SHORTCUT_MODEL_FACTORY;
        let person=model_factory::schema(appsearch::person_schema(factory))?;
        let shortcut=model_factory::schema(appsearch::shortcut_schema(factory))?;
        let request=SetSchemaRequest { schemas:vec![person,shortcut], force_override:true,
            visibility:vec!["Shortcut","ShortcutPerson"].into_iter().map(|name|Visibility {
                schema_type:name.to_utf16_vec(),displayed_by_system:true,
                permission_sets:vec![vec![5],vec![6]],packages:Vec::new()
            }).collect(),..SetSchemaRequest::default() };
        let future=AppSearchFuture::new()?;
        let complete=future.clone();
        let session=session.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let work=source.package.fields().runtime.as_ref().ok_or_else(||CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,"original ShortcutPackage executor is absent")))?.executor.clone();
        let keep=session.clone();
        session.set_schema(Some(&request.build()?),Some(Arc::new(work)),Some(Arc::new(executor)),
            Some(Arc::new(move |result:native_framework::native_app_search_manager::model::AppSearchResult<
                native_framework::native_app_search_manager::model::SetSchemaResponse>| {
                app_search_diagnostic("schema.callback",format_args!("code={}",result.code));
                let completed=if !result.is_success() {
                    let cause=native_throwable_sdk::exception_message(result.error_message.as_deref(),
                        Some("java.lang.IllegalArgumentException"))?.into_callback_failure();
                    complete.complete_exceptionally(native_framework::native_android_future::exceptional(&cause)?)?
                } else { complete.complete(Some(keep.clone()))? };
                app_search_diagnostic("schema.future.return",format_args!("completed={completed}"));
                Ok(())
            })))?;
        Ok(future)
    }

    #[allow(clippy::wrong_self_convention)] // Original ShortcutUser.fromAppSearch instance method.
    fn from_app_search(&self, source: &crate::native_shortcut_state::ShortcutPackageSource)
        -> Result<AppSearchFuture, CallbackFailure> {
        use native_framework::native_android_future as future_owner;
        let package = source.package.fields().package_name.clone();
        // SearchContext.Builder.build is outside the original try/finally.
        let context = native_framework::native_app_search_manager::SearchContext::new(Some(
            &package.to_utf16_vec()))?;
        let _policy = native_framework::native_strictmode_runtime::NativeStrictMode::
            shortcut_appsearch_thread_policy();
        let mut future: Option<AppSearchFuture> = None;
        let result = (|| {
            future = Some(self.get_app_search(source, &context)?);
            let _monitor = source.package.monitor().enter();
            if !source.package.fields().app_search_schema_up_to_date {
                let package = source.clone();
                let executor=self._executor.clone();
                let dependent = future.as_ref().expect("assigned original future").then_compose(move |session| {
                    Self::setup_schema(&package,session,executor.clone())
                })?;
                future = Some(dependent);
            }
            source.package.fields().app_search_schema_up_to_date = true;
            Ok(())
        })();
        match result {
            Err(cause) if native_throwable_sdk::is_exception(&cause) => {
                let user = source.user().fields().user_id;
                log_exception(&format!("Failed to create app search session. pkg={package} user={user}"), &cause)?;
                let future = future.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                future.complete_exceptionally(future_owner::exceptional(&cause)?)?;
            },
            Err(cause) => return Err(cause),
            Ok(()) => {},
        }
        // _policy restores the exact saved policy/routes/listener in finally,
        // after any real catch logging/completion or propagated native diagnosis.
        future.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}

fn log_exception(message: &str, cause: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::borrowed_readout(cause).ok_or_else(|| cause.clone())?;
    unsafe { native_log_output::write_exception_utf16(native_log_output::SYSTEM, 6,
        &"ShortcutService".to_utf16_vec(),
        &message.to_utf16_vec(), readout) }
        .map(|_| ()).map_err(native_log_output::LogPrintFailure::into_callback_failure)
}

pub(crate) struct ShortcutBoot {
    context: NativeApplicationContext,
    uri: Mutex<Option<Arc<UriFields>>>,
    handler: Mutex<Option<HandlerFields>>,
    managers: Mutex<Managers>,
    // Original final mSaveDirtyInfoRunner identity, not a fresh token per scheduling call.
    save_token: CallbackToken,
    wtf_monitor: native_framework::native_monitor_client::Monitor,
    wtf: Mutex<WtfFields>,
    metrics: native_framework::native_metrics_logger::MetricsLogger,
    stats: native_framework::native_stat_logger::StatLogger<17>,
}
impl ShortcutBoot {
    pub(crate) fn new(context: NativeApplicationContext) -> Arc<Self> {
        Arc::new(Self { context, uri: Mutex::new(None), handler: Mutex::new(None),
            managers: Mutex::new(Managers::default()),
            save_token: CallbackToken::new(), wtf_monitor: native_framework::native_monitor_client::Monitor::new(),
            wtf: Mutex::new(WtfFields::default()),
            metrics: native_framework::native_metrics_logger::MetricsLogger::new(),
            stats: native_framework::native_stat_logger::StatLogger::new(&[
                "getHomeActivities()", "Launcher permission check", "getPackageInfo()",
                "getPackageInfo(SIG)", "getApplicationInfo", "cleanupDanglingBitmaps",
                "getActivity+metadata", "getInstalledPackages", "checkPackageChanges",
                "getApplicationResources", "resourceNameLookup", "getLauncherActivity",
                "checkLauncherActivity", "isActivityEnabled", "packageUpdateCheck",
                "asyncPreloadUserDelay", "getDefaultLauncher()",
            ]) })
    }

    /// Original constructor's manager captures, AFTER LocalServices.add and Handler allocation.
    pub(crate) fn capture_managers(&self) -> Result<(), ShortcutError> {
        lock(&self.managers).package = native_framework::native_activity_thread_package_manager::get_package_manager();
        fn required(name: &str) -> Result<Arc<native_framework::native_local_services::LocalService>, ShortcutError> {
            native_framework::native_local_services::LocalService::get(name).map(Arc::new)
                .ok_or_else(|| original(native_throwable_sdk::null_pointer_failure()))
        }
        let pmi = native_framework::native_package_manager_internal_client::PackageManagerInternal::get()
            .ok_or_else(|| original(native_throwable_sdk::null_pointer_failure()))?;
        lock(&self.managers).package_internal = Some(
            crate::native_package_service::PackageManagerLocalServiceLease::from_internal(&pmi));
        lock(&self.managers).user_internal = Some(native_user_manager_internal_client::UserManagerInternal::get()
            .ok_or_else(|| original(native_throwable_sdk::null_pointer_failure()))?);
        lock(&self.managers).usage_internal = Some(required("android.app.usage.UsageStatsManagerInternal")?);
        lock(&self.managers).activity_internal = Some(ActivityManagerInternal::get()
            .ok_or_else(|| original(native_throwable_sdk::null_pointer_failure()))?);
        let uri_manager = native_framework::native_framework_service_manager::get_service_original("uri_grants")
            .map_err(original)?.ok_or_else(|| original(native_throwable_sdk::null_pointer_failure()))?;
        lock(&self.managers).uri_manager = Some(uri_manager);
        let uri_internal = UriGrantsManagerInternal::get()
            .ok_or_else(|| original(native_throwable_sdk::null_pointer_failure()))?;
        lock(&self.managers).uri_internal = Some(uri_internal.clone());
        self.create_uri_owner(uri_internal)?;
        let role = self.context.role_manager()
            .map_err(|error| original(native_framework::native_binder_failure_sdk::status_to_callback_failure(error)))?
            .ok_or_else(|| original(native_throwable_sdk::null_pointer_failure()))?;
        lock(&self.managers).role = Some(Arc::new(role));
        Ok(())
    }

    pub(crate) fn handler(&self) -> Handler {
        lock(&self.handler).as_ref().expect("original Handler already assigned").handler.clone()
    }

    fn package_binder(&self) -> Result<native_framework::native_package_client::NativePackageClient, ShortcutError> {
        let binder = lock(&self.managers).package.clone()
            .ok_or_else(|| original(native_throwable_sdk::null_pointer_failure()))?;
        native_framework::native_package_client::NativePackageClient::from_original_binder(binder)
            .map_err(|cause| original(native_framework::native_binder_failure_sdk::status_to_callback_failure(cause)))
    }

    pub(crate) fn register_role_listener(&self, owner: Arc<ShortcutAuthority>) -> Result<(), ShortcutError> {
        let role = lock(&self.managers).role.clone().expect("original RoleManager already assigned");
        let main = self.context.main_thread_handler().map_err(|error| original(
            native_framework::native_binder_failure_sdk::status_to_callback_failure(error)))?;
        role.add_holders_changed_listener_on_handler(
            native_framework::native_handler_runtime::HandlerExecutor::new(&main),
            Arc::new(RoleListener { owner, handler: self.handler() }), -1)
            .map_err(|error| original(native_framework::native_binder_failure_sdk::status_to_callback_failure(error)))
    }

    pub(crate) fn register_uid_observer(&self, owner: Arc<ShortcutAuthority>)
        -> Result<native_framework::native_activity_manager_framework_client::RawUidObserver, ShortcutError> {
        use native_framework::native_activity_manager_framework_client::{RawUidObserver,RawUidObserverRegistrationError};
        let observer = RawUidObserver::new(Arc::new(UidObserver { owner, handler: self.handler() }));
        match observer.register(1 | 2, -1, None) {
            Ok(()) => {},
            Err(RawUidObserverRegistrationError::Lookup(status)
                | RawUidObserverRegistrationError::Transaction(status)) => {
                if !native_framework::native_binder_death::is_remote_aidl_exception_status(&status) {
                    return Err(original(native_framework::native_binder_failure_sdk::status_to_callback_failure(status)));
                }
            },
            Err(RawUidObserverRegistrationError::ServiceUnavailable) => return Err(original(native_throwable_sdk::null_pointer_failure())),
            Err(error) => return Err(original(CallbackFailure::new(error))),
        }
        Ok(observer)
    }

    /// At the original constructor statement, AFTER getService("uri_grants") and required
    /// UGMI lookup, BEFORE Context.getSystemService(RoleManager). Earlier captures stay intact
    /// if this method throws; no registration/grants registry or token-name lookup is added.
    pub(crate) fn create_uri_owner(&self, manager: UriGrantsManagerInternal)
        -> Result<(), ShortcutError> {
        let token = manager.new_uri_permission_owner(&"ShortcutService".to_utf16_vec())
            .map_err(original)?;
        let fields = Arc::new(UriFields { manager, token });
        let previous = lock(&self.uri).replace(fields);
        debug_assert!(previous.is_none(), "constructor assigns original URI owner once");
        drop(previous);
        Ok(())
    }

    fn read_configuration(&self, fields: &Mutex<ShortcutConfiguration>) -> Result<(), ShortcutError> {
        // Context.getContentResolver is evaluated here, not in the service constructor.
        let resolver = self.context.content_resolver().map_err(ShortcutError::Dependency)?;
        let settings = native_content_settings_client::NativeAppContextSettingsClient::new(
            resolver, self.context.registration_user_id())
            .map_err(|error| original(error.into_callback_failure()))?;
        let text = settings.global_string("shortcut_manager_constants")
            .map_err(|error| original(error.into_callback_failure()))?;
        let parser = native_key_value_list_parser::Utf8Parser::new(b',');
        if let Err(failure) = parser.set_string(text.as_deref()) {
            if !native_throwable_sdk::has_catch_membership(&failure,
                native_throwable_sdk::CatchMembership::IllegalArgument) {
                return Err(original(failure));
            }
            let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) else {
                return Err(original(failure));
            };
            unsafe { native_log_output::write_exception_utf16(native_log_output::SYSTEM, 6,
                &"ShortcutService".to_utf16_vec(),
                &"Bad shortcut manager settings".to_utf16_vec(), readout) }
                .map_err(|failure| original(native_log_output::LogPrintFailure::into_callback_failure(failure)))?;
            // Original parser has already cleared the malformed value; continue defaults.
        }
        // Each assignment is its original statement under the caller's mLock. In particular
        // a later Resources/enum failure must not roll back the five preceding assignments.
        let value = (parser.get_long("save_delay_ms", 3000).map_err(original)? as i32).max(0) as u64;
        lock(fields).save_delay_millis = value;
        let value = parser.get_long("reset_interval_sec", 86400).map_err(original)?.wrapping_mul(1000).max(1);
        lock(fields).reset_interval_millis = value;
        let value = (parser.get_long("max_updates_per_interval", 10).map_err(original)? as i32).max(0) as u32;
        lock(fields).max_updates_per_interval = value;
        let value = (parser.get_long("max_shortcuts", 15).map_err(original)? as i32).max(0) as u32;
        lock(fields).max_shortcuts_per_activity = value;
        let value = (parser.get_long("max_shortcuts_per_app", 100).map_err(original)? as i32).max(0) as u32;
        lock(fields).max_shortcuts_per_app = value;
        let low_ram = native_activity_manager_framework_client::is_low_ram_device_static_original().map_err(original)?;
        let dimension = if low_ram { parser.get_long("max_icon_dimension_dp_lowram", 48).map_err(original)? }
            else { parser.get_long("max_icon_dimension_dp", 96).map_err(original)? } as i32;
        let dimension = dimension.max(1);
        let density = self.context.context_density().map_err(|error| original(error.into_callback_failure()))?;
        // TypedValue.applyDimension(DIP) is float multiplication followed by Java's int cast.
        lock(fields).max_icon_dimension = ((dimension as f32 * density) as i32) as u32;
        let format = parser.get_string("icon_format", "PNG").map_err(original)?;
        if !matches!(format.as_ref(), "JPEG" | "PNG" | "WEBP" | "WEBP_LOSSY" | "WEBP_LOSSLESS") {
            return Err(original(native_throwable_sdk::illegal_argument_message(Some(
                &format!("No enum constant android.graphics.Bitmap.CompressFormat.{format}")
                    .to_utf16_vec()))));
        }
        lock(fields).icon_format = Some(format.into_owned());
        // Preserve the signed Java int field bit-pattern; consumers must not clamp quality.
        let value = parser.get_long("icon_quality", 100).map_err(original)? as i32 as u32;
        lock(fields).icon_quality = value;
        Ok(())
    }
}

impl ShortcutBootHooks for ShortcutBoot {
    fn has_access_shortcuts(&self, caller: crate::native_shortcut_state::CallerIdentity)
        -> Result<bool, ShortcutError> {
        self.context.check_permission(Some("android.permission.ACCESS_SHORTCUTS"),
            caller.pid as i32, caller.uid as i32).map(|value| value == 0)
            .map_err(|cause| original(native_framework::native_binder_failure_sdk::status_to_callback_failure(cause)))
    }
    fn home_role_holder(&self, user: u32) -> Result<Option<String>, ShortcutError> {
        let manager = lock(&self.managers).user_internal.clone()
            .ok_or_else(|| original(native_throwable_sdk::null_pointer_failure()))?;
        let parent = manager.get_profile_parent_id(user as i32).map_err(original)?;
        let role = lock(&self.managers).role.clone()
            .ok_or_else(|| original(native_throwable_sdk::null_pointer_failure()))?;
        let holders = role.role_holders_as_user("android.app.role.HOME", parent).map_err(|cause| {
            let status = if native_framework::native_binder_death::is_remote_aidl_exception_status(&cause) {
                native_framework::native_binder_death::remote_exception::rethrow_from_system_server(cause)
            } else { cause };
            original(native_framework::native_binder_failure_sdk::status_to_callback_failure(status))
        })?;
        Ok(holders.into_iter().next())
    }
    fn stat_start_time(&self) -> i64 { native_framework::native_stat_logger::get_time() }
    fn log_duration_stat(&self, event: i32, start: i64) -> Result<(), ShortcutError> {
        self.stats.log_duration_stat(event, start).map(|_| ()).map_err(original)
    }
    fn delete_directory_contents(&self, path: &std::path::Path) -> Result<bool, ShortcutError> {
        let path = native_file_path_client::FilePath::from_native_path(path)
            .map_err(ShortcutError::from)?;
        native_framework::native_file_utils::delete_contents(&path).map_err(original)
    }
    fn clean_package_bitmap_directory(&self, path: &std::path::Path) -> Result<(), ShortcutError> {
        let file = native_file_path_client::FilePath::from_native_path(path)
            .map_err(ShortcutError::from)?;
        fn query(error: native_file_path_client::QueryError) -> ShortcutError {
            match native_file_path_client::OperationError::from(error).into_uncaught() {
                Ok(cause) => original(unsafe { CallbackFailure::from_uncaught(cause) }),
                Err(cause) => original(CallbackFailure::new(cause)),
            }
        }
        if !file.is_directory().map_err(query)? { return Ok(()); }
        if !(native_framework::native_file_utils::delete_contents(&file).map_err(original)?
            && file.delete().map_err(query)?) {
            native_log_output::warning_nullable(native_log_output::SYSTEM,
                Some(&"ShortcutService".to_utf16_vec()),
                Some(&format!("Unable to remove directory {}", path.display()).to_utf16_vec()))
                .map_err(original)?;
        }
        Ok(())
    }
    fn log_sharing_shortcut_stats(&self, user: &crate::native_shortcut_state::ShortcutUser)
        -> Result<(), ShortcutError> {
        let mut packages = 0;
        let mut shortcuts = 0;
        for package in user.packages.values() {
            let fields = package.fields();
            if !fields.share_targets.is_empty() {
                packages += 1;
                if !fields.package_info.shadow {
                    shortcuts += fields.shortcuts.values().filter(|shortcut|
                        !shortcut.has_flags(crate::native_shortcut_state::FLAG_MANIFEST)
                            && shortcut.disabled_reason() < crate::native_shortcut_state::DISABLED_REASON_RESTORE_ISSUE
                            && shortcut.has_flags(crate::native_shortcut_state::FLAG_DYNAMIC
                                | crate::native_shortcut_state::FLAG_PINNED | crate::native_shortcut_state::FLAG_CACHED_ALL)
                            && !shortcut.categories().is_empty()
                            && fields.share_targets.iter().any(|target| target.categories.iter()
                                .all(|category| shortcut.has_category(category))))
                        .count() as i32;
                }
            }
        }
        let mut log = native_framework::native_metrics_logger::LogMaker::new(1717);
        for (kind, value) in [(1, user.user_id as i32), (2, packages), (3, shortcuts)] {
            log.set_type(kind).set_subtype(value);
            self.metrics.write(&mut log).map_err(|cause| original(unsafe { CallbackFailure::from_uncaught(
                native_framework::native_metrics_logger_client::into_uncaught(cause)) }))?;
        }
        Ok(())
    }
    fn activity_enabled_exported(&self, component: &crate::native_shortcut_state::ComponentName,
        user: u32, main: bool) -> Result<bool, ShortcutError> {
        if main && component.class_name == "android.__dummy__" { return Ok(true); }
        self.shortcut_activities(&component.package_name, Some(&component.class_name), main, user)
            .map(|activities| !activities.is_empty())
    }
    fn refresh_package_resources(&self, package: &crate::native_shortcut_state::ShortcutPackageObject,
        user: u32, is_new: bool) -> Result<(), ShortcutError> {
        self.update_package_resources(package, user, is_new)
    }
    fn fix_shortcut_resources(&self, shortcut: &mut crate::native_shortcut_state::ShortcutInfo)
        -> Result<(), ShortcutError> {
        self.fix_resource_names_and_values(shortcut)
    }
    fn protect_package_file(&self, path: &std::path::Path) -> Result<(), ShortcutError> {
        let file = native_file_path_client::FilePath::from_native_path(path)
            .map_err(ShortcutError::from)?;
        crate::native_file_integrity::set_up_fs_verity(&file).map_err(original)
    }
    fn report_package_file_error(&self, message: &str, path: &std::path::Path, cause: CallbackFailure)
        -> Result<(), ShortcutError> {
        let Some(readout) = native_throwable_sdk::borrowed_readout(&cause) else { return Err(original(cause)); };
        unsafe { native_log_output::write_exception_utf16(native_log_output::SYSTEM, 6,
            &"ShortcutService".to_utf16_vec(),
            &format!("{message}{}", path.display()).to_utf16_vec(), readout) }
            .map(|_| ()).map_err(|cause| original(native_log_output::LogPrintFailure::into_callback_failure(cause)))
    }
    fn post_change_callbacks(&self, owner: Arc<ShortcutAuthority>, package: &str, user: u32,
        changed: Option<Vec<crate::native_shortcut_state::ShortcutInfo>>, removed: Option<Vec<crate::native_shortcut_state::ShortcutInfo>>)
        -> Result<(), ShortcutError> {
        let callback = Arc::new(ChangeCallbacks { owner, package: package.into(), user, changed, removed,
            token: CallbackToken::new() });
        unsafe { native_framework::native_handler_post_sdk_owner::post_message_delayed(
            self.handler().into_owned_native_handle(), Some(callback), 0) }.map_err(original)?;
        Ok(())
    }
    fn post_package_work(&self, source: crate::native_shortcut_state::ShortcutPackageSource,
        work: crate::native_shortcut_state::ShortcutPackageWork, debounced: bool, delay: u64)
        -> Result<(), ShortcutError> {
        let handler = self.handler();
        let object = if matches!(work, crate::native_shortcut_state::ShortcutPackageWork::Save) {
            source.package.save_token()
        } else { source.package.token() };
        if debounced {
            handler.remove_callbacks_and_messages(Some(object))
                .map_err(|cause| original(CallbackFailure::new(cause)))?;
        }
        let token = if matches!(work, crate::native_shortcut_state::ShortcutPackageWork::Save) {
            source.package.save_callback()
        } else { CallbackToken::new() };
        let callback = Arc::new(PackageWork { source: source.clone(), work, token });
        let message = native_framework::native_message::obtain_with_callback(Some(callback));
        if debounced {
            message.set_rust_object(Some(Arc::new(PackageObject { _source: source, identity: object })));
        }
        message.send_delayed(handler, delay as i64).map_err(original)?;
        Ok(()) // Original ignores false; it does not inline the Runnable.
    }
    fn post_notify_listeners(&self, owner: Arc<ShortcutAuthority>, package: &str, user: u32)
        -> Result<(), ShortcutError> {
        let callback = Arc::new(NotifyListeners { owner, package: package.into(), user,
            token: CallbackToken::new() });
        unsafe { native_framework::native_handler_post_sdk_owner::post_message_delayed(
            self.handler().into_owned_native_handle(), Some(callback), 0) }.map_err(original)?;
        Ok(())
    }
    fn new_package_fields(&self, package: &str, user: u32)
        -> Result<crate::native_shortcut_state::ShortcutPackageRuntime, ShortcutError> {
        let uid = {
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            match self.package_binder()?.package_uid_with_flags(package, 0x000c_2200, user as i32) {
                Ok(uid) => uid,
                Err(status) if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) => {
                    self.report_wtf("RemoteException", native_framework::native_binder_failure_sdk::status_to_callback_failure(status))?;
                    -1
                },
                Err(status) => return Err(original(native_framework::native_binder_failure_sdk::status_to_callback_failure(status))),
            }
        };
        #[cfg(target_os = "android")]
        use native_framework::native_background_thread;
        let executor = native_background_thread::BackgroundThread::process_shared()
            .map_err(native_framework::native_handler_runtime::callback_failure_from_io)
            .map_err(original)?.executor();
        Ok(crate::native_shortcut_state::ShortcutPackageRuntime { uid, executor })
    }
    fn manifest_shortcuts(&self, package: &str, user: u32, maximum: u32,
        clear_share_targets: &mut dyn FnMut()) -> Result<Option<Vec<crate::native_shortcut_state::ShortcutInfo>>, ShortcutError> {
        ShortcutBoot::manifest_shortcuts(self, package, user, maximum, clear_share_targets)
    }
    fn log_safe_mode_scan_skipped(&self) -> Result<(), ShortcutError> {
        native_log_output::info_nullable(native_log_output::SYSTEM,
            Some(&"ShortcutService".to_utf16_vec()),
            Some(&"Safe mode, skipping checkPackageChanges()".to_utf16_vec()))
            .map(|_| ()).map_err(original)
    }
    fn load_configuration(&self, fields: &Mutex<ShortcutConfiguration>) -> Result<(), ShortcutError> {
        self.read_configuration(fields)
    }
    fn wall_time_millis(&self) -> i64 { native_system_time::current_time_millis() }
    fn elapsed_realtime_millis(&self) -> i64 {
        native_framework::native_system_clock_client::elapsed_realtime()
    }
    fn is_user_unlocking_or_unlocked(&self, user: i32) -> Result<bool, ShortcutError> {
        let manager = lock(&self.managers).user_internal.clone()
            .ok_or_else(|| original(native_throwable_sdk::null_pointer_failure()))?;
        manager.is_user_unlocking_or_unlocked(user).map_err(original)
    }
    fn new_user_fields(&self, user: i32) -> Result<ShortcutUserRuntime, ShortcutError> {
        let context = self.context.create_context_as_user(user, 0).map_err(original)?;
        let app_search = context.app_search_manager().map_err(original)?;
        let executor = crate::native_fg_thread::FgThread::process_shared()
            .map_err(native_framework::native_handler_runtime::callback_failure_from_io)
            .map_err(original)?.executor();
        Ok(ShortcutUserRuntime(Arc::new(UserFields { _context: context, _app_search: app_search,
            _executor: executor, monitor: native_framework::native_monitor_client::Monitor::new(),
            in_flight: Mutex::new(Vec::new()) })))
    }
    fn is_safe_mode_enabled(&self) -> Result<bool, ShortcutError> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let result = (|| {
            let binder = native_framework::native_framework_service_manager::get_service_original("window")?;
            let service = native_framework::native_window_manager_global_client::WindowManagerInterface::from_binder(binder)
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            service.is_safe_mode_enabled()
        })();
        match result {
            Err(cause) if native_framework::native_binder_death::is_remote_callback_failure(&cause) => Ok(false),
            result => result.map_err(original),
        }
    }
    fn build_fingerprint(&self) -> Result<String, ShortcutError> {
        native_framework::native_build_time_owner::fingerprint().map(|value| String::from_utf16_lossy(&value))
            .map_err(original)
    }
    fn installed_scan_packages(&self, user: i32) -> Result<Option<Vec<crate::native_shortcut_state::PackageSnapshot>>, ShortcutError> {
        let start = self.stat_start_time();
        let result = (|| {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        match self.package_binder()?.installed_package_infos(0x000c_2200, user) {
            Ok(packages) => {
                let mut values = Vec::new();
                for package in packages { if let Some(value) = scan_original_package(package, user as u32)? { values.push(value); } }
                Ok(Some(values))
            },
            Err(status) if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) => {
                // Original Slog.wtf is inside the cleared-identity try; null is not empty.
                self.report_wtf("RemoteException", native_framework::native_binder_failure_sdk::status_to_callback_failure(status))?;
                Ok(None)
            },
            Err(status) => Err(original(native_framework::native_binder_failure_sdk::status_to_callback_failure(status))),
        }
        })();
        self.log_duration_stat(7, start)?;
        result
    }
    fn is_package_installed(&self, package: &str, user: i32) -> Result<bool, ShortcutError> {
        let start = self.stat_start_time();
        let result = (|| {
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            match self.package_binder()?.application_info_original(package, 0x000c_2200, user) {
                Ok(info) => Ok(info.map_or(false, |info| info.enabled && info.flags & (1 << 23) != 0)),
                Err(status) if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) => {
                    self.report_wtf("RemoteException", native_framework::native_binder_failure_sdk::status_to_callback_failure(status))?;
                    Ok(false)
                },
                Err(status) => Err(original(native_framework::native_binder_failure_sdk::status_to_callback_failure(status))),
            }
        })();
        self.log_duration_stat(3, start)?;
        result
    }
    fn scan_package_info(&self, package: &str, user: i32, signing: bool)
        -> Result<Option<crate::native_shortcut_state::PackageSnapshot>, ShortcutError> {
        let start = self.stat_start_time();
        let package = (|| {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        if signing { return Err(ShortcutError::Dependency(
            "NativeBoundary: Shortcut restored SigningInfo/BackupUtils positive path".into())); }
        match self.package_binder()?.package_info_original(
            Some(&package.to_utf16_vec()), 0x000c_2200, user) {
            Ok(package) => Ok(package),
            Err(status) if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) => {
                self.report_wtf("RemoteException", native_framework::native_binder_failure_sdk::status_to_callback_failure(status))?;
                Ok(None)
            },
            Err(status) => Err(original(native_framework::native_binder_failure_sdk::status_to_callback_failure(status))),
        }
        })();
        self.log_duration_stat(if signing { 2 } else { 1 }, start)?;
        let package = package?;
        package.map(|package| scan_original_package(package, user as u32)).transpose().map(Option::flatten)
    }
    fn revoke_all_shortcut_uri_grants(&self) -> Result<(), ShortcutError> {
        let fields = lock(&self.uri).clone().ok_or_else(|| ShortcutError::Dependency(
            "NativeBoundary: Shortcut constructor has not reached its URI owner assignment".into()))?;
        // Same captured service and same strong token. No clearCallingIdentity or new token.
        fields.manager.revoke_uri_permission_from_owner(Some(&fields.token), None, !0, 0)
            .map_err(original)
    }
    fn bind_handler(&self, owner: Weak<ShortcutAuthority>, handler: Handler) -> Result<(), ShortcutError> {
        let mut field = lock(&self.handler);
        debug_assert!(field.is_none(), "constructor assigns same Handler once");
        *field = Some(HandlerFields { handler, owner });
        Ok(())
    }
    fn schedule_dirty_save(&self, owner: Arc<ShortcutAuthority>, delay: u64) -> Result<(), ShortcutError> {
        let handler = {
            let fields = lock(&self.handler);
            let fields = fields.as_ref().expect("same constructor already assigned Handler");
            debug_assert!(Weak::ptr_eq(&fields.owner, &Arc::downgrade(&owner)));
            fields.handler.clone()
        };
        handler.remove_callbacks(self.save_token, None);
        let callback = Arc::new(SaveDirty { owner, token: self.save_token });
        // Original postDelayed Boolean is ignored, never executed inline on rejection. The
        // outward callback roots the actual same Shortcut service until recycle/release RETURN.
        unsafe { native_framework::native_handler_post_sdk_owner::post_message_delayed(
            handler.into_owned_native_handle(), Some(callback), delay as i64) }.map_err(original)?;
        Ok(())
    }
    fn remove_pending_dirty_save(&self) -> bool {
        let handler = self.handler();
        if !handler.has_callback(self.save_token, None) { return false; }
        handler.remove_callbacks(self.save_token, None);
        true
    }
    fn clock_rewound(&self, now: i64) -> Result<bool, ShortcutError> {
        // Keep this tree's literal (not a corrected seconds-to-millis threshold).
        if now < 1420070400 { return Ok(false); }
        native_log_output::warning_nullable(native_log_output::SYSTEM,
            Some(&"ShortcutService".to_utf16_vec()),
            Some(&"Clock rewound".to_utf16_vec()))
            .map_err(original)?;
        Ok(true)
    }
    fn report_wtf(&self, message: &str, failure: CallbackFailure) -> Result<(), ShortcutError> {
        {
            let _monitor = self.wtf_monitor.enter();
            { let mut fields = lock(&self.wtf); fields.count = fields.count.wrapping_add(1); }
            let trace = native_throwable_sdk::exception_message(Some(
                &"Last failure was logged here:".to_utf16_vec()), None).map_err(original)?;
            let old = lock(&self.wtf).last.replace(trace);
            drop(old);
        }
        let cause = native_throwable_sdk::retained_cause(&failure)
            .ok_or_else(|| ShortcutError::Original(failure.clone()))?;
        unsafe { native_framework::native_log_wtf::wtf_exception(native_log_output::SYSTEM,
            "ShortcutService", message, cause) }.map_err(|failure| original(failure.into_callback_failure()))?;
        Ok(())
    }
    fn report_locked_user(&self) -> Result<(), ShortcutError> {
        self.report_wtf_message("User still locked")
    }
    fn report_wtf_message(&self, message: &str) -> Result<(), ShortcutError> {
        // wtf(String) delegates with null; the overload materializes this exact
        // RuntimeException BEFORE the original mWtfLock/count/trace statements.
        let failure = native_throwable_sdk::runtime_exception_declared("java.lang.RuntimeException", Some(
            &"Stacktrace".to_utf16_vec())).map_err(original)?
            .into_callback_failure();
        self.report_wtf(message, failure)
    }
    fn log_package_error(&self, message: &str) -> Result<(), ShortcutError> {
        native_log_output::error_nullable(native_log_output::SYSTEM,
            Some(&"ShortcutService".to_utf16_vec()),
            Some(&message.to_utf16_vec()))
            .map(|_| ()).map_err(original)
    }
}
fn scan_original_package(package: native_framework::native_package_client::PackageInfo, user: u32)
    -> Result<Option<crate::native_shortcut_state::PackageSnapshot>, ShortcutError> {
    let Some(application) = package.applicationInfo else { return Ok(None); };
    if !application.enabled || application.flags & 0x0080_0000 == 0 { return Ok(None); }
    Ok(Some(crate::native_shortcut_state::PackageSnapshot { package_name: package.packageName, user_id: user,
        uid: application.uid as u32, version_code: package.versionCode, last_update_time: package.lastUpdateTime,
        backup_allowed: application.flags & 0x8000 != 0, signatures: Vec::new(),
        installed: true, enabled: true })) // No signing field was requested by this original read.
}
struct PackageObject { _source: crate::native_shortcut_state::ShortcutPackageSource,
    identity: native_framework::native_handler_runtime::ObjectToken }
impl native_framework::native_message::RustMessageObject for PackageObject {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn identity(&self) -> native_framework::native_handler_runtime::ObjectToken { self.identity }
    unsafe fn to_string_utf16(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "NativeBoundary: ShortcutPackage's original Object.toString metadata")))
    }
}
struct PackageWork {
    source: crate::native_shortcut_state::ShortcutPackageSource,
    work: crate::native_shortcut_state::ShortcutPackageWork,
    token: CallbackToken,
}
impl native_framework::native_message::RustMessageCallback for PackageWork {
    fn identity(&self) -> CallbackToken { self.token }
    fn class_name_utf16(&self) -> Option<Vec<u16>> { None }
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        self.source.service().dispatch_package_work(&self.source, self.work)
            .map_err(|cause| cause.into_callback_failure())
    }
}
struct NotifyListeners { owner: Arc<ShortcutAuthority>, package: String, user: u32, token: CallbackToken }
impl native_framework::native_message::RustMessageCallback for NotifyListeners {
    fn identity(&self) -> CallbackToken { self.token }
    fn class_name_utf16(&self) -> Option<Vec<u16>> { None }
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        self.owner.notify_package_listeners(&self.package, self.user).map_err(ShortcutError::into_callback_failure)
    }
}
struct ChangeCallbacks { owner: Arc<ShortcutAuthority>, package: String, user: u32,
    changed: Option<Vec<crate::native_shortcut_state::ShortcutInfo>>, removed: Option<Vec<crate::native_shortcut_state::ShortcutInfo>>,
    token: CallbackToken }
impl native_framework::native_message::RustMessageCallback for ChangeCallbacks {
    fn identity(&self) -> CallbackToken { self.token }
    fn class_name_utf16(&self) -> Option<Vec<u16>> { None }
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        self.owner.dispatch_change_callbacks(&self.package, self.user, self.changed.as_deref(), self.removed.as_deref())
            .map_err(ShortcutError::into_callback_failure)
    }
}
struct SaveDirty { owner: Arc<ShortcutAuthority>, token: CallbackToken }
impl native_framework::native_message::RustMessageCallback for SaveDirty {
    fn identity(&self) -> CallbackToken { self.token }
    fn class_name_utf16(&self) -> Option<Vec<u16>> { None } // Native lambda metadata still unpaired.
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        self.owner.save_dirty_info().map_err(ShortcutError::into_callback_failure)
    }
}

enum Event { Uid(i32, i32), Home(i32) }
struct PostedEvent { owner: Arc<ShortcutAuthority>, event: Event, token: CallbackToken }
impl native_framework::native_message::RustMessageCallback for PostedEvent {
    fn identity(&self) -> CallbackToken { self.token }
    fn class_name_utf16(&self) -> Option<Vec<u16>> { None }
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        match self.event {
            Event::Uid(uid, state) => { self.owner.on_uid_state_changed(uid as u32, state); Ok(()) },
            Event::Home(user) => self.owner.on_default_launcher_changed(user as u32),
        }.map_err(ShortcutError::into_callback_failure)
    }
}
fn post(owner: &Arc<ShortcutAuthority>, handler: &Handler, event: Event) -> Result<(), CallbackFailure> {
    let callback = Arc::new(PostedEvent { owner: owner.clone(), event, token: CallbackToken::new() });
    unsafe { native_framework::native_handler_post_sdk_owner::post_message_delayed(
        handler.clone().into_owned_native_handle(), Some(callback), 0) }?;
    Ok(()) // Original injectPostToHandler ignores the returned false Boolean.
}
struct UidObserver { owner: Arc<ShortcutAuthority>, handler: Handler }
impl native_framework::native_activity_manager_framework_client::RawUidObserverCallbacks for UidObserver {
    fn on_uid_state_changed(&self, uid: i32, state: i32, _: i64, _: i32) -> binder::Result<()> {
        post(&self.owner, &self.handler, Event::Uid(uid, state))
            .map_err(native_framework::native_binder_failure_sdk::callback_failure_to_status)
    }
    fn on_uid_gone(&self, uid: i32, _: bool) -> binder::Result<()> {
        self.on_uid_state_changed(uid, 20, 0, 0)
    }
}
struct RoleListener { owner: Arc<ShortcutAuthority>, handler: Handler }
impl native_role_client::RoleHoldersChangedListener for RoleListener {
    fn on_role_holders_changed(&self, name: &str, user: i32) {
        if let Err(original) = self.try_on_role_holders_changed(name, user) {
            // Existing void original callback boundary: retain the same producer failure on
            // this attached Thread. The selected Handler delegate calls the fallible method
            // directly; neither path turns an enqueue failure into success or a Rust panic.
            unsafe { native_framework::native_handler_runtime_owner::pend_callback_failure(
                original.into_owned_handle()); }
        }
    }
    fn try_on_role_holders_changed(&self, name: &str, user: i32) -> Result<(), CallbackFailure> {
        if name == native_role_client::ROLE_HOME { post(&self.owner, &self.handler, Event::Home(user))?; }
        Ok(())
    }
}
