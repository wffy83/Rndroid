// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManager's Native owner-thread construction boundary.
//!
//! Android 14 creates foreground, no-I/O `ServiceThread`s named `ActivityManager` and
//! `ActivityManager:procStart`, constructs the process-shared `BackgroundThread` through
//! AppProfiler before AppOps, and passes its own MainHandler to AppOps. AMS later places
//! `android.bg` in the system cpuset after updating its internal process state. This type
//! preserves those ownership and ordering boundaries.

#[cfg(not(native_services_image))]
extern crate self as native_activity_manager_runtime;
#[cfg(not(native_services_image))]
extern crate native_activity_manager_user_broadcast_payload;
#[cfg(not(native_services_image))]
extern crate native_activity_task_manager_internal_client;
#[cfg(not(native_services_image))]
extern crate native_appstate_tracker_client;
#[cfg(not(native_services_image))]
extern crate native_battery_stats_device_idle;
#[cfg(not(native_services_image))]
extern crate native_fg_thread;
#[cfg(not(native_services_image))]
extern crate native_package_state;
#[cfg(not(native_services_image))]
extern crate native_power_manager_internal_client;
#[cfg(not(native_services_image))]
extern crate native_rescue_party;
#[cfg(not(native_services_image))]
extern crate native_safe_activity_options;
#[cfg(not(native_services_image))]
extern crate native_service_thread;
#[cfg(not(native_services_image))]
extern crate native_system_config;
#[cfg(not(native_services_image))]
extern crate native_ui_thread;
#[cfg(not(native_services_image))]
extern crate native_uri_grants_internal_client;
#[cfg(not(native_services_image))]
extern crate native_usage_stats_internal_client;
#[cfg(not(native_services_image))]
extern crate native_user_broadcast_payload;
#[cfg(not(native_services_image))]
extern crate native_user_client;
#[cfg(not(native_services_image))]
extern crate native_watchdog;

pub mod app_errors;
#[cfg(target_os = "android")]
mod base_error_dialog;
#[cfg(target_os = "android")]
pub mod app_not_responding_dialog;
#[cfg(target_os = "android")]
mod error_dialog_controller;
pub mod app_profiler;
pub mod low_mem_detector;
pub mod app_battery_tracker;
pub mod app_restriction_controller;
pub mod app_state_tracker;
pub mod app_exit_info;
pub mod association;
pub mod background_start;
pub mod boot_phase;
pub mod broadcast;
pub mod broadcast_policy;
#[cfg(target_os = "android")]
pub mod content_provider;
pub mod device_idle;
pub mod fgs_temp_allowlist;
pub mod intent_firewall;
#[cfg(target_os = "android")]
pub mod injector;
#[cfg(target_os = "android")]
pub mod lifecycle;
#[cfg(target_os = "android")]
pub mod activity_usage;
mod settings_client;
pub use settings_client::NativeActivityManagerSettingsClient;
pub mod media_projection;
pub mod native_crash_listener;
pub mod oom_adjuster;
mod platform_compat_cache;
#[cfg(target_os = "android")]
mod cache_oom_ranker;
#[cfg(target_os = "android")]
mod cached_app_optimizer;
pub mod oom_adj_profiler;
pub mod pending_intent;
mod pre_boot_broadcaster;
#[cfg(target_os = "android")]
pub mod pre_boot_notification;
pub mod permission;
pub mod process;
pub mod process_kernel;
#[cfg(target_os = "android")]
mod process_oom;
pub mod services;
mod state;
pub use state::SharedActivityManagerState;
pub mod system_server_wtf;
pub mod uid_observer;
#[cfg(target_os = "android")]
pub mod user_bridge;
pub mod user_controller;

#[cfg(native_services_image)]
use crate::native_power as power_manager_internal;
#[cfg(not(native_services_image))]
use crate::native_power_manager_internal_client as power_manager_internal;
use native_framework::native_background_thread::BackgroundThread;
use native_framework::native_handler_runtime::{
    move_thread_to_system_cpuset, Handler, HandlerExecutor, MessageQueue,
    THREAD_PRIORITY_BACKGROUND, THREAD_PRIORITY_FOREGROUND, THREAD_PRIORITY_TOP_APP_BOOST,
};
use crate::native_service_thread::ServiceThread;
#[cfg(target_os = "android")]
use crate::native_watchdog::{Monitor as WatchdogMonitor, Watchdog};
#[cfg(all(target_os = "android", native_services_image))]
use crate::window_manager::window_manager_local_service::WindowManagerInternal;
use crate::native_ui_thread::UiThread;
use permission::ActivityManagerPermissionAuthority;
use std::io;
use std::process as std_process;
use std::sync::{Arc, Mutex};
use uid_observer::{UidObserverController, UidStateAuthority};

pub use system_server_wtf::{
    ActivityManagerSystemServerWtfAuthority, SystemServerWtfBuildFacts, SystemServerWtfDropBox,
    SystemServerWtfSettings,
};

#[cfg(target_os = "android")]
struct ActivityManagerWatchdogMonitor(state::SharedActivityManagerState);

#[cfg(target_os = "android")]
impl WatchdogMonitor for ActivityManagerWatchdogMonitor {
    fn name(&self) -> &'static str { "com.android.server.am.ActivityManagerService" }
    fn monitor(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // ActivityManagerService.monitor only enters its original synchronized(this) monitor.
        let _guard = self.0.lock_owner();
        Ok(())
    }
}

/// ActivityManagerService.getTagForIntentSender on the original AMS monitor and record fields.
/// Unknown/null senders return null; no permission gate or identity clearing belongs here.
pub fn get_tag_for_intent_sender(
    processes: &process::ProcessListAuthority,
    controller: &pending_intent::PendingIntentControllerAuthority,
    target: Option<&binder::SpIBinder>,
    prefix: Option<&str>,
) -> Option<String> {
    // Release the controller's lookup lock before entering synchronized(AMS).
    let record = target.and_then(|target| controller.tag_record(target))?;
    let state = processes.shared_state();
    let _monitor = state.lock_owner();
    let mut record = record.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let intent = record.request_intent.as_ref()?;
    // Native strings do not expose Java String object identity; retain the record-local cache
    // for value-equivalent prefixes without exposing mutable fields to the Binder facade.
    if record.last_tag.is_some() && record.last_prefix.as_deref() == prefix {
        return record.last_tag.clone();
    }
    let suffix = intent.action.clone().unwrap_or_else(|| intent.component.as_ref()
        .map_or_else(|| "?".to_owned(), |component| component.flatten_to_short_string()));
    let mut tag = prefix.unwrap_or("").to_owned();
    tag.push_str(&suffix);
    record.last_prefix = prefix.map(str::to_owned);
    record.last_tag = Some(tag.clone());
    Some(tag)
}

/// Narrow operation on the WMS object retained by AMS.setWindowManager.
#[cfg(target_os = "android")]
pub type ActivityManagerDisplaySizeQuery =
    dyn Fn(i32) -> Result<Option<(i32, i32)>, String> + Send + Sync;

/// Shared reference to the original nullable AMS.mWindowManager, not a second WMS lookup.
#[cfg(target_os = "android")]
pub type ActivityManagerWindowManagerReference =
    Arc<Mutex<Option<Arc<ActivityManagerDisplaySizeQuery>>>>;

/// Reference to original AMS.mLocalPowerManager, assigned by initPowerManagement.
#[cfg(target_os = "android")]
pub type ActivityManagerPowerManagerReference =
    Arc<Mutex<Option<power_manager_internal::PowerManagerInternal>>>;

/// Native portion of ActivityManager construction needed by system-server owners.
pub struct ActivityManagerRuntime {
    #[cfg(target_os = "android")]
    injector: Arc<injector::ActivityManagerInjector>,
    #[cfg(target_os = "android")]
    window_manager: ActivityManagerWindowManagerReference,
    #[cfg(all(target_os = "android", native_services_image))]
    window_manager_internal: Arc<Mutex<Option<Arc<WindowManagerInternal>>>>,
    #[cfg(target_os = "android")]
    usage_stats: Arc<Mutex<Option<crate::native_usage_stats_internal_client::UsageStatsInternal>>>,
    #[cfg(target_os = "android")]
    activity_usage_providers: Arc<activity_usage::Providers>,
    #[cfg(target_os = "android")]
    local_power_manager: ActivityManagerPowerManagerReference,
    #[cfg(target_os = "android")]
    uri_grants: Option<Arc<crate::native_uri_grants_internal_client::UriGrantsManagerInternal>>,
    boot_phase: boot_phase::ActivityManagerBootPhase,
    boot_flags: boot_phase::ActivityManagerBootFlags,
    process_lock: Arc<parking_lot::ReentrantMutex<()>>,
    owner_thread: ServiceThread,
    main_handler: Handler,
    ui_thread: Arc<UiThread>,
    ui_handler: Handler,
    #[cfg(target_os = "android")]
    ui_anr_dispatcher: Arc<app_errors::AnrUiDispatcher>,
    proc_start_thread: ServiceThread,
    proc_start_handler: Handler,
    kill_thread: ServiceThread,
    kill_handler: Handler,
    background_thread: Arc<BackgroundThread>,
    app_profiler: Arc<app_profiler::AppProfiler>,
    oom_adj_profiler: Arc<oom_adj_profiler::OomAdjProfiler>,
    oom_adjuster_thread: ServiceThread,
    oom_adjuster_handler: Handler,
    uid_observers: UidObserverController,
    uid_state: Arc<UidStateAuthority>,
    permission_authority: Arc<ActivityManagerPermissionAuthority>,
    system_server_wtf: Mutex<Option<Arc<ActivityManagerSystemServerWtfAuthority>>>,
    media_projection_tokens: Arc<media_projection::ActivityManagerMediaProjectionTokens>,
    app_restriction: Option<Arc<app_restriction_controller::AppRestrictionController>>,
}

impl ActivityManagerRuntime {
    /// Original ContentProviderHelper.installSystemProviders final RescueParty callback.
    /// The same observer was registered immediately before this boot's noteBoot; this is not
    /// a new factory, an early SystemServer readiness requirement or a second Settings path.
    #[cfg(target_os = "android")]
    pub fn on_settings_provider_published(&self,
        observer: &Arc<crate::native_rescue_party::RescuePartyObserver>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        observer.on_settings_provider_published()
    }

    /// Creates AMS MainHandler and proc-start owners, then realizes AppProfiler's `android.bg`.
    pub fn start() -> io::Result<Self> {
        // AMS's field initializer runs before its constructor body and before ServiceThreads.
        let oom_adj_profiler = oom_adj_profiler::OomAdjProfiler::new();
        let service_pid = i32::try_from(std_process::id()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "system_server PID exceeds Android's signed PID range",
            )
        })?;
        let owner_thread =
            ServiceThread::start("ActivityManager", THREAD_PRIORITY_FOREGROUND, false)?;
        // MainHandler(Looper) calls Handler(looper, null, true). This SAME
        // identity is shared by Constants, boot-tail and the other AMS users.
        let main_handler = owner_thread.create_handler(true);
        let ui_thread = match UiThread::process_shared() {
            Ok(thread) => thread,
            Err(error) => {
                let _ = owner_thread.quit(false);
                let _ = owner_thread.join();
                return Err(error);
            }
        };
        // AMS's UiHandler is asynchronous and distinct from UiThread's process-shared Handler.
        #[cfg(target_os = "android")]
        let ui_anr_dispatcher = Arc::new(app_errors::AnrUiDispatcher::new());
        #[cfg(target_os = "android")]
        let ui_handler = unsafe { Handler::from_owned_native_handle(
            native_framework::native_handler_runtime_owner::new_rust_message_handler_on_owned_queue(
                ui_thread.queue().into_owned_native_handle(), true, ui_anr_dispatcher.clone())) };
        #[cfg(not(target_os = "android"))]
        let ui_handler = ui_thread.create_handler(true, false);
        let proc_start_thread = match ServiceThread::start(
            "ActivityManager:procStart",
            THREAD_PRIORITY_FOREGROUND,
            false,
        ) {
            Ok(thread) => thread,
            Err(error) => {
                let _ = owner_thread.quit(false);
                let _ = owner_thread.join();
                return Err(error);
            }
        };
        let proc_start_handler = proc_start_thread.create_handler(false);
        // ProcessList owns one I/O-capable background ServiceThread. Its MessageQueue owns the
        // lmkd socket listener and its Handler owns reconnect and process-group kill work.
        let kill_thread =
            match ServiceThread::start("ActivityManager:kill", THREAD_PRIORITY_BACKGROUND, true) {
                Ok(thread) => thread,
                Err(error) => {
                    let _ = owner_thread.quit(false);
                    let _ = proc_start_thread.quit(false);
                    let _ = owner_thread.join();
                    let _ = proc_start_thread.join();
                    return Err(error);
                }
            };
        let kill_handler = kill_thread.create_handler(true);
        let background_thread = match BackgroundThread::process_shared() {
            Ok(background) => background,
            Err(error) => {
                let _ = owner_thread.quit(false);
                let _ = proc_start_thread.quit(false);
                let _ = kill_thread.quit(false);
                let _ = owner_thread.join();
                let _ = proc_start_thread.join();
                let _ = kill_thread.join();
                return Err(error);
            }
        };
        oom_adj_profiler.attach_background_handler(&background_thread.handler());
        // AMS evaluates new LowMemDetector(this) before entering AppProfiler's constructor.
        // Host-only callers follow the original test constructor's null detector parameter.
        let profiler_background = background_thread.handler();
        #[cfg(target_os = "android")]
        let low_mem_detector = Some(low_mem_detector::LowMemDetector::new()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?);
        #[cfg(not(target_os = "android"))]
        let low_mem_detector = None;
        let app_profiler = app_profiler::AppProfiler::new(&profiler_background, low_mem_detector)
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        // OomAdjuster owns a separate non-I/O ServiceThread at TOP_APP_BOOST priority only for
        // potentially expensive setProcessGroup work.
        let oom_adjuster_thread =
            match ServiceThread::start("OomAdjuster", THREAD_PRIORITY_TOP_APP_BOOST, false) {
                Ok(thread) => thread,
                Err(error) => {
                    let _ = owner_thread.quit(false);
                    let _ = proc_start_thread.quit(false);
                    let _ = kill_thread.quit(false);
                    let _ = owner_thread.join();
                    let _ = proc_start_thread.join();
                    let _ = kill_thread.join();
                    return Err(error);
                }
            };
        let oom_adjuster_handler = oom_adjuster_thread.create_handler(false);
        let uid_observers = UidObserverController::attach(ui_handler.clone());
        let process_lock = Arc::new(parking_lot::ReentrantMutex::new(()));
        let uid_state = Arc::new(UidStateAuthority::new(uid_observers.clone(), process_lock.clone()));
        let permission_authority = Arc::new(ActivityManagerPermissionAuthority::new(service_pid));
        Ok(Self {
            #[cfg(target_os = "android")]
            injector: Arc::new(injector::ActivityManagerInjector::default()),
            #[cfg(target_os = "android")]
            window_manager: Arc::new(Mutex::new(None)),
            #[cfg(all(target_os = "android", native_services_image))]
            window_manager_internal: Arc::new(Mutex::new(None)),
            #[cfg(target_os = "android")]
            usage_stats: Arc::new(Mutex::new(None)),
            #[cfg(target_os = "android")]
            activity_usage_providers: Arc::new(activity_usage::Providers::new()),
            #[cfg(target_os = "android")]
            local_power_manager: Arc::new(Mutex::new(None)),
            #[cfg(target_os = "android")]
            uri_grants: crate::native_uri_grants_internal_client::UriGrantsManagerInternal::get().map(Arc::new),
            boot_phase: boot_phase::ActivityManagerBootPhase::default(),
            boot_flags: boot_phase::ActivityManagerBootFlags::default(),
            process_lock,
            owner_thread,
            main_handler,
            ui_thread,
            ui_handler,
            #[cfg(target_os = "android")]
            ui_anr_dispatcher,
            proc_start_thread,
            proc_start_handler,
            kill_thread,
            kill_handler,
            background_thread,
            app_profiler,
            oom_adj_profiler,
            oom_adjuster_thread,
            oom_adjuster_handler,
            uid_observers,
            uid_state,
            permission_authority,
            system_server_wtf: Mutex::new(None),
            media_projection_tokens: Arc::new(media_projection::ActivityManagerMediaProjectionTokens::new()),
            app_restriction: None,
        })
    }

    /// Original mBootPhase owner field, shared with this service's Lifecycle dispatch only.
    pub fn boot_phase_state(&self) -> boot_phase::ActivityManagerBootPhase {
        self.boot_phase.clone()
    }

    /// Same AMS volatile `mBooting`/`mBooted` pair reached by Lifecycle and LocalService.
    pub fn boot_flags(&self) -> boot_phase::ActivityManagerBootFlags {
        self.boot_flags.clone()
    }

    /// Same AppProfiler instance constructed between ProcessList and OomAdjuster.
    pub fn app_profiler(&self) -> Arc<app_profiler::AppProfiler> { self.app_profiler.clone() }

    /// The one AMS OomAdjProfiler, available before BatteryStatsService.create.
    pub fn oom_adj_profiler(&self) -> Arc<oom_adj_profiler::OomAdjProfiler> {
        Arc::clone(&self.oom_adj_profiler)
    }

    /// Same nullable LocalService reference captured during original AMS construction.
    #[cfg(target_os = "android")]
    pub fn uri_grants(&self) -> Option<Arc<crate::native_uri_grants_internal_client::UriGrantsManagerInternal>> {
        self.uri_grants.clone()
    }

    /// The same AMS token map for ActivityManagerInternal notifications and FGS checks.
    pub fn media_projection_tokens(&self) -> Arc<media_projection::ActivityManagerMediaProjectionTokens> {
        Arc::clone(&self.media_projection_tokens)
    }

    /// Constructs and retains this AMS instance's one AppRestrictionController. The host
    /// calls this during AMS construction, not from ActiveServices' phase-500 checker.
    pub fn construct_app_restriction_controller(
        &mut self, context: Arc<dyn app_restriction_controller::AppRestrictionContext>,
    ) -> Result<(), String> {
        if self.app_restriction.is_some() {
            return Err("AMS AppRestrictionController already constructed".to_owned());
        }
        self.app_restriction = Some(Arc::new(
            app_restriction_controller::AppRestrictionController::new(context)?));
        Ok(())
    }

    /// Same pre-PMS controller; handing it to ActiveServices does not run exemption queries.
    pub fn app_restriction_controller(&self)
        -> Result<Arc<app_restriction_controller::AppRestrictionController>, String> {
        self.app_restriction.clone()
            .ok_or_else(|| "AMS AppRestrictionController not constructed".to_owned())
    }

    /// ProcessStatsService.scheduleRequestPssAllProcs keeps the original AMS Handler
    /// and posts before acquiring mProcLock. Its resident inward source is weak;
    /// each queued Runnable retains the same real AppProfiler through dispatch/release.
    #[cfg(target_os = "android")]
    pub fn process_stats_pss_requester(&self) -> Arc<dyn Fn(bool, bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> + Send + Sync> {
        use native_framework::native_handler_runtime::{
            CallbackFailure, HandlerError, uptime_millis};
        let profiler_source = Arc::downgrade(&self.app_profiler);
        let handler = self.main_handler.clone();
        let process_lock = Arc::clone(&self.process_lock);
        Arc::new(move |always, mem_lowered| {
            let profiler = profiler_source.upgrade().ok_or_else(|| CallbackFailure::new(
                io::Error::new(io::ErrorKind::Other,
                    "ProcessStats requestPssAllProcs lost its original AppProfiler source")))?;
            let process_lock = Arc::clone(&process_lock);
            match HandlerExecutor::new(&handler).execute_fallible(move || {
                let _process = process_lock.lock();
                profiler.request_pss_all_procs_lpr(uptime_millis(), always, mem_lowered)
            }) {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Original post's ignored false.
                Err(HandlerError::CallbackFailed(failure)) => Err(failure),
                Err(error) => Err(CallbackFailure::new(error)),
            }
        })
    }

    /// Returns the original AMS mProcLock shared by UID state and ProcessList.
    pub fn process_lock(&self) -> Arc<parking_lot::ReentrantMutex<()>> {
        self.process_lock.clone()
    }

    /// Returns AMS's MainHandler identity for AppOps and other true AMS consumers.
    pub fn main_handler(&self) -> Handler {
        self.main_handler.clone()
    }

    /// The same AMS.mInjector used by ProcessList's network-rule decision, not another cache.
    #[cfg(target_os = "android")]
    pub fn injector(&self) -> Arc<injector::ActivityManagerInjector> {
        self.injector.clone()
    }

    /// ActivityManagerService constructor: add its synchronized(this) monitor and mHandler
    /// to the already-started process Watchdog immediately before the initial OOM pass.
    #[cfg(target_os = "android")]
    pub fn register_watchdog(&self, processes: &process::ProcessListAuthority,
        watchdog: &Watchdog) {
        watchdog.add_monitor(Arc::new(ActivityManagerWatchdogMonitor(processes.shared_state())));
        watchdog.add_thread(self.main_handler());
    }

    /// ActivityManagerService.setWindowManager holds synchronized(this), assigns its WMS
    /// reference, performs a live nullable LocalServices lookup, then enters ATMS's distinct
    /// global monitor. The injected callback invokes the original ATMS instance synchronously
    /// with this exact WMS Arc, avoiding an AMS-runtime -> ATMS-runtime build dependency.
    /// A later ATMS failure does not roll either AMS field back.
    #[cfg(target_os = "android")]
    pub fn set_window_manager<W, E, F, Q>(&self, processes: &process::ProcessListAuthority,
        window_manager: Arc<W>, base_display_size: Q,
        set_activity_task_window_manager: F) -> Result<(), E>
    where
        W: Send + Sync + 'static,
        F: FnOnce(Arc<W>) -> Result<(), E>,
        Q: Fn(&W, i32) -> Result<Option<(i32, i32)>, String> + Send + Sync + 'static,
    {
        processes.with_activity_manager_monitor(|| {
            let same_wms = window_manager.clone();
            let retained: Arc<ActivityManagerDisplaySizeQuery> =
                Arc::new(move |display| base_display_size(same_wms.as_ref(), display));
            let old = self.window_manager.lock()
                .unwrap_or_else(|error| error.into_inner()).replace(retained);
            drop(old);
            #[cfg(native_services_image)]
            {
                // Retain the nullable lookup from this assignment for subsequent ANR dialogs.
                let internal = WindowManagerInternal::get();
                let old = std::mem::replace(&mut *self.window_manager_internal.lock()
                    .unwrap_or_else(|error| error.into_inner()), internal);
                drop(old);
            }
            set_activity_task_window_manager(window_manager)
        })
    }

    /// Original AMS.initPowerManagement: ATMS first, BatteryStats second, then the nullable
    /// PowerManagerInternal lookup. The caller supplies the SAME already-constructed
    /// BatteryStatsService, not another service or a host-owned power initialization policy.
    #[cfg(target_os = "android")]
    pub fn init_power_management(&self, init_activity_task_manager: impl FnOnce()
            -> Result<(), native_framework::native_handler_runtime::CallbackFailure>,
        init_battery_stats: impl FnOnce()
            -> Result<(), native_framework::native_handler_runtime::CallbackFailure>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        init_activity_task_manager()?;
        init_battery_stats()?;
        let manager = power_manager_internal::PowerManagerInternal::get();
        let previous = std::mem::replace(&mut *self.local_power_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), manager);
        drop(previous);
        Ok(())
    }

    /// LocalService shares the actual field, including a later setWindowManager assignment.
    #[cfg(target_os = "android")]
    pub fn window_manager_reference(&self) -> ActivityManagerWindowManagerReference {
        self.window_manager.clone()
    }

    /// Shares that AMS field, not OomAdjuster's separately captured constructor field.
    #[cfg(target_os = "android")]
    pub fn local_power_manager_reference(&self) -> ActivityManagerPowerManagerReference {
        Arc::clone(&self.local_power_manager)
    }

    /// Original setUsageStatsManager assigns AMS's reference before forwarding that same
    /// LocalService to ATMS. An ATMS failure does not roll back the AMS assignment.
    #[cfg(target_os = "android")]
    pub fn set_usage_stats_manager<E>(&self,
        usage: crate::native_usage_stats_internal_client::UsageStatsInternal,
        set_atms: impl FnOnce(crate::native_usage_stats_internal_client::UsageStatsInternal) -> Result<(), E>,
    ) -> Result<(), E> {
        let old = self.usage_stats.lock().unwrap_or_else(|e| e.into_inner()).replace(usage.clone());
        drop(old);
        set_atms(usage)
    }

    /// Retains AMS's actual nullable references, including later original setter assignments.
    /// The LocalService does not re-query LocalServices or copy any service authority.
    #[cfg(target_os = "android")]
    pub fn activity_usage_reference(&self) -> activity_usage::ActivityUsageReference {
        activity_usage::ActivityUsageReference::new(self.usage_stats.clone(),
            self.activity_usage_providers.clone())
    }

    /// Original attachApplication nullable options read, with its ApplicationInfo UID gate.
    #[cfg(target_os = "android")]
    pub fn content_capture_options_for_bind(&self, application_uid: u32, user: i32, package: &str)
        -> Result<Option<Arc<native_framework::native_content_capture_options::ContentCaptureOptions>>,
            native_framework::native_handler_runtime::CallbackFailure> {
        self.activity_usage_providers.bind_options(application_uid, user, package)
    }

    /// Original setContentCaptureManager point. Known null is distinct from an unported
    /// SystemServer guard/producer; callers may resolve it only with that original evidence.
    #[cfg(target_os = "android")]
    pub fn set_content_capture_manager(&self,
        provider: Option<Arc<dyn activity_usage::ContentCaptureActivityEvents>>) {
        self.activity_usage_providers.set_content_capture(provider);
    }

    /// Original VoiceInteractionManagerService.onStart -> AMI -> AMS assignment.
    /// Missing Native onStart is not evidence that this original nullable field is null.
    #[cfg(target_os = "android")]
    pub fn set_voice_interaction_manager_provider(&self,
        provider: Option<Arc<dyn activity_usage::VoiceActivityEvents>>) {
        self.activity_usage_providers.set_voice(provider);
    }

    /// Called only at original enabled ContentCapture startup with the explicit core recovery
    /// diagnostic flag. This does not claim a null provider or equivalent service startup.
    #[cfg(target_os = "android")]
    pub fn defer_content_capture_for_core_diagnostic(&self) {
        self.activity_usage_providers.defer_content_capture_for_core_diagnostic();
    }

    /// Original unconditional VoiceRecognitionManager startup is explicitly deferred only in
    /// core recovery diagnosis, together with its provider and destroyed callback.
    #[cfg(target_os = "android")]
    pub fn defer_voice_for_core_diagnostic(&self) {
        self.activity_usage_providers.defer_voice_for_core_diagnostic();
    }

    /// Returns AMS's owner MessageQueue.
    pub fn main_queue(&self) -> MessageQueue {
        self.owner_thread.queue()
    }

    /// Returns AMS's asynchronous UiHandler on the process-shared `android.ui` Looper.
    pub fn ui_handler(&self) -> Handler {
        self.ui_handler.clone()
    }
    /// Attaches AppErrors to AMS's existing UiHandler ANR dispatcher.
    #[cfg(target_os = "android")]
    pub fn attach_app_errors_ui(&self, errors: &app_errors::AppErrorsAuthority) -> Result<(),String> {
        self.ui_anr_dispatcher.attach(errors, self.ui_handler.clone())
    }
    /// Same nullable AMS.mWmInternal field, whose actual setWindowManager writer
    /// remains observable after AppErrors's earlier construction.
    #[cfg(all(target_os = "android", native_services_image))]
    pub(crate) fn error_dialog_window_manager_reference(&self) -> Arc<Mutex<Option<Arc<WindowManagerInternal>>>> {
        self.window_manager_internal.clone()
    }

    /// Returns the process-shared `android.ui` MessageQueue.
    pub fn ui_queue(&self) -> MessageQueue {
        self.ui_thread.queue()
    }

    /// Returns AMS's dedicated process-start Handler.
    pub fn proc_start_handler(&self) -> Handler {
        self.proc_start_handler.clone()
    }

    /// Returns AMS's dedicated process-start MessageQueue.
    pub fn proc_start_queue(&self) -> MessageQueue {
        self.proc_start_thread.queue()
    }

    /// Returns ProcessList's asynchronous `ActivityManager:kill` Handler.
    pub fn kill_handler(&self) -> Handler {
        self.kill_handler.clone()
    }

    /// Returns the MessageQueue that owns ProcessList's lmkd file-descriptor listener.
    pub fn kill_queue(&self) -> MessageQueue {
        self.kill_thread.queue()
    }

    /// Returns OomAdjuster's process-group setter Handler.
    pub fn oom_adjuster_handler(&self) -> Handler {
        self.oom_adjuster_handler.clone()
    }

    /// Returns OomAdjuster's process-group setter MessageQueue.
    pub fn oom_adjuster_queue(&self) -> MessageQueue {
        self.oom_adjuster_thread.queue()
    }

    /// Returns the process-shared `android.bg` Handler.
    pub fn background_handler(&self) -> Handler {
        self.background_thread.handler()
    }

    /// Returns the process-shared `android.bg` Executor.
    pub fn background_executor(&self) -> HandlerExecutor {
        self.background_thread.executor()
    }

    /// Returns the `android.bg` TID used by the AMS placement step.
    pub fn background_thread_id(&self) -> i32 {
        self.background_thread.thread_id()
    }

    /// Returns ActivityManager's process-lock UID state and observer authority.
    pub fn uid_state_authority(&self) -> Arc<UidStateAuthority> {
        Arc::clone(&self.uid_state)
    }

    /// Returns the one controller attached to AMS's asynchronous `android.ui` Handler.
    pub fn uid_observer_controller(&self) -> UidObserverController {
        self.uid_observers.clone()
    }

    /// Returns AMS's process-local permission decision authority.
    pub fn permission_authority(&self) -> Arc<ActivityManagerPermissionAuthority> {
        Arc::clone(&self.permission_authority)
    }

    /// Creates AMS's one system-server WTF route on the existing MainHandler.
    ///
    /// Build is initialized before AMS. DropBox is published later and is attached separately,
    /// as in the original nullable SystemServiceRegistry lookup at report-dispatch time.
    pub fn attach_system_server_wtf_authority(
        &self,
        build: Arc<dyn SystemServerWtfBuildFacts>,
        settings: Arc<dyn SystemServerWtfSettings>,
        uncaught_failure: fn(&str) -> !,
    ) -> Result<Arc<ActivityManagerSystemServerWtfAuthority>, String> {
        let mut attached = self
            .system_server_wtf
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if attached.is_some() {
            return Err("AMS system-server WTF authority is already attached".to_owned());
        }
        let authority =
            ActivityManagerSystemServerWtfAuthority::new(&self.main_handler, build, settings,
                uncaught_failure);
        *attached = Some(authority.clone());
        Ok(authority)
    }

    /// Performs AMS's post-OOM-adjust placement of `android.bg` into THREAD_GROUP_SYSTEM.
    pub fn place_background_thread_in_system_cpuset(&self) -> io::Result<()> {
        move_thread_to_system_cpuset(self.background_thread.thread_id())
    }

    /// Test/process teardown for the four AMS/ProcessList/OomAdjuster-owned ServiceThreads only.
    #[doc(hidden)]
    pub fn shutdown_owner_thread(self, safely: bool) -> std::thread::Result<()> {
        self.uid_observers.shutdown();
        let _ = self.owner_thread.quit(safely);
        let _ = self.proc_start_thread.quit(safely);
        let _ = self.kill_thread.quit(safely);
        let _ = self.oom_adjuster_thread.quit(safely);
        let _ = self.owner_thread.join()?;
        let _ = self.proc_start_thread.join()?;
        let _ = self.kill_thread.join()?;
        let _ = self.oom_adjuster_thread.join()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_handler_runtime::MessageOptions;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn ams_handler_and_shared_background_have_aosp_thread_ownership() {
        let activity_manager = ActivityManagerRuntime::start().unwrap();
        let (sender, receiver) = mpsc::channel();
        let sender = Arc::new(std::sync::Mutex::new(sender));
        let main = activity_manager.main_handler().typed(Arc::new({
            let sender = Arc::clone(&sender);
            move |(): ()| {
                sender
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .send(std::thread::current().name().unwrap().to_owned())
                    .unwrap()
            }
        }));
        let background_sender = Arc::clone(&sender);
        let background = activity_manager
            .background_handler()
            .typed(Arc::new(move |(): ()| {
                background_sender
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .send(std::thread::current().name().unwrap().to_owned())
                    .unwrap()
            }));
        let proc_start_sender = Arc::clone(&sender);
        let proc_start = activity_manager
            .proc_start_handler()
            .typed(Arc::new(move |(): ()| {
                proc_start_sender
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .send(std::thread::current().name().unwrap().to_owned())
                    .unwrap()
            }));
        let ui_sender = Arc::clone(&sender);
        let ui = activity_manager.ui_handler().typed(Arc::new(move |(): ()| {
            ui_sender
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .send(std::thread::current().name().unwrap().to_owned())
                .unwrap()
        }));
        main.send((), MessageOptions::default()).unwrap();
        ui.send((), MessageOptions::default()).unwrap();
        proc_start.send((), MessageOptions::default()).unwrap();
        background.send((), MessageOptions::default()).unwrap();
        let mut names = vec![
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
        ];
        names.sort();
        assert_eq!(
            names,
            vec![
                "ActivityManager".to_owned(),
                "ActivityManager:procStart".to_owned(),
                "android.bg".to_owned(),
                "android.ui".to_owned(),
            ]
        );
        activity_manager.shutdown_owner_thread(true).unwrap();
    }
}
