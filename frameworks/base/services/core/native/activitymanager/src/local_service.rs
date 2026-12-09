// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManagerService.LocalService: retains the same AMS fields, never copies their state.
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{activity_launch::ActivityManagerActivityLaunch,
    attach_policy::ActivityManagerConstantsAuthority,
    process_owner::{ActivityManagerProcessOwner, ActivityManagerTaskManagerBinding}};
use crate::native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority;
use crate::native_activity_manager_runtime::oom_adjuster::OomAdjusterActivitySource;
use crate::native_activity_manager_runtime::{ActivityManagerRuntime, uid_observer::UidStateAuthority, services::ActiveServicesAuthority};
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::{ActivityManagerInternal, ActivityManagerInternalTable};
use native_framework::native_activity_manager_internal_client::{
    ActivityProcessStart, DuplicateService, LOCAL_SERVICE_NAME,
    NotificationLease, ServiceNotificationPolicy};
use crate::native_activity_manager_runtime::user_controller::{UserControllerAuthority, ActivityManagerIncomingUserError};
use native_package_manager_internal_client::PackageManagerInternal;
#[cfg(native_services_image)]
use crate::native_local_manager_registry::DuplicateManager;
#[cfg(not(native_services_image))]
use native_activity_manager_local_client::{ActivityManagerLocalTable, DuplicateManager};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::{native_application_thread_client, native_throwable_sdk};
use native_framework::native_handler_runtime::{Handler, HandlerError, MessageOptions,
    TypedEventDispatcher};
#[cfg(not(native_services_image))]
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use parking_lot::ReentrantMutex;
use crate::native_activity_manager_runtime::app_restriction_controller::AppRestrictionController;
use native_framework::native_activity_manager_internal_client::AppBackgroundRestrictionListener;
use crate::native_activity_manager_runtime::pending_intent::PendingIntentControllerAuthority;
use crate::native_battery_stats_device_idle::{NativeBatteryStatsDeviceIdleOwner, alarm_failure_into_callback};
use native_activity_manager_compat_aidl::aidl::android::app::IUidObserver::IUidObserver;
use crate::native_activity_manager_runtime::uid_observer::UidObserverConfig;

const INTERACT_ACROSS_USERS_FULL: &str = "android.permission.INTERACT_ACROSS_USERS_FULL";

/// Original AMS mInternal. Construction does not publish it or start any owner/observer.
pub struct ActivityManagerLocalService {
    self_reference: std::sync::Weak<Self>,
    // The original AMS MainHandler, not another Handler identity or thread.
    main_handler: Handler,
    deterministic_uid_idle: std::sync::atomic::AtomicBool,
    uid_state: Arc<UidStateAuthority>,
    constants: Arc<ActivityManagerConstantsAuthority>,
    services: ActiveServicesAuthority,
    users: Arc<UserControllerAuthority>,
    app_errors: crate::native_activity_manager_runtime::app_errors::AppErrorsAuthority,
    process_lock: Arc<ReentrantMutex<()>>,
    boot_flags: crate::native_activity_manager_runtime::boot_phase::ActivityManagerBootFlags,
    // The AMS component owner retains this lifecycle for its whole lifetime. A back-reference
    // avoids an AMS -> ATMS -> LocalService -> AMS Arc cycle without copying boot state.
    boot_lifecycle: Mutex<Option<std::sync::Weak<super::boot_finalization::ActivityManagerBootLifecycle>>>,
    app_restriction: Arc<AppRestrictionController>,
    pending_intents: PendingIntentControllerAuthority,
    battery_stats: Arc<NativeBatteryStatsDeviceIdleOwner>,
    task_manager: ActivityManagerTaskManagerBinding,
    // Original AMS mCurResumedAppLock and its two fields. Storage is borrowed only briefly;
    // the original reentrant monitor spans both BSS calls and the intervening assignment.
    cur_resumed_app_lock: ReentrantMutex<()>,
    cur_resumed_app: Mutex<(Option<String>, i32)>,
    permissions: Arc<ActivityManagerPermissionAuthority>,
    processes: crate::native_activity_manager_runtime::process::ProcessListAuthority,
    // The same OomAdjuster allocated by this AMS's ProcessOwner, never a second graph.
    oom_adjuster: Arc<crate::native_activity_manager_runtime::oom_adjuster::OomAdjusterAuthority>,
    app_profiler: Arc<crate::native_activity_manager_runtime::app_profiler::AppProfiler>,
    kernel: Arc<crate::native_activity_manager_runtime::process_kernel::ProcessKernelAuthority>,
    window_manager: crate::native_activity_manager_runtime::ActivityManagerWindowManagerReference,
    local_power_manager: crate::native_activity_manager_runtime::ActivityManagerPowerManagerReference,
    // Reference to the one queue created by AMS component composition. The existing staged
    // construction does not yet expose that queue when LocalService is allocated.
    broadcasts: Mutex<Option<crate::native_activity_manager_runtime::broadcast::BroadcastQueueAuthority>>,
    activity_launch: Mutex<Option<Arc<ActivityManagerActivityLaunch>>>,
    activity_usage: crate::native_activity_manager_runtime::activity_usage::ActivityUsageReference,
    wakefulness: std::sync::atomic::AtomicI32,
    injector: Arc<crate::native_activity_manager_runtime::injector::ActivityManagerInjector>,
}

struct IdleUidDispatcher;
impl TypedEventDispatcher<Arc<ActivityManagerLocalService>> for IdleUidDispatcher {
    fn dispatch(&self, _: Arc<ActivityManagerLocalService>) {
        unreachable!("AMS MainHandler idleUids is fallible")
    }
    fn try_dispatch(&self, owner: Arc<ActivityManagerLocalService>)
        -> Result<(), CallbackFailure> {
        owner.processes.with_activity_manager_monitor(||
            owner.oom_adjuster.idle_uids(&owner.main_handler))
    }
}
/// Rust-only view of the same AMS LocalService reference NMS captured in onStart's init
/// arguments. It neither registers another service nor extends the internal C table.
#[cfg(not(native_services_image))]
#[derive(Clone)]
pub struct ActivityManagerLocalServiceLease(ActivityManagerInternal);

#[cfg(native_services_image)]
#[derive(Clone)]
pub struct ActivityManagerLocalServiceLease(Arc<ActivityManagerLocalService>);

#[cfg(native_services_image)]
impl ActivityManagerLocalServiceLease {
    /// Original nullable getService on the process-wide LocalServices registry.
    pub(crate) fn get() -> Option<Self> {
        native_framework::native_local_services::get_typed_service(LOCAL_SERVICE_NAME)
            .map(|service| Self(service.downcast::<ActivityManagerLocalService>()
                .expect("original ActivityManagerInternal publisher")))
    }
}

#[cfg(native_services_image)]
impl std::ops::Deref for ActivityManagerLocalServiceLease {
    type Target = ActivityManagerLocalService;

    fn deref(&self) -> &Self::Target { &self.0 }
}

#[cfg(not(native_services_image))]
impl ActivityManagerLocalServiceLease {
    /// Checks the publisher's original table before the AMS owner interprets its own context.
    /// The cloned reference keeps the single published `ActivityManagerLocalService` alive.
    pub fn from_internal(internal: &ActivityManagerInternal) -> Self {
        assert!(std::ptr::eq(
            unsafe { internal.original_local_service().table::<ActivityManagerInternalTable>() },
            &TABLE,
        ), "ActivityManagerInternal LocalServices owner changed");
        Self(internal.clone())
    }

    /// Original `LocalService.hasForegroundServiceNotification`, on the captured AMS owner.
    pub fn has_foreground_service_notification(
        &self, package: &str, user_id: i32, channel_id: Option<&str>,
    ) -> Result<bool, CallbackFailure> {
        let owner = unsafe { &*self.0.original_local_service().context()
            .cast::<ActivityManagerLocalService>() };
        owner.services.has_foreground_service_notification(package, user_id, channel_id)
    }
}
impl ActivityManagerLocalService {
    #[cfg(native_services_image)]
    pub(crate) fn immutable_pending_activity_as_app(&self, package: &str, uid: u32,
        attribution_tag: Option<&str>, intent: native_framework::native_intent::Intent)
        -> binder::Result<Option<binder::SpIBinder>> {
        use crate::native_activity_manager_runtime::pending_intent::{
            PendingIntentItem, PendingIntentKind, PendingIntentRequest,
        };
        let request = PendingIntentRequest {
            kind: PendingIntentKind::Activity,
            package_name: package.to_owned(),
            feature_id: attribution_tag.map(str::to_owned),
            activity_token: None,
            result_who: None,
            request_code: 0,
            intents: vec![PendingIntentItem { intent, owner_payload: Vec::new(), resolved_type: None }],
            flags: 0x0400_0000, // FLAG_IMMUTABLE
            options: Default::default(),
            user_id: (uid / 100_000) as i32,
        };
        super::create_pending_intent(&self.pending_intents,
            binder::ThreadState::get_calling_pid(), uid, request)
    }

    #[cfg(native_services_image)]
    pub(crate) fn has_foreground_service_notification(&self, package: &str,
        user_id: i32, channel_id: Option<&str>) -> Result<bool, CallbackFailure> {
        self.services.has_foreground_service_notification(package, user_id, channel_id)
    }
    /// AMS.appNotResponding(String,uid,TimeoutRecord): null checking precedes
    /// the AMS monitor; name lookup and enqueue both remain under that monitor.
    pub fn app_not_responding(&self, process_name: Option<&str>, uid: i32,
        timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>)
        -> Result<(), CallbackFailure> {
        let process_name = process_name.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        self.processes.with_activity_manager_monitor(|| {
            let Some(root) = self.processes.get_process_record_locked(process_name, uid) else {
                native_framework::native_log_output::error_nullable(
                    native_framework::native_log_output::SYSTEM,
                    Some(&"ActivityManager".to_utf16_vec()),
                    Some(&format!("Unknown process: {process_name}").to_utf16_vec()))?;
                return Ok(());
            };
            self.app_errors.app_not_responding_for_job_service(root, timeout)
        })
    }
    /// Original LocalService.noteWakeupAlarm -> AMS.noteWakeupAlarm. No AMS monitor or
    /// clearCallingIdentity is inserted; BSS owns its permission/Handler/Impl boundaries.
    pub fn note_wakeup_alarm(&self, sender: Option<&binder::SpIBinder>,
        work_source: Option<&native_framework::native_power_manager_interface::WorkSource>,
        mut source_uid: i32, source_package: Option<&str>, tag: Option<&str>)
        -> Result<(), CallbackFailure> {
        let work_source = work_source.filter(|source| !source.is_empty());
        if source_uid <= 0 && work_source.is_none() {
            let Some(uid) = sender.and_then(|sender| self.pending_intents.alarm_creator_uid(sender))
                else { return Ok(()); };
            source_uid = if uid == binder::ThreadState::get_calling_uid() as i32 { 1000 } else { uid };
        }
        // Posting BSS accounting precedes the live standby query and StatsLog. A later query
        // failure must not cancel the accepted post or replace its retained WorkSource.
        self.battery_stats.note_wakeup_alarm(source_package, source_uid, work_source, tag)
            .map_err(alarm_failure_into_callback)?;
        let mut bucket = 0;
        let (package, uid) = if let Some(source) = work_source {
            match source.entries.first().and_then(|entry| entry.package_name.as_deref()) {
                Some(package) => (Some(package), source.attribution_uid()),
                None => (source_package, source_uid),
            }
        } else { (source_package, source_uid) };
        if let Some(usage) = self.activity_usage.current_usage_stats_service() {
            let usage = crate::native_usage_stats_service::UsageStatsLocalServiceLease::from_internal(&usage)?;
            bucket = usage.get_app_standby_bucket(package,
                native_framework::native_user_handle::get_user_id(uid),
                native_framework::native_system_clock_client::elapsed_realtime())?;
        }
        if let Some(source) = work_source {
            native_framework::native_framework_stats_log_job_client::wakeup_alarm_occurred(
                &source.entries, &source.chains, tag, source_package, bucket);
        } else {
            native_framework::native_framework_stats_log_job_client::wakeup_alarm_occurred_non_chained(
                source_uid, None, tag, source_package, bucket);
        }
        Ok(())
    }

    /// Construct at the end of AMS construction using its existing ProcessList and UID owner.
    /// The caller must supply the process owner belonging to this same AMS runtime.
    pub fn new(runtime: &ActivityManagerRuntime, processes: &ActivityManagerProcessOwner,
        early_services: &super::owner::ActivityManagerEarlyServicesOwner,
        app_restriction: Arc<AppRestrictionController>,
        battery_stats: Arc<NativeBatteryStatsDeviceIdleOwner>) -> Arc<Self> {
        let service = Arc::new_cyclic(|self_reference| Self {
            self_reference: self_reference.clone(), main_handler: runtime.main_handler(),
            deterministic_uid_idle: std::sync::atomic::AtomicBool::new(false),
            uid_state: runtime.uid_state_authority(), constants: processes.constants(),
            services: early_services.services(), users: early_services.users(),
            app_errors: early_services.app_errors(),
            process_lock: runtime.process_lock(), boot_flags: runtime.boot_flags(),
            boot_lifecycle: Mutex::new(None),
            app_restriction, pending_intents: early_services.pending_intents(), battery_stats,
            task_manager: processes.task_manager_binding(),
            cur_resumed_app_lock: ReentrantMutex::new(()),
            cur_resumed_app: Mutex::new((None, -1)),
            processes: processes.processes(), kernel: processes.kernel(),
            oom_adjuster: processes.oom_adjuster(),
            app_profiler: runtime.app_profiler(),
            window_manager: runtime.window_manager_reference(),
            local_power_manager: runtime.local_power_manager_reference(),
            broadcasts: Mutex::new(None),
            activity_launch: Mutex::new(None),
            activity_usage: runtime.activity_usage_reference(),
            wakefulness: std::sync::atomic::AtomicI32::new(1),
            injector: runtime.injector(),
            permissions: runtime.permission_authority() });
        let source: Arc<dyn crate::native_activity_manager_runtime::oom_adjuster::OomAdjusterActivitySource> =
            service.clone();
        service.oom_adjuster.attach_activity_source(Arc::downgrade(&source));
        service
    }
    /// Retains the same queue passed to AMS Lifecycle, never constructs a replacement owner.
    /// This handoff must precede the first configuration or locale broadcast.
    pub fn attach_broadcasts(&self,
        broadcasts: crate::native_activity_manager_runtime::broadcast::BroadcastQueueAuthority,
    ) -> Result<(), String> {
        let mut slot = self.broadcasts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_some() { return Err("AMS LocalService BroadcastQueue already attached".into()); }
        *slot = Some(broadcasts);
        Ok(())
    }
    /// Pairs the already-published LocalService with its same AMS lifecycle before Home starts.
    pub fn attach_boot_lifecycle(&self,
        lifecycle: &Arc<super::boot_finalization::ActivityManagerBootLifecycle>,
    ) -> Result<(), String> {
        let mut slot = self.boot_lifecycle.lock()
            .map_err(|_| "AMS LocalService boot lifecycle slot poisoned".to_owned())?;
        if slot.is_some() { return Err("AMS LocalService boot lifecycle attached twice".into()); }
        *slot = Some(Arc::downgrade(lifecycle));
        Ok(())
    }
    /// Attaches the one already-created Package consumer to the same AMS LocalService. This
    /// must precede ATMS Home, but does not resolve an Activity or start a process eagerly.
    pub fn attach_activity_launch(&self,
        package: Arc<crate::native_package_service::activity_manager_consumer::ActivityManagerPackageConsumer>,
    ) -> Result<(), String> {
        let mut slot = self.activity_launch.lock()
            .map_err(|_| "AMS activity launch attachment poisoned".to_owned())?;
        if slot.is_some() { return Err("AMS activity launch attached twice".into()); }
        *slot = Some(Arc::new(ActivityManagerActivityLaunch::new(
            self.processes.clone(), package)));
        Ok(())
    }
    /// Original AMS.start publication position. The current host's preceding AppOps/ProcessStats
    /// start chain remains unfinished; merely constructing this object does not bypass it.
    pub fn publish(self: &Arc<Self>) -> Result<(), DuplicateService> {
        #[cfg(native_services_image)]
        let status = native_framework::native_local_services::add_typed_service(
            LOCAL_SERVICE_NAME, self.clone());
        #[cfg(not(native_services_image))]
        let status = unsafe { native_framework::native_local_services::add_service_owned(
            LOCAL_SERVICE_NAME, Arc::clone(self), (&TABLE as *const ActivityManagerInternalTable).cast(),
        ) };
        if status == 0 { Ok(()) } else { Err(DuplicateService) }
    }
    /// Publishes ActivityManagerLocal immediately after the ActivityManagerInternal service.
    pub fn publish_local_manager(self: &Arc<Self>) -> Result<(), DuplicateManager> {
        #[cfg(native_services_image)]
        {
            crate::native_local_manager_registry::add_typed_manager(
                "com.android.server.am.ActivityManagerLocal", self.clone())
        }
        #[cfg(not(native_services_image))]
        {
            let context = Arc::into_raw(self.clone()).cast_mut().cast();
            unsafe { native_activity_manager_local_client::publish(context, &LOCAL_TABLE, release_local) }
        }
    }

    /// Original AMS field writer. The public Binder transaction remains outside this Home batch.
    pub fn set_deterministic_uid_idle(&self, deterministic: bool) {
        self.deterministic_uid_idle.store(deterministic, std::sync::atomic::Ordering::SeqCst);
    }
}

impl crate::native_activity_manager_runtime::oom_adjuster::OomAdjusterActivitySource
    for ActivityManagerLocalService {
    fn always_finish_activities(&self) -> bool {
        self.processes.shared_state().always_finish_activities()
    }
    fn on_process_freezable_changed(&self,
        process: &crate::native_activity_manager_runtime::process::ProcessRecordReportReference)
        -> Result<(), CallbackFailure> {
        let broadcasts = self.broadcasts.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        // Original AMS gates on mEnableModernQueue; the selected product has its
        // one modern queue. An unattached owner is not a successful notification.
        broadcasts.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .on_process_freezable_changed(process)
    }
    fn get_usage_stats_service(&self) -> Option<crate::native_usage_stats_internal_client::UsageStatsInternal> {
        self.activity_usage.current_usage_stats_service()
    }
    fn is_network_restricted_for_uid(&self, uid: i32) -> bool {
        self.injector.is_network_restricted_for_uid(uid)
    }
    fn notify_application_network_block(&self, thread: &binder::SpIBinder, sequence: i64)
        -> binder::Result<()> {
        native_application_thread_client::set_network_block_sequence(thread, sequence)
    }
    fn on_uid_process_state_changed(&self, uid: i32, state: i32)
        -> Result<(), CallbackFailure> {
        self.task_manager.on_uid_process_state_changed(uid, state)
    }
    fn on_uid_change_enqueued(&self, uid: i32, state: i32, change: u32)
        -> Result<(), CallbackFailure> {
        use crate::native_activity_manager_runtime::uid_observer::{
            CHANGE_ACTIVE, CHANGE_IDLE, CHANGE_GONE, CHANGE_PROCSTATE,
        };
        let power = self.local_power_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(power) = power else { return Ok(()); };
        if change & CHANGE_ACTIVE != 0 { power.uid_active(uid as u32)?; }
        if change & CHANGE_IDLE != 0 { power.uid_idle(uid as u32)?; }
        if change & CHANGE_GONE != 0 { power.uid_gone(uid as u32)?; }
        else if change & CHANGE_PROCSTATE != 0 { power.update_uid_proc_state(uid as u32, state)?; }
        Ok(())
    }
    fn get_top_process_state(&self) -> Result<i32, CallbackFailure> {
        self.task_manager.top_process_state()
    }
    fn use_top_sched_group_for_top_process(&self) -> Result<bool, CallbackFailure> {
        self.task_manager.use_top_sched_group_for_top_process()
    }
    fn schedule_idle_uids(&self, delay_millis: i64, check_queued: bool) -> Result<(), CallbackFailure> {
        if check_queued && !self.deterministic_uid_idle.load(std::sync::atomic::Ordering::SeqCst)
            && self.main_handler.has_messages(58, None) { return Ok(()); }
        let source = self.self_reference.upgrade().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, "AMS MainHandler owner retired")))?;
        // The source is attached only to this escaping Handler view. Its same allocation
        // remains alive through Message recycling, without a resident strong owner cycle.
        let handler = unsafe {
            let raw = native_framework::native_handler_runtime_owner::handler_with_source_lease(
                self.main_handler.clone().into_owned_native_handle(),
                native_framework::native_application_abi::SourceLease::Rust(source.clone()));
            Handler::from_owned_native_handle(raw)
        };
        match handler.typed(Arc::new(IdleUidDispatcher)).send_delayed(source,
            delay_millis.max(0) as u64, MessageOptions { what: 58, ..MessageOptions::default() }) {
            // Original sendEmptyMessageDelayed ignores the false result after queue shutdown.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn foreground_service_uid_state_changed(&self,
        uid: &crate::native_activity_manager_runtime::uid_observer::UidRecordHandle)
        -> Result<(), CallbackFailure> {
        self.services.foreground_service_uid_state_changed(uid)
    }
    fn stop_uid_services_in_background(&self, uid: i32) -> Result<(), CallbackFailure> {
        self.services.stop_uid_services_in_background(uid, &self.uid_state)
    }
    fn stop_all_foreground_services(&self, uid: i32, package: &str)
        -> Result<(), CallbackFailure> {
        self.services.stop_all_foreground_services(uid, package)
    }
    fn get_top_app(&self)
        -> Result<Option<crate::native_activity_manager_runtime::process::ProcessTopAppReference>, CallbackFailure> {
        let top = self.task_manager.top_app()?;
        let (package, uid) = match &top {
            Some(top) => (Some(top.record().process_name().to_owned()),
                top.record().application_uid() as i32),
            None => (None, -1),
        };
        let _lock = self.cur_resumed_app_lock.lock();
        let (previous_package, previous_uid) = self.cur_resumed_app.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if uid != previous_uid || package != previous_package {
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            if let Some(previous) = previous_package {
                self.battery_stats.note_event(0x4000 | 3, Some(&previous), previous_uid)
                    .map_err(alarm_failure_into_callback)?;
            }
            *self.cur_resumed_app.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                (package, uid);
            // Original reads the committed fields again for START; a reentrant BSS call
            // must not run under the additional Rust storage mutex.
            let (current_package, current_uid) = self.cur_resumed_app.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(current) = current_package {
                self.battery_stats.note_event(0x8000 | 3, Some(&current), current_uid)
                    .map_err(alarm_failure_into_callback)?;
            }
        }
        Ok(top)
    }
}

fn incoming_user_uid(uid: i32) -> binder::Result<u32> {
    u32::try_from(uid).map_err(|_| incoming_user_status(ActivityManagerIncomingUserError::IllegalArgument(
        format!("invalid calling UID {uid}"))))
}

fn incoming_user_status(error: ActivityManagerIncomingUserError) -> binder::Status {
    let code = match &error {
        ActivityManagerIncomingUserError::Security(_) => binder::ExceptionCode::SECURITY,
        ActivityManagerIncomingUserError::IllegalArgument(_) => binder::ExceptionCode::ILLEGAL_ARGUMENT,
        ActivityManagerIncomingUserError::Unavailable(_) => binder::ExceptionCode::ILLEGAL_STATE,
    };
    binder::Status::new_exception_str(code, Some(&error.to_string()))
}

#[cfg(not(native_services_image))]
fn failure_handle(error: impl std::error::Error + Send + Sync + 'static) -> *mut c_void {
    CallbackFailure::new(error).into_owned_handle()
}
#[cfg(not(native_services_image))]
unsafe extern "C" fn can_start_foreground_service(context: *mut c_void, pid: i32, uid: u32,
    package: *const u8, length: usize, output: *mut bool) -> *mut c_void {
    let service = &*context.cast::<ActivityManagerLocalService>();
    let package = std::str::from_utf8(std::slice::from_raw_parts(package, length))
        .map_err(|error| error.to_string());
    match package.and_then(|package| service.services.can_start_foreground_service(pid, uid, package)
        .map_err(|error| error.to_string())) {
        Ok(value) => { *output = value; std::ptr::null_mut() }
        Err(error) => failure_handle(std::io::Error::new(std::io::ErrorKind::Other, error)),
    }
}
#[cfg(not(native_services_image))]
unsafe extern "C" fn can_allow_while_in_use_permission_in_fgs(context: *mut c_void, pid: i32,
    uid: u32, package: *const u8, length: usize, output: *mut bool) -> *mut c_void {
    let service = &*context.cast::<ActivityManagerLocalService>();
    let package = std::str::from_utf8(std::slice::from_raw_parts(package, length))
        .map_err(|error| error.to_string());
    match package.and_then(|package| service.services.can_allow_while_in_use_permission_in_fgs(pid, uid, package)
        .map_err(|error| error.to_string())) {
        Ok(value) => { *output = value; std::ptr::null_mut() }
        Err(error) => failure_handle(std::io::Error::new(std::io::ErrorKind::Other, error)),
    }
}
#[cfg(not(native_services_image))]
unsafe extern "C" fn temp_allow_while_in_use_permission_in_fgs(context: *mut c_void,
    uid: i32, duration_millis: i64) -> *mut c_void {
    (*context.cast::<ActivityManagerLocalService>()).uid_state
        .temp_allow_while_in_use_permission_in_fgs(uid, duration_millis);
    std::ptr::null_mut()
}
#[cfg(not(native_services_image))]
unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<ActivityManagerLocalService>()));
}

impl ActivityManagerLocalService {
    fn report_global_usage_event(&self, event: i32) -> Result<(), CallbackFailure> {
        let current_user = self.users.current_user_id_for_internal();
        self.get_usage_stats_service().ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .report_package_event("android", current_user, event)?;
        for profile in self.users.current_profile_ids().into_iter().rev() {
            if profile != current_user {
                self.get_usage_stats_service().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .report_package_event("android", profile, event)?;
            }
        }
        Ok(())
    }
}

#[cfg(not(native_services_image))]
static LOCAL_TABLE: ActivityManagerLocalTable = ActivityManagerLocalTable {
    can_start_foreground_service,
    can_allow_while_in_use_permission_in_fgs,
    temp_allow_while_in_use_permission_in_fgs,
};

impl ActivityManagerLocalService {
    fn enforce_filter_events(&self)->Result<(),CallbackFailure>{
        if self.permissions.check_permission(Some("android.permission.FILTER_EVENTS"),
            binder::ThreadState::get_calling_pid(),binder::ThreadState::get_calling_uid() as i32)
            .map_err(|message|CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,message)))? {
            Ok(())
        }else{Err(native_throwable_sdk::security_message(Some(
            &"Requires permission android.permission.FILTER_EVENTS".to_utf16_vec()))) }
    }
    fn input_dispatching_timed_out_record(&self,
        process:Option<crate::native_activity_manager_runtime::process::ProcessAnrReference>,
        metadata:native_framework::native_activity_manager_internal_client::InputDispatchingAnrMetadata,
        above_system:bool,timeout:Arc<native_framework::native_timeout_record::TimeoutRecord>)
        ->Result<bool,CallbackFailure>{
        native_framework::native_trace_client::trace_begin(1<<6,Some("inputDispatchingTimedOut()"));
        let result=(||{
            self.enforce_filter_events()?;
            if let Some(process)=process {
                timeout.latency().waiting_on_ams_lock_started();
                let intercepted=self.processes.with_activity_manager_monitor(||{
                    timeout.latency().waiting_on_ams_lock_ended();
                    if process.is_debugging(){return Ok(Some(false));}
                    if process.has_active_instrumentation(){
                        // The original nonnull ActiveInstrumentation's Bundle/result/finish
                        // consumer remains unpaired. Do not report an ANR or pretend finish.
                        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                            "Input ANR finishInstrumentationLocked keyDispatchingTimedOut branch is not paired")));
                    }
                    Ok::<_,CallbackFailure>(None)
                })?;
                if let Some(value)=intercepted{return Ok(value);}
                let parent=metadata.parent_process.map(super::process_owner::input_anr_parent_from_window).transpose()?;
                let application_info=metadata.application_info.map(|info|{
                    info.downcast::<native_framework::native_application_info_client::ApplicationInfo>()
                        .map(native_framework::native_application_info_client::ApplicationInfoReference::from_existing)
                        .map_err(|_|native_throwable_sdk::class_cast_message(None))
                }).transpose()?;
                let context=crate::native_activity_manager_runtime::app_errors::InputAnrContext{
                    activity:metadata.activity_short_component_name,application_info,
                    parent_activity:metadata.parent_short_component_name,parent_process:parent,
                    above_system,continuous:true};
                self.app_errors.app_not_responding_for_input(process,context,timeout)?;
            }
            Ok(true)
        })();
        native_framework::native_trace_client::trace_end(1<<6);
        result
    }
}

impl ActivityManagerLocalService {
    pub(crate) fn on_wakefulness_changed(&self, wakefulness: i32) -> Result<(), CallbackFailure> {
        self.processes.with_activity_manager_monitor(|| {
            let awake = wakefulness == 1;
            let was_awake = self.wakefulness.swap(wakefulness, std::sync::atomic::Ordering::Relaxed) == 1;
            if was_awake == awake { return Ok(()); }
            self.services.update_screen_state_locked(awake)?;
            self.report_global_usage_event(if awake { 15 } else { 16 })?;
            self.task_manager.on_screen_awake_changed(awake)?;
            self.oom_adjuster.on_wakefulness_changed(wakefulness);
            self.oom_adjuster.update_all_typed(9) // OOM_ADJ_REASON_UI_VISIBILITY
        })
    }

    pub(crate) fn broadcast_screen_state(&self, intent: native_framework::native_intent::Intent,
        options: native_framework::native_broadcast_options::Snapshot,
        complete: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>)
        -> Result<(), CallbackFailure> {
        use crate::native_activity_manager_runtime::broadcast::{BroadcastDelivery, BroadcastLocalResultReceiver,
            BroadcastPayload, BroadcastRequest, BroadcastResult};
        struct ScreenResult(Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>);
        impl BroadcastLocalResultReceiver for ScreenResult {
            fn perform_receive(&self, _: BroadcastDelivery) -> Result<(), CallbackFailure> { (self.0)() }
        }

        let queue = self.broadcasts.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let request = BroadcastRequest {
            intent, options: options.into(), payload: BroadcastPayload::default(), payload_filter: None,
            resolved_type: None, required_permissions: Vec::new(), excluded_permissions: Vec::new(),
            excluded_packages: Vec::new(), app_op: None, result_to: None, initial_result: BroadcastResult::default(),
            ordered: false, sticky: false, user_id: -1, timeout_exempt: false, share_identity: false,
            background_start_privileges: crate::native_activity_manager_runtime::background_start::BackgroundStartPrivileges::None,
        };
        queue.send_broadcast_from_system_server_with_callback(request, Arc::new(ScreenResult(complete)))
            .map_err(|error| native_framework::native_binder_death::failure::status_to_callback_failure(super::broadcast_status(error)))?;
        Ok(())
    }

    pub(crate) fn clean_up_removed_task_services(&self, user: i32,
        component: &native_framework::native_intent::ComponentName,
        base: &native_framework::native_intent::ParcelledIntent)
        -> Result<(), CallbackFailure> {
        self.services.clean_up_removed_task_services(user as u32, component, base)
            .map_err(crate::native_activity_manager_runtime::services::ActiveServicesError::into_callback_failure)
    }

    pub(crate) fn kill_processes_for_removed_task(&self, processes: &[&dyn std::any::Any])
        -> Result<(), CallbackFailure> {
        let processes = processes.iter().map(|process| super::process_owner::record_for_removed_task(*process))
            .collect::<Result<Vec<_>, _>>()?;
        self.processes.kill_processes_for_removed_task(&processes)
    }

    pub(crate) fn monitor(&self)->Result<(),CallbackFailure>{
        self.processes.with_activity_manager_monitor(||Ok(()))
    }

    pub(crate) fn input_dispatching_timed_out_pid(&self,pid:i32,above_system:bool,
        timeout:Arc<native_framework::native_timeout_record::TimeoutRecord>)->Result<i64,CallbackFailure>{
        self.enforce_filter_events()?;
        timeout.latency().waiting_on_pid_lock_started();
        let process=self.processes.input_anr_record(pid,||timeout.latency().waiting_on_pid_lock_ended())?;
        let timeout_millis=match process.as_ref(){Some(process)=>process.window().input_dispatching_timeout_millis()?,
            None=>crate::native_activity_task_manager::default_input_dispatching_timeout_millis()?};
        let metadata=native_framework::native_activity_manager_internal_client::InputDispatchingAnrMetadata{
            activity_short_component_name:None,application_info:None,parent_short_component_name:None,parent_process:None};
        if self.input_dispatching_timed_out_record(process,metadata,above_system,timeout)?{Ok(0)}else{Ok(timeout_millis)}
    }

    pub(crate) fn input_dispatching_timed_out_process(&self,process:Option<&dyn std::any::Any>,
        metadata:native_framework::native_activity_manager_internal_client::InputDispatchingAnrMetadata,above_system:bool,
        timeout:Arc<native_framework::native_timeout_record::TimeoutRecord>)->Result<bool,CallbackFailure>{
        let process=process.map(super::process_owner::input_anr_process_from_owner).transpose()?;
        self.input_dispatching_timed_out_record(process,metadata,above_system,timeout)
    }

    pub(crate) fn input_dispatching_resumed(&self,pid:i32)->Result<(),CallbackFailure>{
        if let Some(process)=self.processes.input_anr_record(pid,||{})?{
            self.app_errors.dismiss_anr_dialogs(&process)?;
        }
        Ok(())
    }

    pub(crate) fn register_network_policy_uid_observer(&self,
        observer: &binder::SpIBinder, which: i32, cutpoint: i32, calling_package: &str)
        -> binder::Result<()> {
        let observer = observer.clone().into_interface::<dyn IUidObserver>().map_err(binder::Status::from)?;
        let calling_uid = binder::ThreadState::get_calling_uid() as i32;
        let can_interact_across_users = self.permissions.check_permission(
            Some(INTERACT_ACROSS_USERS_FULL), -1, calling_uid)
            .map_err(|error| binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE, Some(&error)))?;
        // Store the same Binder before registration, even if RemoteCallbackList rejects it.
        self.uid_state.set_network_policy_uid_observer(observer.clone());
        self.uid_state.observers().register_binder(observer, UidObserverConfig {
            calling_uid, calling_package: Some(calling_package.to_owned()),
            which: which as u32, cutpoint, can_interact_across_users, uids: None,
        }).map_err(|error| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some(&error.to_string())))?;
        Ok(())
    }

    pub(crate) fn uid_process_state(&self, uid: i32) -> i32 {
        self.uid_state.uid_process_state_internal(uid)
    }

    pub(crate) fn boot_time_temp_allowlist_duration(&self) -> i64 {
        self.constants.boot_time_temp_allowlist_duration_millis()
    }

    pub(crate) fn instrumentation_source_uid(&self, uid: i32) -> i32 {
        self.uid_state.instrumentation_source_uid(uid).unwrap_or(-1)
    }

    pub(crate) fn notify_network_policy_rules_updated(&self, uid: i32, sequence: i64) {
        self.uid_state
            .notify_network_policy_rules_updated(uid, sequence);
    }

    pub(crate) fn on_uid_blocked_reasons_changed(&self, uid: i32, reasons: i32) {
        self.uid_state
            .on_uid_blocked_reasons_changed(uid, reasons);
    }

    pub(crate) fn is_booting(&self) -> bool {
        self.boot_flags.is_booting()
    }

    pub(crate) fn is_booted(&self) -> bool {
        self.boot_flags.is_booted()
    }

    pub(crate) fn set_booting(&self, value: bool) {
        self.boot_flags.set_booting(value);
    }

    pub(crate) fn set_booted(&self, value: bool) {
        self.boot_flags.set_booted(value);
    }

    pub(crate) fn finish_booting(&self) -> Result<(), CallbackFailure> {
        use super::boot_finalization::ActivityManagerBootLifecycleError as LifecycleError;

        let lifecycle = self.boot_lifecycle.lock()
            .map_err(|_| CallbackFailure::new(LifecycleError::OwnerAttachmentPoisoned))?
            .as_ref().and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| CallbackFailure::new(LifecycleError::NotAttached))?;
        // The attachment-slot guard has retired before the original callback.
        lifecycle.request_finish_booting().map(|_| ()).map_err(LifecycleError::into_callback_failure)
    }

    pub(crate) fn current_user_id(&self) -> i32 {
        self.users.current_user_id_for_internal()
    }

    pub(crate) fn is_user_running(&self, user_id: i32, flags: i32) -> binder::Result<bool> {
        self.users.is_user_running_with_flags(user_id, flags)
            .map_err(|cause| binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(&cause)))
    }

    pub(crate) fn current_user_is_demo(&self) -> Result<Option<bool>,CallbackFailure> {
        self.users.current_user_info_is_demo()
    }

    pub(crate) fn is_system_ready(&self) -> bool {
        self.boot_flags.is_system_ready()
    }

    pub(crate) fn is_app_start_mode_disabled(&self, uid: i32,
        package: &str) -> binder::Result<bool> {
        // AMS.isAppStartModeDisabled holds mProcLock throughout getAppStartModeLOSP, including
        // its lazy PackageManagerInternal query. Do not release it between the UID and PM reads.
        let _process = self.process_lock.lock();
        if self.uid_state.is_pending_top_uid(uid) { return Ok(false); }
        let state = self.uid_state.state(uid).map_err(|error| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_ARGUMENT, Some(&error.to_string())))?;
        match state {
            Some(record) if !record.idle => Ok(false),
            Some(record) => Ok(record.ephemeral),
            None => PackageManagerInternal::get().ok_or_else(|| binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("PackageManagerInternal is null")))?
                .is_package_ephemeral(uid / 100_000, package),
        }
    }

    pub(crate) fn handle_incoming_user(&self, pid: i32, uid: i32,
        requested: i32) -> binder::Result<i32> {
        let uid = incoming_user_uid(uid)?;
        self.users.handle_incoming_user_for_alarm(pid, uid, requested).map_err(incoming_user_status)
    }

    pub(crate) fn handle_incoming_user_for_activity_start(&self, pid: i32,
        uid: i32, requested: i32) -> binder::Result<i32> {
        let uid = incoming_user_uid(uid)?;
        self.users.handle_incoming_user_for_activity_start(pid, uid, requested, "startActivityAsUser")
            .map_err(incoming_user_status)
    }

    pub(crate) fn handle_incoming_user_non_full(&self, pid: i32, uid: i32,
        requested: i32, name: Option<&str>) -> Result<i32, CallbackFailure> {
        self.users.handle_incoming_user_for_activity_manager(pid, uid as u32, requested,
            false, false, name, None).map_err(|error| {
            use ActivityManagerIncomingUserError as Error;
            match error {
                Error::Security(message) => native_throwable_sdk::security_message(
                    Some(&message.to_utf16_vec())),
                Error::IllegalArgument(message) => native_throwable_sdk::illegal_argument_message(
                    Some(&message.to_utf16_vec())),
                // Existing authority/resource dependencies still expose an opaque
                // failure here. Do not claim it is a caught Exception and convert an
                // unavailable owner into ADD_INVALID_USER.
                Error::Unavailable(message) => CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported, message)),
            }
        })
    }

    pub(crate) fn handle_incoming_user_for_app_hibernation(&self, pid: i32,
        uid: i32, requested: i32, method: &str) -> binder::Result<i32> {
        let uid = incoming_user_uid(uid)?;
        self.users.handle_incoming_user_for_app_hibernation(pid, uid, requested, method)
            .map_err(incoming_user_status)
    }

    pub(crate) fn add_app_background_restriction_listener(&self,
        listener: Arc<dyn AppBackgroundRestrictionListener>) {
        self.app_restriction
            .add_app_background_restriction_listener(listener);
    }

    pub(crate) fn is_bg_auto_restricted_bucket_feature_flag_enabled(&self) -> bool {
        self.app_restriction
            .is_bg_auto_restricted_bucket_feature_flag_enabled()
    }

    fn note_alarm(&self, sender: Option<&binder::SpIBinder>,
        work_source: Option<&native_framework::native_power_manager_interface::WorkSource>,
        mut uid: i32, tag: Option<&str>, start: bool) -> Result<(), CallbackFailure> {
        let work_source = work_source.filter(|source| !source.is_empty());
        if uid <= 0 && work_source.is_none() {
            let Some(uid_from_record) = sender.and_then(|sender| self.pending_intents.alarm_creator_uid(sender))
                else { return Ok(()); };
            let caller_uid = binder::ThreadState::get_calling_uid() as i32;
            uid = if uid_from_record == caller_uid { 1000 } else { uid_from_record };
        }
        if start { self.battery_stats.note_alarm_start(tag, work_source, uid) }
        else { self.battery_stats.note_alarm_finish(tag, work_source, uid) }
            .map_err(alarm_failure_into_callback)
    }

    pub(crate) fn get_started_user_ids(&self) -> Vec<i32> {
        self.users.started_user_ids()
            .into_iter().map(|id| id as i32).collect()
    }

    pub(crate) fn is_uid_active(&self, uid: i32) -> bool {
        self.uid_state.is_uid_active_internal(uid)
    }

    pub(crate) fn restriction_level(&self, uid: i32) -> i32 {
        self.app_restriction.restriction_level(uid)
    }

    pub(crate) fn enforce_calling_permission(&self,
        permission: &str, function: &str) -> binder::Result<()> {
        let pid = binder::ThreadState::get_calling_pid();
        let uid = binder::ThreadState::get_calling_uid() as i32;
        if self.permissions.check_permission(Some(permission), pid, uid)
            .map_err(|cause| binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE, Some(&cause)))? {
            return Ok(());
        }
        let message = format!("Permission Denial: {function} from pid={pid}, uid={uid} requires {permission}");
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager", &message);
        let failure = native_throwable_sdk::security_message(Some(&message.to_utf16_vec()));
        Err(native_framework::native_binder_death::failure::callback_failure_with_status(
            failure, binder::Status::new_exception_str(binder::ExceptionCode::SECURITY, Some(&message))))
    }

    pub(crate) fn broadcast_close_system_dialogs(&self, reason: &str)
        -> Result<(), CallbackFailure> {
        let broadcasts = self.broadcasts.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        broadcasts.broadcast_close_system_dialogs(reason)
    }

    pub(crate) fn update_oom_levels_for_display(&self, _display_id: i32)
        -> binder::Result<()> {
        // API-34 ignores displayId and applies DEFAULT_DISPLAY through the retained WMS.
        self.processes.with_activity_manager_monitor(|| {
            let window = self.window_manager.lock().unwrap_or_else(|e| e.into_inner()).clone();
            match window {
                Some(query) => self.processes.apply_display_size(query.as_ref(), &self.kernel),
                None => Ok(()),
            }
        }).map_err(|cause| binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(&cause)))
    }

    pub(crate) fn broadcast_global_configuration_changed(&self,
        changes: i32, init_locale: bool) -> binder::Result<()> {
        let broadcasts = self.broadcasts.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(|| binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("AMS BroadcastQueue is null during configuration broadcast")))?;
        broadcasts.broadcast_global_configuration_changed(changes, init_locale,
            || self.constants.boot_time_temp_allowlist_duration_millis()).map_err(super::broadcast_status)
    }

    pub(crate) fn kill_all_background_processes_except(&self,
        min_target_sdk: i32, max_proc_state: i32) -> binder::Result<()> {
        // LocalService takes AMS before calling AMS's permission-checked method. Keep that
        // outer monitor while the method clears identity and reenters AMS then mProcLock.
        self.processes.with_activity_manager_monitor(|| -> binder::Result<()> {
            let permission = "android.permission.KILL_ALL_BACKGROUND_PROCESSES";
            let pid = binder::ThreadState::get_calling_pid();
            let uid = binder::ThreadState::get_calling_uid() as i32;
            if !self.permissions.check_permission(Some(permission), pid, uid)
                .map_err(|cause| binder::Status::new_exception_str(
                    binder::ExceptionCode::ILLEGAL_STATE, Some(&cause)))? {
                let message = format!("Permission Denial: killAllBackgroundProcessesExcept() from pid={pid}, uid={uid} requires {permission}");
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager", &message);
                return Err(binder::Status::new_exception_str(
                    binder::ExceptionCode::SECURITY, Some(&message)));
            }
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            self.processes.kill_all_background_processes_except(min_target_sdk, max_proc_state)
                .map_err(|cause| binder::Status::new_exception_str(
                    binder::ExceptionCode::ILLEGAL_STATE, Some(&cause)))
        })
    }

    pub(crate) fn is_app_bad(&self, name: Option<&str>, uid: i32) -> bool {
        // No null process-name keys are inserted by AppErrors. Empty names remain real keys.
        name.is_some_and(|name| self
            .app_errors.is_bad_process(name, uid as u32))
    }

    pub(crate) fn start_activity_process(&self,
        request: &ActivityProcessStart) -> Result<(), CallbackFailure> {
        let launch = self.activity_launch.lock().map_err(|_| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "AMS activity launch attachment poisoned")))?.clone().ok_or_else(||
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotFound,
                    "AMS activity launch Package consumer is not attached")))?;
        launch.start(request)
    }

    pub(crate) fn check_start_any_activity_permission(&self,
        pid: i32, uid: i32) -> Result<bool, CallbackFailure> {
        const START_ANY_ACTIVITY: &str = "android.permission.START_ANY_ACTIVITY";

        self.permissions.check_component_permission(Some(START_ANY_ACTIVITY), pid, uid, -1, true)
            .map_err(|message| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message)))
    }

    pub(crate) fn check_internal_system_window_permission(&self,
        pid: i32, uid: i32) -> Result<bool, CallbackFailure> {
        const INTERNAL_SYSTEM_WINDOW: &str = "android.permission.INTERNAL_SYSTEM_WINDOW";

        self.permissions.check_component_permission(Some(INTERNAL_SYSTEM_WINDOW), pid, uid, -1, true)
            .map_err(|message| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message)))
    }

    pub(crate) fn apply_foreground_service_notification(&self, notification: &NotificationLease,
        tag: Option<&str>, id: i32, package: &str, user_id: i32)
        -> Result<ServiceNotificationPolicy, CallbackFailure> {
        self.services.apply_foreground_service_notification(notification, tag, id, package, user_id)
            .map_err(|message| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message)))
    }

    pub(crate) fn should_confirm_credentials(&self, user_id: i32) -> Result<bool, CallbackFailure> {
        self.users.should_confirm_credentials(user_id).map_err(|message| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported, message)))
    }

    pub(crate) fn update_activity_usage_stats(&self,
        component: &native_framework::native_intent::ComponentName, user: i32, event: i32,
        app_token: &binder::SpIBinder,
        task_root: Option<&native_framework::native_intent::ComponentName>,
        activity_id: &native_framework::native_activity_manager_internal_client::ActivityUsageId)
        -> Result<(), CallbackFailure> {
        self.activity_usage.update(
            component, user, event, app_token, task_root, activity_id)
    }

    pub(crate) fn update_oom_adj(&self, reason: i32) -> Result<(), CallbackFailure> {
        // OomAdjuster takes the same AMS monitor followed by mProcLock; no WM lock remains here.
        self.oom_adjuster.update_all_typed(reason)
    }

    pub(crate) fn broadcast_intent(&self,
        intent: &native_framework::native_intent::Intent, permissions: &[String], user: i32,
        allow_list: Option<&[i32]>) -> binder::Result<()> {
        let queue = self.broadcasts.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(|| native_framework::native_binder_death::failure::callback_failure_with_status(
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "AMS's same BroadcastQueue is not attached")),
                binder::Status::from(binder::StatusCode::INVALID_OPERATION)))?;
        match queue.broadcast_intent_from_local_service(intent.clone(), permissions.to_vec(), user,
            allow_list.map(<[i32]>::to_vec)) {
            // LocalService returns this original integer result; BroadcastHelper ignores it.
            Ok(_) | Err(crate::native_activity_manager_runtime::broadcast::BroadcastError::UserStopped(_)) => Ok(()),
            Err(error) => Err(super::broadcast_status(error)),
        }
    }

    pub(crate) fn set_has_overlay_ui(&self, pid: i32, shown: bool)
        -> Result<(), CallbackFailure> {
        self.processes.set_has_overlay_ui(pid, shown, &self.oom_adjuster)
    }

    pub(crate) fn trim_applications(&self) -> Result<(), CallbackFailure> {
        // Java LocalService supplies forceFullOomAdj=true and ACTIVITY reason=1.
        // ProcessList and this OomAdjuster share the one AMS state/monitor.
        self.processes.trim_applications(true, 1, &self.oom_adjuster)
    }

    pub(crate) fn get_current_profile_ids(&self) -> Vec<i32> {
        self.users.current_profile_ids()
    }

    pub(crate) fn update_cpu_stats(&self) {
        self.app_profiler.update_cpu_stats();
    }

    pub(crate) fn add_pending_top_uid(&self, uid: i32, pid: i32,
        thread: Option<&binder::SpIBinder>) -> Result<(), CallbackFailure> {
        let is_new = self.uid_state.add_pending_top(uid, pid).map_err(CallbackFailure::new)?;
        if is_new { self.oom_adjuster.unfreeze_process_for_pending_top(pid, 1)?; }
        if is_new {
            if let Some(observer) = self.uid_state.network_policy_uid_observer() {
                let result = (|| -> binder::Result<()> {
                    let sequence = self.processes.next_process_state_sequence();
                    observer.onUidStateChanged(uid, 2, sequence, 63)?;
                    if let Some(thread) = thread {
                        let blocked = self.uid_state.uid_network_blocked_reasons(uid);
                        if blocked != 0 && crate::native_network_policy_device_idle::
                            update_blocked_reasons_with_proc_state(blocked, 2) == 0 {
                            native_application_thread_client::set_network_block_sequence(thread, sequence)?;
                        }
                    }
                    Ok(())
                })();
                if let Err(status) = result {
                    let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
                    let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
                    if !remote { return Err(failure); }
                    let readout = native_framework::native_throwable_sdk::borrowed_readout(&failure)
                        .ok_or_else(|| failure.clone())?;
                    unsafe { native_framework::native_log_output::write_exception_utf16(
                        native_framework::native_log_output::SYSTEM, 3,
                        &"ActivityManager".to_utf16_vec(),
                        &"Error calling setNetworkBlockSeq".to_utf16_vec(),
                        readout) }
                        .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn disconnect_activity_from_services(&self, holder: &dyn
        native_framework::native_activity_manager_internal_client::ActivityServiceConnectionsHolder)
        -> Result<(), CallbackFailure> {
        self.services.disconnect_activity_from_services(holder, &self.process_lock)
    }

    pub(crate) fn update_foreground_time_if_on_battery(&self, package: &str,
        uid: i32, cpu_time_diff: i64) -> Result<(), CallbackFailure> {
        // Original AMS LocalService adds no AMS monitor, identity clearing or synchronous
        // on-battery test before BatteryStatsService's own producer/Handler boundary.
        self.battery_stats
            .update_foreground_time_if_on_battery(package, uid, cpu_time_diff)
    }

    pub(crate) fn update_battery_stats(&self,
        activity: &native_framework::native_intent::ComponentName, uid: i32, user_id: i32,
        resumed: bool) -> Result<(), CallbackFailure> {
        self.battery_stats.update_battery_stats_on_activity_usage(
            activity.package_name(), activity.short_class_name(), uid, user_id, resumed)
    }

    pub(crate) fn report_cur_keyguard_usage_event(&self, showing: bool)
        -> Result<(), CallbackFailure> {
        self.report_global_usage_event(if showing { 17 } else { 18 })
    }

    pub(crate) fn check_device_power_permission(&self, pid: i32, uid: i32)
        -> Result<bool, CallbackFailure> {
        self.permissions.check_component_permission(Some("android.permission.DEVICE_POWER"),
            pid, uid, -1, true).map_err(|message| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, message)))
    }

    /// Records the start on the original pending-intent and BatteryStats owners.
    #[cfg(native_services_image)]
    pub(crate) fn note_alarm_start(&self,
        operation: Option<&native_framework::native_pending_intent_client::NativePendingIntent>,
        work_source: Option<&native_framework::native_power_manager_interface::WorkSource>,
        source_uid: i32, tag: Option<&str>) -> Result<(), CallbackFailure> {
        let sender = operation.map(native_framework::native_pending_intent_client::NativePendingIntent::as_binder);
        self.note_alarm(sender.as_ref(), work_source, source_uid, tag, true)
    }

    /// Records completion without changing the caller's original identity.
    #[cfg(native_services_image)]
    pub(crate) fn note_alarm_finish(&self,
        operation: Option<&native_framework::native_pending_intent_client::NativePendingIntent>,
        work_source: Option<&native_framework::native_power_manager_interface::WorkSource>,
        source_uid: i32, tag: Option<&str>) -> Result<(), CallbackFailure> {
        let sender = operation.map(native_framework::native_pending_intent_client::NativePendingIntent::as_binder);
        self.note_alarm(sender.as_ref(), work_source, source_uid, tag, false)
    }
}

// The separate reference provider uses a registry table over the same owner methods.
#[cfg(not(native_services_image))]
unsafe fn borrowed_service<'a>(context: *mut c_void) -> &'a ActivityManagerLocalService {
    &*context.cast::<ActivityManagerLocalService>()
}

#[cfg(not(native_services_image))]
static TABLE: ActivityManagerInternalTable = ActivityManagerInternalTable {
    on_wakefulness_changed: |context, wakefulness| {
        unsafe { borrowed_service(context) }.on_wakefulness_changed(wakefulness)
    },
    broadcast_screen_state: |context, intent, options, complete| {
        unsafe { borrowed_service(context) }.broadcast_screen_state(intent, options, complete)
    },
    clean_up_removed_task_services: |context, user, component, base| {
        unsafe { borrowed_service(context) }.clean_up_removed_task_services(user, component, base)
    },
    kill_processes_for_removed_task: |context, processes| {
        unsafe { borrowed_service(context) }.kill_processes_for_removed_task(processes)
    },
    monitor: |context| unsafe { borrowed_service(context) }.monitor(),
    input_dispatching_timed_out_pid: |context, pid, above_system, timeout| {
        unsafe { borrowed_service(context) }.input_dispatching_timed_out_pid(pid, above_system, timeout)
    },
    input_dispatching_timed_out_process: |context, process, metadata, above_system, timeout| {
        unsafe { borrowed_service(context) }.input_dispatching_timed_out_process(process, metadata, above_system, timeout)
    },
    input_dispatching_resumed: |context, pid| unsafe { borrowed_service(context) }.input_dispatching_resumed(pid),
    app_not_responding: |context, process_name, uid, timeout| {
        unsafe { borrowed_service(context) }.app_not_responding(process_name, uid, timeout)
    },
    register_network_policy_uid_observer: |context, observer, which, cutpoint, calling_package| {
        unsafe { borrowed_service(context) }.register_network_policy_uid_observer(observer, which, cutpoint, calling_package)
    },
    uid_process_state: |context, uid| unsafe { borrowed_service(context) }.uid_process_state(uid),
    boot_time_temp_allowlist_duration: |context| {
        unsafe { borrowed_service(context) }.boot_time_temp_allowlist_duration()
    },
    instrumentation_source_uid: |context, uid| unsafe { borrowed_service(context) }.instrumentation_source_uid(uid),
    notify_network_policy_rules_updated: |context, uid, sequence| {
        unsafe { borrowed_service(context) }.notify_network_policy_rules_updated(uid, sequence)
    },
    on_uid_blocked_reasons_changed: |context, uid, reasons| {
        unsafe { borrowed_service(context) }.on_uid_blocked_reasons_changed(uid, reasons)
    },
    is_booting: |context| unsafe { borrowed_service(context) }.is_booting(),
    is_booted: |context| unsafe { borrowed_service(context) }.is_booted(),
    set_booting: |context, value| unsafe { borrowed_service(context) }.set_booting(value),
    set_booted: |context, value| unsafe { borrowed_service(context) }.set_booted(value),
    finish_booting: |context| unsafe { borrowed_service(context) }.finish_booting(),
    current_user_id: |context| unsafe { borrowed_service(context) }.current_user_id(),
    is_user_running: |context, user_id, flags| unsafe { borrowed_service(context) }.is_user_running(user_id, flags),
    get_current_user_is_demo: |context| unsafe { borrowed_service(context) }.current_user_is_demo(),
    is_system_ready: |context| unsafe { borrowed_service(context) }.is_system_ready(),
    is_app_start_mode_disabled: |context, uid, package| {
        unsafe { borrowed_service(context) }.is_app_start_mode_disabled(uid, package)
    },
    handle_incoming_user: |context, pid, uid, requested| {
        unsafe { borrowed_service(context) }.handle_incoming_user(pid, uid, requested)
    },
    handle_incoming_user_for_activity_start: |context, pid, uid, requested| {
        unsafe { borrowed_service(context) }.handle_incoming_user_for_activity_start(pid, uid, requested)
    },
    handle_incoming_user_non_full: |context, pid, uid, requested, name| {
        unsafe { borrowed_service(context) }.handle_incoming_user_non_full(pid, uid, requested, name)
    },
    handle_incoming_user_for_app_hibernation: |context, pid, uid, requested, method| {
        unsafe { borrowed_service(context) }.handle_incoming_user_for_app_hibernation(pid, uid, requested, method)
    },
    add_app_background_restriction_listener: |context, listener| {
        unsafe { borrowed_service(context) }.add_app_background_restriction_listener(listener)
    },
    is_bg_auto_restricted_bucket_feature_flag_enabled: |context| {
        unsafe { borrowed_service(context) }.is_bg_auto_restricted_bucket_feature_flag_enabled()
    },
    note_alarm: |context, sender, work_source, uid, tag, start| {
        unsafe { borrowed_service(context) }.note_alarm(sender, work_source, uid, tag, start)
    },
    get_started_user_ids: |context| unsafe { borrowed_service(context) }.get_started_user_ids(),
    is_uid_active: |context, uid| unsafe { borrowed_service(context) }.is_uid_active(uid),
    restriction_level: |context, uid| unsafe { borrowed_service(context) }.restriction_level(uid),
    enforce_calling_permission: |context, permission, function| {
        unsafe { borrowed_service(context) }.enforce_calling_permission(permission, function)
    },
    broadcast_close_system_dialogs: |context, reason| {
        unsafe { borrowed_service(context) }.broadcast_close_system_dialogs(reason)
    },
    update_oom_levels_for_display: |context, _display_id| {
        unsafe { borrowed_service(context) }.update_oom_levels_for_display(_display_id)
    },
    broadcast_global_configuration_changed: |context, changes, init_locale| {
        unsafe { borrowed_service(context) }.broadcast_global_configuration_changed(changes, init_locale)
    },
    kill_all_background_processes_except: |context, min_target_sdk, max_proc_state| {
        unsafe { borrowed_service(context) }.kill_all_background_processes_except(min_target_sdk, max_proc_state)
    },
    is_app_bad: |context, name, uid| unsafe { borrowed_service(context) }.is_app_bad(name, uid),
    start_activity_process: |context, request| unsafe { borrowed_service(context) }.start_activity_process(request),
    check_start_any_activity_permission: |context, pid, uid| {
        unsafe { borrowed_service(context) }.check_start_any_activity_permission(pid, uid)
    },
    check_internal_system_window_permission: |context, pid, uid| {
        unsafe { borrowed_service(context) }.check_internal_system_window_permission(pid, uid)
    },
    apply_foreground_service_notification: |context, notification, tag, id, package, user_id| {
        unsafe { borrowed_service(context) }.apply_foreground_service_notification(notification, tag, id, package, user_id)
    },
    should_confirm_credentials: |context, user_id| {
        unsafe { borrowed_service(context) }.should_confirm_credentials(user_id)
    },
    update_activity_usage_stats: |context, component, user, event, app_token, task_root, activity_id| {
        unsafe { borrowed_service(context) }.update_activity_usage_stats(component, user, event, app_token, task_root, activity_id)
    },
    update_oom_adj: |context, reason| unsafe { borrowed_service(context) }.update_oom_adj(reason),
    broadcast_intent: |context, intent, permissions, user, allow_list| {
        unsafe { borrowed_service(context) }.broadcast_intent(intent, permissions, user, allow_list)
    },
    set_has_overlay_ui: |context, pid, shown| unsafe { borrowed_service(context) }.set_has_overlay_ui(pid, shown),
    trim_applications: |context| unsafe { borrowed_service(context) }.trim_applications(),
    get_current_profile_ids: |context| unsafe { borrowed_service(context) }.get_current_profile_ids(),
    update_cpu_stats: |context| unsafe { borrowed_service(context) }.update_cpu_stats(),
    add_pending_top_uid: |context, uid, pid, thread| {
        unsafe { borrowed_service(context) }.add_pending_top_uid(uid, pid, thread)
    },
    disconnect_activity_from_services: |context, holder| {
        unsafe { borrowed_service(context) }.disconnect_activity_from_services(holder)
    },
    update_foreground_time_if_on_battery: |context, package, uid, cpu_time_diff| {
        unsafe { borrowed_service(context) }.update_foreground_time_if_on_battery(package, uid, cpu_time_diff)
    },
    update_battery_stats: |context, activity, uid, user_id, resumed| {
        unsafe { borrowed_service(context) }.update_battery_stats(activity, uid, user_id, resumed)
    },
    report_cur_keyguard_usage_event: |context, showing| {
        unsafe { borrowed_service(context) }.report_cur_keyguard_usage_event(showing)
    },
    check_device_power_permission: |context, pid, uid| {
        unsafe { borrowed_service(context) }.check_device_power_permission(pid, uid)
    },
};
