// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The manifest SyncJobService. Its three class-static maps survive Service reconstruction;
//! ActivityThread remains responsible for construction, attachment, binding and destruction.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::sync_storage::{manager::{SyncLogger, SyncManager, SyncResult}, operation::from_job_extras};
use binder::SpIBinder;
use native_framework::native_activity_thread_runtime::{NativeService, NativeServiceContext};
use native_framework::native_handler_runtime::Handler;
use native_framework::native_job_service_client::{JobParameters, JobServiceCallbacks, JobServiceEngine};
use native_framework::ServiceLifecycle;
use native_framework::native_intent::Intent;
type ServiceStartArgs = native_framework::ServiceStartArgs<Intent>;
use native_monitor_client::Monitor;
use once_cell::sync::{Lazy, OnceCell};
use std::{collections::BTreeMap, sync::{Arc, Mutex}};

// These original monitors are distinct. The short native publication lock is not held
// through callbacks and does not replace either Java class monitor or sLock.
static CLASS_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);
static S_LOCK: Lazy<Monitor> = Lazy::new(Monitor::new);
static INSTANCE: Mutex<Option<Arc<SyncJobService>>> = Mutex::new(None);
static JOB_STATE: Lazy<Mutex<JobState>> = Lazy::new(|| Mutex::new(JobState::default()));
#[derive(Default)]
struct JobState {
    params: BTreeMap<i32, JobParameters>,
    started: BTreeMap<i32, bool>,
    start_uptime: BTreeMap<i32, u64>,
}
/// One original Service and its lazy, per-instance Engine/Binder identity.
pub struct SyncJobService {
    logger: Arc<dyn SyncLogger>,
    main: Handler, engine: OnceCell<Arc<JobServiceEngine>>,
    // The static original Service instance keeps its attached base Context alive too.
    _context: NativeServiceContext,
}
fn lock<T>(state: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn wtf(message: &str) -> SyncResult<()> {
    native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
        "SyncManager", message).map(|_| ())
        .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)
}
impl SyncJobService {
    /// Retains the original main Handler, logger and attached service Context.
    pub fn new(main: &Handler, logger: Arc<dyn SyncLogger>, context: NativeServiceContext) -> Arc<Self> {
        Arc::new(Self { logger, main: main.clone(), engine: OnceCell::new(), _context: context })
    }
    /// First bind constructs; every repeat bind returns the SAME original engine Binder.
    pub fn on_bind(self: &Arc<Self>) -> SpIBinder {
        self.engine.get_or_init(|| {
            let callbacks: Arc<dyn JobServiceCallbacks> = self.clone();
            JobServiceEngine::new(&self.main, Arc::downgrade(&callbacks))
        }).binder()
    }
    fn post_finished(&self, params: JobParameters, reschedule: bool) -> SyncResult<()> {
        self.engine.get().expect("onStartJob follows onBind").job_finished(params, reschedule)
    }
    /// Tests the original class-static service publication under its lock.
    pub fn is_ready() -> bool { let _guard = S_LOCK.enter(); lock(&INSTANCE).is_some() }
    fn ready(user: i32) -> SyncResult<bool> {
        Ok(SyncManager::job_instance()?.map_or(false, |manager|
            Self::is_ready() && manager.ready_for_sync_job(user)))
    }
    fn start(self: Arc<Self>, params: JobParameters) -> SyncResult<bool> {
        { let _guard = CLASS_MONITOR.enter(); *lock(&INSTANCE) = Some(self.clone()); }
        self.logger.purge_old_logs()?;
        let Some(operation) = from_job_extras(&params.extras)? else {
            wtf(&format!("Got invalid job {}", params.job_id))?; return Ok(false);
        };
        let ready = Self::ready(operation.target.user_id)?;
        self.logger.log(format!("onStartJob() jobid={} op={} readyToSync{ready}", params.job_id, operation.key))?;
        if !ready { self.post_finished(params, !operation.is_periodic)?; return Ok(true); }
        let verbose = native_framework::native_log_output::is_loggable("SyncManager", 2);
        let id = params.job_id;
        { let _guard = S_LOCK.enter(); let mut state = lock(&JOB_STATE);
            state.params.insert(id, params); state.started.remove(&id);
            state.start_uptime.insert(id, native_framework::native_handler_runtime::uptime_millis()); }
        if verbose { native_framework::native_log_output::verbose(
            native_framework::native_log_output::SYSTEM, "SyncManager",
            &format!("Got start job message {:?}", operation.target)); }
        // Publish callback/maps BEFORE post, not after a potentially reentrant dispatch.
        if let Some(manager) = SyncManager::job_instance()? { manager.post_start_sync_job(operation)?; }
        Ok(true)
    }
    fn stop(&self, params: JobParameters) -> SyncResult<bool> {
        if native_framework::native_log_output::is_loggable("SyncManager", 2) {
            native_framework::native_log_output::verbose(native_framework::native_log_output::SYSTEM,
                "SyncManager", &format!("onStopJob called {}, reason: {}", params.job_id, params.internal_stop_reason())); }
        let Some(operation) = from_job_extras(&params.extras)? else {
            wtf(&format!("Got invalid job {}", params.job_id))?; return Ok(false);
        };
        let ready = Self::ready(operation.target.user_id)?;
        self.logger.log(format!("onStopJob() jobid={} readyToSync={ready}", params.job_id))?;
        { let _guard = S_LOCK.enter();
            let (start, started) = { let mut state = lock(&JOB_STATE); state.params.remove(&params.job_id);
                (state.start_uptime.get(&params.job_id).copied().unwrap_or(0),
                    state.started.get(&params.job_id).copied().unwrap_or(false)) };
            let now = native_framework::native_handler_runtime::uptime_millis();
            if now.wrapping_sub(start) > 60_000 && ready && !started {
                let message = format!("Job {} didn't start:  startUptime={start} nowUptime={now} params=job:#{}:sr=[{}/{:?}]:{}",
                    params.job_id, params.job_id, params.internal_stop_reason(), params.debug_stop_reason(), operation.key);
                self.logger.log(message.clone())?; wtf(&message)?; }
            let mut state = lock(&JOB_STATE); state.started.remove(&params.job_id); state.start_uptime.remove(&params.job_id);
        }
        if let Some(manager) = SyncManager::job_instance()? {
            manager.post_stop_sync_job(operation, params.internal_stop_reason() != 0,
                params.internal_stop_reason() == 3)?;
        }
        Ok(false)
    }
    /// Records the original job-start marker under the shared job-state lock.
    pub fn mark_sync_started(job_id: i32) {
        let _guard = S_LOCK.enter(); lock(&JOB_STATE).started.insert(job_id, true);
    }
    /// Completion retains the original callback. Remove only AFTER jobFinished posts.
    pub fn call_job_finished(job_id: i32, reschedule: bool, why: &str) -> SyncResult<()> {
        let instance = { let _guard = S_LOCK.enter(); let instance = lock(&INSTANCE).clone();
            if instance.is_none() { wtf("sInstance == null")?; } instance };
        let Some(instance) = instance else { return Ok(()); };
        let _guard = S_LOCK.enter();
        let params = lock(&JOB_STATE).params.get(&job_id).cloned();
        instance.logger.log(format!("callJobFinished() jobid={job_id} needsReschedule={reschedule} why={why}"))?;
        if let Some(params) = params { instance.post_finished(params, reschedule)?; lock(&JOB_STATE).params.remove(&job_id); }
        else { native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
            "SyncManager", &format!("Job params not found for {job_id}")); }
        Ok(())
    }
}
impl JobServiceCallbacks for SyncJobService {
    fn on_start_job(self: Arc<Self>, params: JobParameters) -> SyncResult<bool> { self.start(params) }
    fn on_stop_job(&self, params: JobParameters) -> SyncResult<bool> { self.stop(params) }
    fn on_network_changed(&self, _: JobParameters) -> SyncResult<()> {
        // SyncJobService does not override JobService.onNetworkChanged.
        native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
            "JobService", "onNetworkChanged() not implemented in com.android.server.content.SyncJobService. Must override in a subclass.");
        Ok(())
    }
}
struct ServiceInstance { owner: Arc<SyncJobService> }
impl NativeService for ServiceInstance {
    fn abstract_input_method_service(&self)
        -> Option<Arc<native_framework::native_abstract_input_method_service::AbstractInputMethodService>> { None }
    fn window_configuration_changed(&mut self, configuration: &native_framework::native_configuration::ConfigurationReference)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // This original SyncJobService inherits Service's empty callback.
        let configuration = configuration.sdk_reference();
        self.on_configuration_changed(&configuration).map_err(|message|
            native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, message)))
    }
}
impl ServiceLifecycle<Intent> for ServiceInstance {
    fn constructor_class_identity(&self) -> native_framework::native_service_context_client::ServiceClassIdentity {
        native_framework::native_service_context_client::ServiceClassIdentity {
            name: "com.android.server.content.SyncJobService".to_utf16_vec(),
            simple_name: "SyncJobService".to_utf16_vec(),
        }
    }
    fn identity_hash_code(&self) -> i32 { Arc::as_ptr(&self.owner) as usize as u32 as i32 }
    fn object_to_string_utf16(&self)
        -> Result<Vec<u16>, native_framework::native_handler_runtime::CallbackFailure> {
        // The adapter is not the original SyncJobService. Its actual Arc allocation
        // owns the lazy JobServiceEngine and class-static Service publication.
        Ok(format!("com.android.server.content.SyncJobService@{:x}",
            self.identity_hash_code() as u32).to_utf16_vec())
    }
    fn on_create(&mut self) -> Result<(), String> { Ok(()) }
    fn on_start_command(&mut self, _: &ServiceStartArgs) -> Result<i32, String> { Ok(1) }
    fn on_task_removed(&mut self, _: &ServiceStartArgs) -> Result<(), String> { Ok(()) }
fn on_bind(&mut self, _: &Intent) -> Result<Option<SpIBinder>, native_framework::native_handler_runtime::CallbackFailure> { Ok(Some(self.owner.on_bind())) }
fn on_rebind(&mut self, _: &Intent) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> { Ok(()) }
fn on_unbind(&mut self, _: &Intent) -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> { Ok(false) }
fn on_destroy(&mut self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> { Ok(()) }
}
/// Creates the original manifest service with its per-instance engine and attached Context.
pub fn instantiate_service(context: NativeServiceContext, main: &Handler,
    logger: Arc<dyn SyncLogger>) -> Box<dyn NativeService> {
    Box::new(ServiceInstance { owner: SyncJobService::new(main, logger, context) })
}
