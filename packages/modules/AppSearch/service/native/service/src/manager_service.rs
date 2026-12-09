// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppSearchManagerService's actual local Binder initialize/schema/put
//! host. Callback invocation, per-user executors and finally stats keep their
//! original ordering; successful service absence is never synthesized.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{
    config::FrameworkAppSearchConfig,
    executors::{shared_executor, ExecutorManager, ExecutorService},
    helper::{invoke_batch, invoke_error, invoke_result, ServiceImplHelper},
    platform_logger::CallStats,
    user_instance::{AppSearchUserInstance, AppSearchUserInstanceManager},
};
use framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState;
use native_appsearch_localstorage::stats::{OptimizeStats, SetSchemaStats};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::{
    native_array_map::ArrayMap,
    native_context_impl::{NativeApplicationContext, NativeContextPackageManager},
};
use native_framework::native_app_search_manager::{
    model::{
        AppSearchResult, BatchResult, Document, GetByDocumentIdRequest, RemoveByDocumentIdRequest,
        SetSchemaRequest, SearchSpec,
    },
    service::{BatchReceiver, ResultReceiver, ResultValue, SearchService},
    session::throwable_to_result,
};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard};
type Result<T> = std::result::Result<T, CallbackFailure>;
fn lock<T>(v: &Mutex<T>) -> MutexGuard<'_, T> {
    v.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn elapsed() -> i64 {
    native_framework::native_system_clock_client::elapsed_realtime()
}
fn latency(start: i64) -> i32 {
    elapsed().wrapping_sub(start) as i32
}
fn binder_latency(start: i64, binder: i64) -> i32 {
    (start.wrapping_sub(binder) as i32).wrapping_mul(2)
}
// Stack-only diagnostic text over already-returned scalar values. No
// Throwable/readout, document projection, traversal or callback is requested.
fn app_search_diagnostic(phase:&str,detail:std::fmt::Arguments<'_>){
    let enabled=native_framework::native_system_properties::get_boolean(
        "ro.boot.native_core_diagnostic",false).unwrap_or(false)
        ||native_framework::native_system_properties::get_boolean(
            "ro.boot.native_core_diagnostic_ams_ready",false).unwrap_or(false);
    if enabled{native_log_output::info_record(native_log_output::SYSTEM,"NativeAppSearchDiag",
        &format!("client=Service phase={phase} {detail}"));}
}
/// Original AppSearchManagerService owner/value for the selected AppSearch path.
pub struct AppSearchManagerService {
    /// Original context field.
    pub(crate) context: NativeApplicationContext,
    /// Original config field.
    pub(crate) config: Arc<FrameworkAppSearchConfig>,
    /// Original executors field.
    pub(crate) executors: Arc<ExecutorManager>,
    /// Original shared executor field.
    pub(crate) shared_executor: Arc<ExecutorService>,
    package_manager: Mutex<Option<NativeContextPackageManager>>,
    helper: Mutex<Option<Arc<ServiceImplHelper>>>,
    instances: Mutex<Option<Arc<AppSearchUserInstanceManager>>>,
}
impl AppSearchManagerService {
    /// Original new operation on this owner's actual fields/objects.
    pub fn new(
        context: NativeApplicationContext,
        properties: SystemServerDeviceConfig,
    ) -> Result<Arc<Self>> {
        // Original static SHARED_EXECUTOR is initialized before the ctor's
        // environment/config and per-user ExecutorManager assignments.
        let shared = shared_executor(&properties)?;
        let config = FrameworkAppSearchConfig::get_instance(
            shared.clone(),
            properties.clone(),
            context.native_reference(),
        )?;
        let executors = Arc::new(ExecutorManager::new(config.clone(), properties));
        Ok(Arc::new(Self {
            context,
            config,
            executors,
            shared_executor: shared,
            package_manager: Mutex::new(None),
            helper: Mutex::new(None),
            instances: Mutex::new(None),
        }))
    }
    /// Original onStart prefix. The owning lifecycle must also perform its
    /// real receiver and StorageStats registration before reporting onStart.
    pub(crate) fn publish_and_initialize_fields(self: &Arc<Self>) -> Result<()> {
        let stub = native_framework::native_app_search_manager::service::new_binder(Stub(self.clone()));
        native_framework::native_framework_service_manager::add_service_original(
            &"app_search".to_utf16_vec(),
            &stub,
        )?;
        *lock(&self.package_manager) = self
            .context
            .package_manager()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let helper = ServiceImplHelper::new(self.context.clone(), self.executors.clone())?;
        *lock(&self.helper) = Some(helper);
        *lock(&self.instances) = Some(AppSearchUserInstanceManager::get_instance());
        Ok(())
    }
    /// Original helper operation on this owner's actual fields/objects.
    pub(crate) fn helper(&self) -> Result<Arc<ServiceImplHelper>> {
        lock(&self.helper)
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original instances operation on this owner's actual fields/objects.
    pub(crate) fn instances(&self) -> Result<Arc<AppSearchUserInstanceManager>> {
        lock(&self.instances)
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original original package manager operation on this owner's actual fields/objects.
    pub(crate) fn original_package_manager(&self) -> Option<NativeContextPackageManager> {
        lock(&self.package_manager).clone()
    }
    /// Original PHASE_BOOT_COMPLETED branch. Registration runs here, not at
    /// constructor, service publication, user unlock or an invented readiness event.
    pub fn on_boot_phase(&self, phase: i32) -> Result<()> {
        if phase == 1000 {
            crate::stats_collector::StatsCollector::get_instance(
                &self.context,
                self.shared_executor.clone(),
            )?;
        }
        Ok(())
    }
    fn log_call(&self, instance: &AppSearchUserInstance, stats: CallStats) -> Result<()> {
        instance.logger.log_call(&stats)
    }
    fn denied(
        &self,
        package: &str,
        database: &[u16],
        kind: i32,
        user: i32,
        clocks: [i64; 2],
        count: i32,
    ) -> Result<bool> {
        if !self.config.denylist()?.denied_database(
            &package.to_utf16_vec(),
            database,
            kind,
        ) {
            return Ok(false);
        }
        self.log_denied(package, Some(database), kind, user, clocks, [count, 9])?;
        Ok(true)
    }
    fn log_denied(
        &self,
        package: &str,
        database: Option<&[u16]>,
        kind: i32,
        user: i32,
        clocks: [i64; 2],
        outcome: [i32; 2],
    ) -> Result<()> {
        let total = latency(clocks[0]);
        let instance = self.instances()?.get(user)?;
        self.log_call(
            &instance,
            CallStats {
                package: Some(package.to_owned()),
                database: database.map(<[u16]>::to_vec),
                kind,
                status: outcome[1],
                total,
                binder_latency: binder_latency(clocks[0], clocks[1]),
                successes: 0,
                failures: outcome[0],
            },
        )
    }
    fn schedule_optimize(
        &self,
        user: i32,
        instance: Arc<AppSearchUserInstance>,
        mutation_size: Option<i32>,
    ) -> Result<()> {
        if self.helper()?.is_user_locked(user)? {
            return Ok(());
        }
        self.executors
            .user_executor(user)?
            .execute(Box::new(move || {
                let start = elapsed();
                let mut stats = OptimizeStats::default();
                let result = match mutation_size {
                    Some(size) => instance
                        .backend
                        .check_for_optimize_with_stats(size, Some(&mut stats)),
                    None => instance
                        .backend
                        .check_for_optimize_now_with_stats(Some(&mut stats)),
                }
                .map_err(|error| error.failure());
                let caught = match result {
                    Err(error) if is_exception(&error) => {
                        log_exception(5, "Error occurred when check for optimize", &error)
                    }
                    result => result,
                };
                stats.total = latency(start);
                if stats.native.get_num_original_documents() > 0 {
                    instance.logger.log_optimize(&stats)?;
                }
                caught
            }))
    }
}
fn is_exception(error: &CallbackFailure) -> bool {
    native_throwable_sdk::borrowed_readout(error).map_or(false, |view| {
        !view.context.is_null() && !view.operations.java_error && !view.operations.thread_death
    })
}
/// Original log exception operation on this owner's actual fields/objects.
pub(crate) fn log_exception(priority: i32, message: &str, error: &CallbackFailure) -> Result<()> {
    let view = native_throwable_sdk::borrowed_readout(error).ok_or_else(|| error.clone())?;
    unsafe {
        native_log_output::write_exception_utf16(
            0,
            priority,
            &"AppSearchManagerService".to_utf16_vec(),
            &message.to_utf16_vec(),
            view,
        )
        .map(|_| ())
    }
}
struct Stub(Arc<AppSearchManagerService>);
impl binder::Interface for Stub {}
impl SearchService for Stub {
    fn initialize(
        &self,
        caller: &AttributionSourceState,
        user: i32,
        binder_start: i64,
        callback: Arc<dyn ResultReceiver>,
    ) -> Result<()> {
        let start = elapsed();
        let target = self
            .0
            .helper()?
            .verify_with_result(caller, user, &callback)?;
        // Original package requireNonNull still runs after verification has
        // already reported a failure callback, before target-null early return.
        let package = caller
            .r#packageName
            .as_deref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .to_owned();
        let Some(target) = target else { return Ok(()); };
        if self
            .0
            .config
            .denylist()?
            .denied_package(&package.to_utf16_vec(), 1)
        {
            return invoke_result(&callback, AppSearchResult::failed(9, None));
        }
        let service = self.0.clone();
        let result_callback = callback.clone();
        let calling_package = package.clone();
        self.0
            .helper()?
            .execute_with_result(
                target,
                &callback,
                &calling_package,
                1,
                Box::new(move || {
                    let mut status = 0;
                    let mut instance = None;
                    let mut successes = 0i32;
                    let mut failures = 0i32;
                    let mut phase = "context.create";
                    let mut failed_operation = None;
                    let mut callback_code = None;
                    let body = (|| {
                        // Uses the REQUESTED UserHandle for Context creation, then
                        // the independently verified target for instance membership.
                        let context = service.context.create_context_as_user(user, 0)?;
                        phase = "instance.get_or_create";
                        let value = service.instances()?.get_or_create(
                            context,
                            target,
                            service.config.clone(),
                        )?;
                        instance = Some(value);
                        successes = successes.wrapping_add(1);
                        phase = "callback.success";
                        callback_code = Some(0);
                        app_search_diagnostic("initialize.instance.return",format_args!("user={target} code=0"));
                        invoke_result(&result_callback, AppSearchResult::success(None))
                    })();
                    let result = match body {
                        Ok(()) => Ok(()),
                        Err(error) => {
                            failed_operation = Some(phase);
                            failures = failures.wrapping_add(1);
                            (|| {
                                phase = "failure.to_result";
                                let result = throwable_to_result(&error)?;
                                status = result.code;
                                callback_code = Some(status);
                                phase = "callback.failure";
                                invoke_result(&result_callback, result)
                            })()
                        }
                    };
                    app_search_diagnostic("initialize.return",format_args!(
                        "user={target} operation={phase} failed_operation={failed_operation:?} callback_code={callback_code:?} callback_return_ok={} instance_returned={}",
                        result.is_ok(),instance.is_some()));
                    if let Some(instance) = instance {
                        let total = latency(start);
                        service.log_call(
                            &instance,
                            CallStats {
                                package: Some(package.clone()),
                                database: None,
                                kind: 1,
                                status,
                                total,
                                binder_latency: binder_latency(start, binder_start),
                                successes,
                                failures,
                            },
                        )?;
                    }
                    result
                }),
            )
            .map(|_| ())
    }
    fn set_schema(
        &self,
        caller: &AttributionSourceState,
        database: &[u16],
        request: &SetSchemaRequest,
        visibility: &[Arc<Document>],
        user: i32,
        binder_start: i64,
        migration: i32,
        callback: Arc<dyn ResultReceiver>,
    ) -> Result<()> {
        let start = elapsed();
        let verify_start = elapsed();
        let target = self
            .0
            .helper()?
            .verify_with_result(caller, user, &callback)?;
        let package = caller
            .r#packageName
            .as_deref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .to_owned();
        let Some(target) = target else { return Ok(()); };
        if self
            .0
            .denied(&package, database, 2, target, [start, binder_start], 1)?
        {
            return invoke_result(&callback, AppSearchResult::failed(9, None));
        }
        let verify_end = elapsed();
        let wait_start = elapsed();
        let service = self.0.clone();
        let result_callback = callback.clone();
        let database = database.to_vec();
        let log_database = database.clone();
        let source_request = request.clone();
        let source_visibility = visibility.to_vec();
        let calling_package = package.clone();
        let accepted = self.0.helper()?.execute_with_result(
            target,
            &callback,
            &calling_package,
            2,
            Box::new(move || {
                let wait_end = elapsed();
                let mut status = 0;
                let mut instance = None;
                let mut successes = 0i32;
                let mut failures = 0i32;
                let mut stats = SetSchemaStats {
                    package: package.clone(),
                    database: database.clone(),
                    ..Default::default()
                };
                let body = (|| {
                    let rebuild_start = elapsed();
                    let request = source_request.clone();
                    let visibility = source_visibility.to_vec();
                    let rebuild_end = elapsed();
                    let value = service.instances()?.get(target)?;
                    instance = Some(value.clone());
                    let response = value
                        .backend
                        .set_schema_with_stats(
                            &package,
                            &native_framework::native_app_search_manager::model::proto_text(&database),
                            &request,
                            &visibility,
                            Some(&mut stats),
                        )
                        .map_err(|error| error.failure())?;
                    successes = successes.wrapping_add(1);
                    invoke_result(
                        &result_callback,
                        AppSearchResult::success(Some(Arc::new(ResultValue::SetSchema(response)))),
                    )?;
                    let dispatch_start = elapsed();
                    value
                        .backend
                        .dispatch_change_notifications()
                        .map_err(|error| error.failure())?;
                    let dispatch_end = elapsed();
                    let optimize_start = elapsed();
                    service.schedule_optimize(target, value, None)?;
                    let optimize_end = elapsed();
                    // Original these five fields commit only after callback,
                    // notification dispatch AND optimize enqueue have succeeded.
                    stats.verify = verify_end.wrapping_sub(verify_start) as i32;
                    stats.executor = wait_end.wrapping_sub(wait_start) as i32;
                    stats.rebuild = rebuild_end.wrapping_sub(rebuild_start) as i32;
                    stats.dispatch = dispatch_end.wrapping_sub(dispatch_start) as i32;
                    stats.optimize = optimize_end.wrapping_sub(optimize_start) as i32;
                    Ok(())
                })();
                let result = match body {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        failures = failures.wrapping_add(1);
                        (|| {
                            let result = throwable_to_result(&error)?;
                            status = result.code;
                            invoke_result(&result_callback, result)
                        })()
                    }
                };
                if let Some(instance) = instance {
                    let total = latency(start);
                    service.log_call(
                        &instance,
                        CallStats {
                            package: Some(package.clone()),
                            database: Some(database.clone()),
                            kind: 2,
                            status,
                            total,
                            binder_latency: binder_latency(start, binder_start),
                            successes,
                            failures,
                        },
                    )?;
                    stats.status = status;
                    stats.migration_call_type = migration;
                    stats.total = total;
                    instance.logger.log_schema(&stats)?;
                }
                result
            }),
        )?;
        if !accepted {
            self.0.log_denied(
                &calling_package,
                Some(&log_database),
                2,
                target,
                [start, binder_start],
                [1, 10],
            )?;
        }
        Ok(())
    }
    fn remove_by_query(&self, caller:&AttributionSourceState, database:&[u16],
        (query,spec):(&[u16],&SearchSpec), user:i32, binder_start:i64,
        callback:Arc<dyn ResultReceiver>) -> Result<()> {
        let start=elapsed();
        let target=self.0.helper()?.verify_with_result(caller,user,&callback)?;
        let package=caller.r#packageName.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.to_owned();
        let Some(target)=target else { return Ok(()); };
        if self.0.denied(&package,database,13,target,[start,binder_start],1)? {
            return invoke_result(&callback,AppSearchResult::failed(9,None));
        }
        let service=self.0.clone();
        let result_callback=callback.clone();
        let database=database.to_vec();
        let log_database=database.clone();
        let query=query.to_vec();
        let spec=spec.clone();
        let calling_package=package.clone();
        let accepted=self.0.helper()?.execute_with_result(target,&callback,&calling_package,13,Box::new(move || {
            let mut status=0;
            let mut instance=None;
            let mut successes=0_i32;
            let mut failures=0_i32;
            let body=(|| {
                let value=service.instances()?.get(target)?;
                instance=Some(value.clone());
                value.backend.remove_by_query(&package,&native_framework::native_app_search_manager::model::proto_text(&database),
                    &query,&spec).map_err(|error|error.failure())?;
                value.backend.persist(1).map_err(|error|error.failure())?;
                successes=successes.wrapping_add(1);
                invoke_result(&result_callback,AppSearchResult::success(None))?;
                value.backend.dispatch_change_notifications().map_err(|error|error.failure())?;
                service.schedule_optimize(target,value,None)
            })();
            let result=match body { Ok(())=>Ok(()), Err(error)=>{
                failures=failures.wrapping_add(1);
                (|| { let result=throwable_to_result(&error)?;status=result.code;
                    invoke_result(&result_callback,result) })()
            }};
            if let Some(instance)=instance {
                service.log_call(&instance,CallStats { package:Some(package.clone()),database:Some(database.clone()),
                    kind:13,status,total:latency(start),binder_latency:binder_latency(start,binder_start),successes,failures })?;
            }
            result
        }))?;
        if !accepted { self.0.log_denied(&calling_package,Some(&log_database),13,target,[start,binder_start],[1,10])?; }
        Ok(())
    }
    fn get_documents(
        &self,
        caller: &AttributionSourceState,
        database: &[u16],
        request: &GetByDocumentIdRequest,
        user: i32,
        binder_start: i64,
        callback: Arc<dyn BatchReceiver<Document>>,
    ) -> Result<()> {
        let start = elapsed();
        let target = self
            .0
            .helper()?
            .verify_with_batch(caller, user, &callback)?;
        let package = caller
            .r#packageName
            .as_deref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .to_owned();
        let Some(target) = target else { return Ok(()); };
        let count = request.ids().len() as i32;
        if self
            .0
            .denied(&package, database, 4, target, [start, binder_start], count)?
        {
            return invoke_error(&callback, AppSearchResult::failed(9, None));
        }
        let service = self.0.clone();
        let result_callback = callback.clone();
        let database = database.to_vec();
        let log_database = database.clone();
        let request = request.clone();
        let calling_package = package.clone();
        let accepted = self.0.helper()?.execute_with_batch(
            target,
            &callback,
            &calling_package,
            4,
            Box::new(move || {
                let mut status = 0;
                let mut instance = None;
                let mut successes = 0i32;
                let mut failures = 0i32;
                let body = (|| {
                    let mut success_map = ArrayMap::<Vec<u16>, Arc<Document>>::new();
                    let mut failure_map = ArrayMap::<Vec<u16>, AppSearchResult<Document>>::new();
                    let value = service.instances()?.get(target)?;
                    instance = Some(value.clone());
                    for id in request.ids() {
                        match value.backend.get_document_with_projections(
                            &package,
                            &native_framework::native_app_search_manager::model::proto_text(&database),
                            request.namespace(),
                            id,
                            request.projections(),
                        ) {
                            Ok(document) => {
                                success_map.insert(id.clone(), document);
                                failure_map.remove(id);
                                successes = successes.wrapping_add(1);
                            }
                            Err(error) => {
                                let result: AppSearchResult<Document> =
                                    throwable_to_result(&error.failure())?;
                                status = result.code;
                                failure_map.insert(id.clone(), result);
                                success_map.remove(id);
                                failures = failures.wrapping_add(1);
                            }
                        }
                    }
                    invoke_batch(
                        &result_callback,
                        BatchResult {
                            successes: success_map
                                .iter()
                                .map(|(id, document)| (id.clone(), Some(document.clone())))
                                .collect(),
                            failures: failure_map
                                .iter()
                                .map(|(id, result)| (id.clone(), result.clone()))
                                .collect(),
                        },
                    )
                })();
                let result = match body {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        failures = failures.wrapping_add(1);
                        (|| {
                            let result = throwable_to_result(&error)?;
                            status = result.code;
                            invoke_error(&result_callback, result)
                        })()
                    }
                };
                if let Some(instance) = instance {
                    service.log_call(
                        &instance,
                        CallStats {
                            package: Some(package.clone()),
                            database: Some(database.clone()),
                            kind: 4,
                            status,
                            total: latency(start),
                            binder_latency: binder_latency(start, binder_start),
                            successes,
                            failures,
                        },
                    )?;
                }
                result
            }),
        )?;
        if !accepted {
            self.0.log_denied(
                &calling_package,
                Some(&log_database),
                4,
                target,
                [start, binder_start],
                [count, 10],
            )?;
        }
        Ok(())
    }
    fn remove_by_document_id(
        &self,
        caller: &AttributionSourceState,
        database: &[u16],
        request: &RemoveByDocumentIdRequest,
        user: i32,
        binder_start: i64,
        callback: Arc<dyn BatchReceiver>,
    ) -> Result<()> {
        let start = elapsed();
        let target = self
            .0
            .helper()?
            .verify_with_batch(caller, user, &callback)?;
        let package = caller
            .r#packageName
            .as_deref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .to_owned();
        let Some(target) = target else { return Ok(()); };
        let count = request.ids().len() as i32;
        if self
            .0
            .denied(&package, database, 5, target, [start, binder_start], count)?
        {
            return invoke_error(&callback, AppSearchResult::failed(9, None));
        }
        let service = self.0.clone();
        let result_callback = callback.clone();
        let database = database.to_vec();
        let log_database = database.clone();
        let request = request.clone();
        let calling_package = package.clone();
        let accepted = self.0.helper()?.execute_with_batch(
            target,
            &callback,
            &calling_package,
            5,
            Box::new(move || {
                let mut status = 0;
                let mut instance = None;
                let mut successes = 0i32;
                let mut failures = 0i32;
                let body = (|| {
                    let mut success_map = ArrayMap::<Vec<u16>, ()>::new();
                    let mut failure_map = ArrayMap::<Vec<u16>, AppSearchResult<()>>::new();
                    let value = service.instances()?.get(target)?;
                    instance = Some(value.clone());
                    for id in request.ids() {
                        match value.backend.remove_document_utf16(
                            &package,
                            &native_framework::native_app_search_manager::model::proto_text(&database),
                            request.namespace(),
                            id,
                        ) {
                            Ok(()) => {
                                success_map.insert(id.clone(), ());
                                failure_map.remove(id);
                                successes = successes.wrapping_add(1);
                            }
                            Err(error) => {
                                let result: AppSearchResult<()> =
                                    throwable_to_result(&error.failure())?;
                                status = result.code;
                                failure_map.insert(id.clone(), result);
                                success_map.remove(id);
                                failures = failures.wrapping_add(1);
                            }
                        }
                    }
                    value.backend.persist(1).map_err(|error| error.failure())?;
                    invoke_batch(
                        &result_callback,
                        BatchResult {
                            successes: success_map.keys().map(|id| (id.clone(), None)).collect(),
                            failures: failure_map
                                .iter()
                                .map(|(id, result)| (id.clone(), result.clone()))
                                .collect(),
                        },
                    )?;
                    value
                        .backend
                        .dispatch_change_notifications()
                        .map_err(|error| error.failure())?;
                    service.schedule_optimize(target, value, Some(count))
                })();
                let result = match body {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        failures = failures.wrapping_add(1);
                        (|| {
                            let result = throwable_to_result(&error)?;
                            status = result.code;
                            invoke_error(&result_callback, result)
                        })()
                    }
                };
                if let Some(instance) = instance {
                    service.log_call(
                        &instance,
                        CallStats {
                            package: Some(package.clone()),
                            database: Some(database.clone()),
                            kind: 5,
                            status,
                            total: latency(start),
                            binder_latency: binder_latency(start, binder_start),
                            successes,
                            failures,
                        },
                    )?;
                }
                result
            }),
        )?;
        if !accepted {
            self.0.log_denied(
                &calling_package,
                Some(&log_database),
                5,
                target,
                [start, binder_start],
                [count, 10],
            )?;
        }
        Ok(())
    }
    fn put_documents(
        &self,
        caller: &AttributionSourceState,
        database: &[u16],
        documents: &[Arc<Document>],
        user: i32,
        binder_start: i64,
        callback: Arc<dyn BatchReceiver>,
    ) -> Result<()> {
        let start = elapsed();
        let target = self
            .0
            .helper()?
            .verify_with_batch(caller, user, &callback)?;
        let package = caller
            .r#packageName
            .as_deref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .to_owned();
        let Some(target) = target else { return Ok(()); };
        if self.0.denied(
            &package,
            database,
            3,
            target,
            [start, binder_start],
            documents.len() as i32,
        )? {
            return invoke_error(&callback, AppSearchResult::failed(9, None));
        }
        let service = self.0.clone();
        let result_callback = callback.clone();
        let database = database.to_vec();
        let log_database = database.clone();
        let documents = documents.to_vec();
        let count = documents.len() as i32;
        let calling_package = package.clone();
        let accepted = self.0.helper()?.execute_with_batch(
            target,
            &callback,
            &calling_package,
            3,
            Box::new(move || {
                let mut status = 0;
                let mut instance = None;
                let mut successes = 0i32;
                let mut failures = 0i32;
                let body = (|| {
                    let mut success_map = ArrayMap::<Vec<u16>, ()>::new();
                    let mut failure_map = ArrayMap::<Vec<u16>, AppSearchResult<()>>::new();
                    let value = service.instances()?.get(target)?;
                    instance = Some(value.clone());
                    for document in &documents {
                        match value.backend.put_document_with_logger(
                            &package,
                            &native_framework::native_app_search_manager::model::proto_text(&database),
                            document,
                            true,
                            Some(&*value.logger),
                        ) {
                            Ok(()) => {
                                success_map.insert(document.id.clone(), ());
                                failure_map.remove(&document.id);
                                successes = successes.wrapping_add(1);
                            }
                            Err(error) => {
                                let result: AppSearchResult<()> =
                                    throwable_to_result(&error.failure())?;
                                status = result.code;
                                failure_map.insert(document.id.clone(), result);
                                success_map.remove(&document.id);
                                failures = failures.wrapping_add(1);
                            }
                        }
                    }
                    value.backend.persist(1).map_err(|error| error.failure())?;
                    invoke_batch(
                        &result_callback,
                        BatchResult {
                            successes: success_map.keys().map(|id| (id.clone(), None)).collect(),
                            failures: failure_map
                                .iter()
                                .map(|(id, result)| (id.clone(), result.clone()))
                                .collect(),
                        },
                    )?;
                    value
                        .backend
                        .dispatch_change_notifications()
                        .map_err(|error| error.failure())?;
                    service.schedule_optimize(target, value, Some(count))
                })();
                let result = match body {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        failures = failures.wrapping_add(1);
                        (|| {
                            let result = throwable_to_result(&error)?;
                            status = result.code;
                            invoke_error(&result_callback, result)
                        })()
                    }
                };
                if let Some(instance) = instance {
                    let total = latency(start);
                    service.log_call(
                        &instance,
                        CallStats {
                            package: Some(package.clone()),
                            database: Some(database.clone()),
                            kind: 3,
                            status,
                            total,
                            binder_latency: binder_latency(start, binder_start),
                            successes,
                            failures,
                        },
                    )?;
                }
                result
            }),
        )?;
        if !accepted {
            self.0.log_denied(
                &calling_package,
                Some(&log_database),
                3,
                target,
                [start, binder_start],
                [count, 10],
            )?;
        }
        Ok(())
    }
}
