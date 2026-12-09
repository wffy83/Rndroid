// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! JobSchedulerService's bounded boot and persisted-query authority.
//!
//! This owner does not publish `jobscheduler` or claim phase-600 readiness until the original
//! Binder stub, controllers, and JobServiceContext are attached. SyncManager's MSG9 must not
//! observe an empty JobSet merely because the IoThread disk load is still pending.

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(target_os = "android")]
use native_framework::native_activity_manager_framework_client;
#[cfg(target_os = "android")]
use native_framework::native_content_settings_client;
#[cfg(target_os = "android")]
use native_framework::native_framework_stats_log_job_client;
#[cfg(target_os = "android")]
use native_framework::native_intent;
#[cfg(target_os = "android")]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;
#[cfg(target_os = "android")]
use native_framework::native_power_manager_interface;

use crate::native_job_store::{background_jobs::BackgroundJobsController,
    battery::{BatteryController, BatteryEvent, BatteryStateTracker}, binder_service,
    cloud_media::{JobCloudProviderListener, MediaDispatcher, MediaMessage},
    constants::JobConstants,
    concurrency_manager::JobConcurrencyManager,
    constants_observer::JobConstantsObserver,
    state_controller::StateController,
    device_idle_jobs::{DeviceIdleJobsController, DeviceIdleLeases},
    flexibility::FlexibilityController, prefetch::PrefetchController,
    component_controller::ComponentController,
    content_observer_controller::ContentObserverController,
    idle_controller::IdleController, quota_controller::QuotaController,
    storage_controller::StorageController, tare_controller::TareController,
    time_controller::TimeController,
    job_package_tracker::JobPackageTracker,
    pending_job_queue::PendingJobQueue,
    quota_policy::JobQuotaPolicy, standby::StandbyTracker,
    JobKey, JobStore, PersistStats, StoreError, StoredJob,
    store::RescheduleSpec};
use crate::native_appscheduling_thread::AppSchedulingModuleThread;
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    ContextBindError, ContextReceiverError, ContextUnbindError,
    NativeApplicationContext, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeContextPowerManager, NativeRegisteredReceiver,
    NativeSystemActivityThread, ReceiverCallbackError, ReceiverRegistrationSpec};
use native_activity_manager_framework_client::{RawUidObserver,
    RawUidObserverCallbacks, RawUidObserverRegistrationError};
use crate::native_count_quota_tracker::{CountQuotaTracker, QuotaBootState};
use native_content_settings_client::NativeSettingsIntClient;
use crate::native_device_idle::{DeviceIdleInternal, PublishedAppIdArray};
use native_device_config_read::{NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework_stats_log_job_client::device_wide_job_constraint_changed;
use native_handler_runtime::{CallbackFailure, Handler, HandlerError};
use crate::native_storage_process::cloud_media_provider::CloudMediaProviderState;
use native_framework::native_ui_mode_manager_interface::UiModeManagerError;
use crate::native_io_thread::IoThread;
use native_monitor_client::Monitor;
use native_framework::native_job_info::JobInfo;
use native_intent::IntentFilter;
use native_framework::native_power_manager_client::OnThermalStatusChangedListener;
use native_power_manager_interface::WorkSource;
use native_framework::native_package_client::NativePackageClient;
use crate::native_user_manager_internal::UserManagerInternal;
use native_handler_runtime::{MessageOptions, TypedEventDispatcher, TypedHandler};
use std::{collections::{BTreeMap, BTreeSet}, fmt, path::PathBuf,
    sync::{atomic::{AtomicBool, AtomicI32, Ordering}, Arc, Condvar, Mutex, Weak},
    time::{SystemTime, UNIX_EPOCH}};

#[path = "admission.rs"]
mod admission;

const INTERNAL_NAME: &str = "com.android.server.job.JobSchedulerInternal";

/// The local interface retains the original published scheduler.
pub(crate) struct JobSchedulerInternal(Arc<JobSchedulerService>);

impl JobSchedulerInternal {
    pub(crate) fn get() -> Option<Self> {
        native_framework::native_local_services::get_typed_service(INTERNAL_NAME)
            .map(|owner| Self(owner.downcast::<JobSchedulerService>()
                .expect("JobSchedulerInternal registered by JobSchedulerService")))
    }

    pub(crate) fn is_notification_associated_with_any_user_initiated_jobs(
        &self, id: i32, user: i32, package: &str,
    ) -> bool {
        self.0._concurrency_manager.notification_coordinator.notification_associated(id, user, package)
    }

    pub(crate) fn is_notification_channel_associated_with_any_user_initiated_jobs(
        &self, channel: Option<&str>, user: i32, package: &str,
    ) -> bool {
        if channel.is_none() {
            return false;
        }
        self.0._concurrency_manager.notification_coordinator.channel_associated(channel, user, package)
    }

    pub(crate) fn system_scheduled_own_jobs(&self, namespace: Option<&str>)
        -> Result<Vec<JobInfo>, CallbackFailure> {
        self.0.system_scheduled_own_jobs(namespace).map_err(ServiceError::into_callback_failure)
    }

    pub(crate) fn persist_stats(&self) -> Result<String, CallbackFailure> {
        self.0.persist_stats().map(|stats| stats.to_string()).map_err(ServiceError::into_callback_failure)
    }
}

fn standby_bucket_for_package(
    usage: Option<&crate::native_usage_stats_internal_client::UsageStatsInternal>,
    package: &str, user: i32, elapsed: i64) -> Result<i32, StoreError> {
    let bucket = match usage {
        Some(usage) => usage.get_app_standby_bucket(package, user, elapsed)
            .map_err(StoreError::Dependency)?,
        None => 0,
    };
    Ok(if bucket == 50 { 4 } else if bucket > 40 { 5 }
        else if bucket > 30 { 3 } else if bucket > 20 { 2 }
        else if bucket > 10 { 1 } else if bucket > 5 { 0 } else { 6 })
}

/// Narrow PackageManager lookup made from JobStatus construction on IoThread.
/// The concrete Package owner retains UID authority and original user visibility.
pub trait JobPackageUidSource: Send + Sync {
    /// Returns -1 for a missing source package, triggering JobStatus's calling-UID fallback.
    fn package_uid(&self, package: &str, user: i32) -> Result<i32, StoreError>;
}

/// Caller-visible ServiceInfo fields used by JobSchedulerStub before clearing Binder identity.
pub struct JobServiceInfoForCaller {
    /// The UID of ServiceInfo.applicationInfo, including its user ID.
    pub uid: i32,
    /// The service's declared android:permission, or none when absent.
    pub permission: Option<String>,
}

/// Narrow Context/Package/Compat checks made under the original Binder caller identity.
/// Implementations must not silently substitute a system-UID package enumeration.
pub trait JobSchedulerCallerSource: Send + Sync {
    /// Applies explicit ComponentResolver, both direct-boot flags, and caller visibility.
    fn job_service_info_for_caller(&self, package: &str, class: &str, calling_uid: u32)
        -> Result<Option<JobServiceInfoForCaller>, CallbackFailure>;
    /// Mirrors Context.checkCallingOrSelfPermission for UPDATE_DEVICE_STATS.
    fn check_calling_or_self_permission(&self, permission: &str, uid: u32, pid: i32)
        -> Result<bool, CallbackFailure>;
    /// Mirrors Context.checkPermission for the supplied Binder PID and UID.
    fn check_permission(&self, permission: &str, uid: u32, pid: i32)
        -> Result<bool, CallbackFailure>;
    /// Mirrors the original per-UID CompatChanges.isChangeEnabled lookup.
    fn compat_change_enabled(&self, change_id: i64, uid: u32) -> Result<bool, CallbackFailure>;
}

/// Two distinct original Package/permission call sites supplied by the Host's same producer:
/// IoThread JobStatus source resolution and Binder caller-identity service validation.
pub struct JobSchedulerSourceInputs {
    /// PackageManager lookup used while inflating and rescheduling JobStatus.
    pub packages: Arc<dyn JobPackageUidSource>,
    /// Caller-identity Package/permission checks used by the Binder scheduler stub.
    pub caller: Arc<dyn JobSchedulerCallerSource>,
}

/// Original service phase and prerequisite failures, not a boolean readiness substitute.
#[derive(Debug)]
pub enum ServiceError {
    /// The same original Throwable or an unclassified Native boundary; never stringify it.
    Original(CallbackFailure),
    /// IoThread or its Handler rejected the original asynchronous disk-read runnable.
    Dispatch(String),
    /// A persisted file failed or held a schema this generation cannot safely restore.
    Store(String),
    /// The original shared CountQuotaTracker constructor or category setup failed.
    Quota(String),
    /// QuotaController Context AlarmManager or PowerAllowlist local Binder failed.
    QuotaBinder(binder::Status),
    /// JobConcurrencyManager's Context PowerManager or ActivityManager Binder call failed.
    ConcurrencyBinder(binder::Status),
    /// JobServiceContext's Context bind failed outside its caught SecurityException branch.
    JobBind(ContextBindError),
    /// JobServiceContext forgot its Context binding or AMS rejected the unbind.
    JobUnbind(ContextUnbindError),
    /// JobServiceContext's WakeLock or JobService one-way Binder call failed.
    JobBinder(binder::Status),
    /// Context/AMS registration failed with its original captured exception category.
    Receiver(ContextReceiverError),
    /// A DeviceIdleInternal lookup or Context PowerManager query failed.
    DeviceIdle(binder::Status),
    /// This Context's PackageManager or feature query failed.
    Package(binder::Status),
    /// PrefetchController's Context-cached AppWidgetManager construction failed at phase 500.
    AppWidget(binder::Status),
    /// Shared DeviceConfig's original JobScheduler ConstantsObserver read/registration failed.
    Constants(binder::Status),
    /// The original Settings.Global read preceding each derived WorkSource failed.
    Settings(CallbackFailure),
    /// ConnectivityController's Context, CM LISTEN, NPMS listener or Handler failed.
    Connectivity(CallbackFailure),
    /// EconomyManagerInternal's retained TARE listener registration failed.
    Tare(CallbackFailure),
    /// The original PrefetchController Handler, AlarmQueue, or listener setup failed.
    Prefetch(String),
    /// The original FlexibilityController Handler or AlarmQueue setup failed.
    Flexibility(String),
    /// Device/Car idleness Context, Resources or cached manager construction failed.
    Idle(CallbackFailure),
    /// The DeviceIdlenessTracker AlarmManager or PowerManager Binder call failed.
    IdleBinder(binder::Status),
    /// TimeController's lazy AlarmManager set/cancel failed.
    TimeBinder(binder::Status),
    /// Original UiModeManager projection listener registration failed.
    UiMode(UiModeManagerError),
    /// The original controller/Context/Binder dependency is not yet implemented.
    Incomplete(&'static str),
    /// A later phase was attempted before its original prerequisite.
    Order(&'static str),
    /// Original LocalServices or Binder service name was already published.
    Publication(String),
    /// The original LocalService, Binder, or caller-selected Package owner failed.
    Dependency(String),
    /// Storage's retained listener registration or replay callback failed at its original edge.
    CloudProvider(CallbackFailure),
    /// AppStateTracker's original LocalService query failed during constraint evaluation.
    AppState(CallbackFailure),
    /// The phase-500 PowerManager thermal listener failed its original registration.
    ThermalListener(native_framework::native_power_manager_client::ThermalListenerError),
    /// The Context PowerManager or UserManagerInternal phase query failed.
    PhaseBinder(binder::Status),
}
impl fmt::Display for ServiceError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Original(error) => error.fmt(out),
            Self::Dispatch(error) => write!(out, "JobStore IoThread dispatch: {error}"),
            Self::Store(error) => write!(out, "JobStore load: {error}"),
            Self::Quota(error) => write!(out, "CountQuotaTracker setup: {error}"),
            Self::QuotaBinder(error) => write!(out, "QuotaController Binder: {error:?}"),
            Self::ConcurrencyBinder(error) => write!(out, "JobConcurrencyManager Binder: {error:?}"),
            Self::JobBind(error) => write!(out, "JobServiceContext bind: {error}"),
            Self::JobUnbind(error) => write!(out, "JobServiceContext unbind: {error}"),
            Self::JobBinder(error) => write!(out, "JobServiceContext Binder: {error:?}"),
            Self::Receiver(error) => write!(out, "Job Context receiver: {error}"),
            Self::DeviceIdle(error) => write!(out, "DeviceIdleJobsController: {error:?}"),
            Self::Package(error) => write!(out, "Job Context PackageManager: {error:?}"),
            Self::AppWidget(error) => write!(out, "PrefetchController AppWidgetManager: {error:?}"),
            Self::Constants(error) => write!(out, "Job ConstantsObserver DeviceConfig: {error:?}"),
            Self::Settings(error) => write!(out, "Job WorkSource Settings.Global: {error}"),
            Self::Connectivity(error) => write!(out, "ConnectivityController: {error}"),
            Self::Tare(error) => write!(out, "Job ConstantsObserver TARE: {error}"),
            Self::Prefetch(error) => write!(out, "PrefetchController setup: {error}"),
            Self::Flexibility(error) => write!(out, "FlexibilityController setup: {error}"),
            Self::Idle(error) => write!(out, "IdleController setup: {error}"),
            Self::IdleBinder(error) => write!(out, "IdleController Binder: {error:?}"),
            Self::TimeBinder(error) => write!(out, "TimeController AlarmManager: {error:?}"),
            Self::UiMode(error) => write!(out, "IdleController UiModeManager: {error}"),
            Self::Incomplete(owner) => write!(out, "JobScheduler owner incomplete: {owner}"),
            Self::Order(phase) => write!(out, "JobScheduler phase prerequisite: {phase}"),
            Self::Publication(error) => write!(out, "JobScheduler publication: {error}"),
            Self::Dependency(error) => write!(out, "JobScheduler dependency: {error}"),
            Self::CloudProvider(error) => write!(out, "JobScheduler cloud provider: {error}"),
            Self::AppState(error) => write!(out, "JobScheduler AppStateTracker: {error}"),
            Self::ThermalListener(error) => write!(out, "JobScheduler thermal listener: {error:?}"),
            Self::PhaseBinder(error) => write!(out, "JobScheduler boot phase Binder: {error:?}"),
        }
    }
}
impl std::error::Error for ServiceError {}
impl ServiceError {
    /// Transfers the producer's original failure to SystemServiceManager's start/phase
    /// boundary. In particular, a local Binder Status may still own a Throwable lease;
    /// formatting this enum first would erase its class and stack.
    pub fn into_callback_failure(self) -> CallbackFailure {
        use native_framework::native_binder_death::failure::status_to_callback_failure;
        match self {
            Self::Original(error)
            | Self::Settings(error)
            | Self::Connectivity(error)
            | Self::Tare(error)
            | Self::Idle(error)
            | Self::CloudProvider(error)
            | Self::AppState(error) => error,
            Self::QuotaBinder(status)
            | Self::ConcurrencyBinder(status)
            | Self::JobBinder(status)
            | Self::DeviceIdle(status)
            | Self::Package(status)
            | Self::AppWidget(status)
            | Self::Constants(status)
            | Self::IdleBinder(status)
            | Self::TimeBinder(status)
            | Self::PhaseBinder(status) => status_to_callback_failure(status),
            Self::JobBind(error) => error.into_callback_failure(),
            Self::JobUnbind(error) => error.into_callback_failure(),
            Self::Receiver(error) => error.into_callback_failure(),
            Self::UiMode(UiModeManagerError::Binder(status)) => {
                status_to_callback_failure(status)
            }
            Self::ThermalListener(native_framework::native_power_manager_client::ThermalListenerError::Binder(
                status,
            )) => status_to_callback_failure(status),
            other => CallbackFailure::new(other),
        }
    }
}

enum Load {
    Loading,
    Loaded(JobStore),
    Failed(StoreError),
}
struct State {
    store: Load,
    battery_charging: bool,
    battery_not_low: bool,
    battery_sequence: i32,
    power_connected: bool,
    last_reported_stable_power: Option<bool>,
    last_reported_battery_not_low: Option<bool>,
    device_idle_leases: Option<DeviceIdleLeases>,
    device_idle_mode: bool,
    phase_480_complete: bool,
    phase_500_complete: bool,
    ready_to_rock: bool,
    _phase_600_complete: bool,
    use_tare_policy: bool,
    pending_write_uids: BTreeSet<i32>,
    cloud_media_provider_packages: BTreeMap<i32, Option<String>>,
    media_changed_jobs: BTreeMap<usize, StoredJob>,
    uid_proc_states: BTreeMap<i32, i32>,
    uid_bias_overrides: BTreeMap<i32, i32>,
    started_users: Vec<i32>,
    backing_up_uids: BTreeSet<i32>,
    pending_reason_cache: BTreeMap<JobKey, i32>,
    // JobSchedulerService.mUidToPackageCache, not ApplicationPackageManager's UID cache.
    uid_to_package_cache: BTreeMap<i32, Vec<String>>,
    reported_active: bool,
    #[allow(dead_code)] // Original dumpsys/history reader is outside the admitted boot path.
    last_completed_jobs: Vec<Option<StoredJob>>,
    #[allow(dead_code)] // Paired with the same original 20-slot dumpsys/history ring.
    last_completed_time: [i64; 20],
    last_completed_index: usize,
    last_cancelled_jobs: Vec<Option<StoredJob>>,
    last_cancelled_time: Vec<i64>,
    last_cancelled_index: usize,
}
#[derive(Default)]
struct WriteState { scheduled: bool, in_progress: bool }

struct WriteDispatcher(Weak<JobSchedulerService>);
impl TypedEventDispatcher<()> for WriteDispatcher {
    fn dispatch(&self, message: ()) {
        self.try_dispatch(message).expect("JobStore writer handles its original failures");
    }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        if let Some(service) = self.0.upgrade() {
            service.flush_jobs().map_err(ServiceError::into_callback_failure)?;
        }
        Ok(())
    }
}

enum JobMessage {
    CheckJob,
    CheckJobGreedy,
    CheckIndividual(Box<StoredJob>),
    UidState { uid: i32, process_state: i32, capability: i32 },
    UidGone { uid: i32, disabled: bool },
    UidActive { uid: i32 },
    UidIdle { uid: i32, disabled: bool },
}
impl JobMessage {
    fn what(&self) -> i32 {
        match self {
            Self::CheckJob => 1,
            Self::CheckJobGreedy => 3,
            Self::CheckIndividual(_) => 0,
            Self::UidState { .. } => 4,
            Self::UidGone { .. } => 5,
            Self::UidActive { .. } => 6,
            Self::UidIdle { .. } => 7,
        }
    }
}
struct JobDispatcher(Arc<JobSchedulerService>);
impl TypedEventDispatcher<JobMessage> for JobDispatcher {
    fn dispatch(&self, message: JobMessage) {
        self.try_dispatch(message).expect("JobHandler preserved its original failure");
    }
    fn try_dispatch(&self, message: JobMessage) -> Result<(), CallbackFailure> {
        self.0.handle_job_message(message).map_err(ServiceError::into_callback_failure)
    }
}

struct JobPhaseReceiver(Arc<JobSchedulerService>);
impl NativeBroadcastReceiver for JobPhaseReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        self.0.on_phase_broadcast(delivery).map_err(|error|
            ReceiverCallbackError::Original(error.into_callback_failure()))
    }
}

struct JobUidObserver(Arc<JobSchedulerService>);
impl JobUidObserver {
    fn post(&self, message: JobMessage) -> binder::Result<()> {
        self.0.send_job_message(message).map_err(|error|
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some(&error.to_string())))
    }
}
impl RawUidObserverCallbacks for JobUidObserver {
    fn on_uid_state_changed(&self, uid: i32, process_state: i32,
        _sequence: i64, capability: i32) -> binder::Result<()> {
        self.post(JobMessage::UidState { uid, process_state, capability })
    }
    fn on_uid_gone(&self, uid: i32, disabled: bool) -> binder::Result<()> {
        self.post(JobMessage::UidGone { uid, disabled })
    }
    fn on_uid_active(&self, uid: i32) -> binder::Result<()> {
        self.post(JobMessage::UidActive { uid })
    }
    fn on_uid_idle(&self, uid: i32, disabled: bool) -> binder::Result<()> {
        self.post(JobMessage::UidIdle { uid, disabled })
    }
}

struct JobThermalListener(Arc<JobSchedulerService>);
impl OnThermalStatusChangedListener for JobThermalListener {
    fn on_thermal_status_changed(&self, status: i32) -> Result<(), CallbackFailure> {
        self.0.on_thermal_status_changed(status).map_err(CallbackFailure::new)
    }
}

/// One original JobSchedulerService instance; all JobSet reads share the same monitor.
pub struct JobSchedulerService {
    m_lock: Arc<Monitor>,
    state: Mutex<State>,
    load_done: Condvar,
    _app_thread: Arc<AppSchedulingModuleThread>,
    activity_thread: Arc<NativeSystemActivityThread>,
    _handler: Handler,
    context: NativeApplicationContext,
    settings: NativeSettingsIntClient,
    device_config: SystemServerDeviceConfig,
    job_constants: JobConstants,
    _concurrency_manager: Arc<JobConcurrencyManager>,
    job_package_tracker: Arc<JobPackageTracker>,
    pending_queue: Mutex<PendingJobQueue>,
    constants_observer: Mutex<Option<Arc<JobConstantsObserver>>>,
    controllers: Mutex<Vec<StateController>>,
    _app_state_tracker: Mutex<Option<Arc<crate::native_appstate_tracker_device_idle::NativeAppStateTrackerDeviceIdleOwner>>>,
    _quota_tracker: Arc<CountQuotaTracker>,
    _quota_policy: Arc<JobQuotaPolicy>,
    _standby_tracker: Mutex<Option<StandbyTracker>>,
    _battery_tracker: Mutex<Option<Arc<BatteryStateTracker>>>,
    _prefetch: Mutex<Option<Arc<PrefetchController>>>,
    _flexibility: Mutex<Option<Arc<FlexibilityController>>>,
    caller_source: Arc<dyn JobSchedulerCallerSource>,
    // Original normal-permission cache, keyed by UID, PID and permission.
    permission_cache: Mutex<BTreeMap<u32, BTreeMap<(i32, &'static str), bool>>>,
    source_packages: Arc<dyn JobPackageUidSource>,
    // Original mActivityManagerInternal remains retained across boot phases and job callbacks.
    _activity_manager: ActivityManagerInternal,
    usage_stats: Option<crate::native_usage_stats_internal_client::UsageStatsInternal>,
    write_handler: Mutex<Option<TypedHandler<()>>>,
    write_state: Mutex<WriteState>,
    _phase_receiver: Mutex<Option<NativeRegisteredReceiver>>,
    _uid_observer: Mutex<Option<RawUidObserver>>,
    _thermal_power: Mutex<Option<NativeContextPowerManager>>,
    _thermal_listener: Mutex<Option<Arc<dyn OnThermalStatusChangedListener>>>,
    thermal_status: AtomicI32,
    _phase_device_idle: Mutex<Option<Arc<DeviceIdleInternal>>>,
    // Default-false boot profile, set before this instance can admit execution. It neither
    // changes the JobSet nor replaces a JobStatus constraint, query result or service binding.
    defer_permission_maintenance_for_core_diagnostic: AtomicBool,
}
impl JobSchedulerService {
    /// Explicit core-recovery-only exclusion of two independent PermissionController jobs.
    /// Configure before phase-600 readiness; this is not a runtime cancel/stop operation.
    pub fn defer_permission_controller_maintenance_for_core_diagnostic(&self)
        -> Result<(), ServiceError> {
        {
            let _lock = self.m_lock.enter();
            if self.ready_to_rock() {
                return Err(ServiceError::Order(
                    "core PermissionController Job execution profile before phase 600"));
            }
            self.defer_permission_maintenance_for_core_diagnostic.store(true, Ordering::Release);
        }
        native_log_output::warning_record(native_log_output::SYSTEM, "JobScheduler",
            "CORE DIAGNOSTIC: User0 com.android.permissioncontroller HibernationJobService and PermissionEventCleanupJobService execution explicitly deferred; hibernation/auto-revoke and permission-event cleanup NOT executed/completed; persisted jobs, data and normal product unchanged, NOT a safety or boot-completion claim");
        Ok(())
    }

    fn permission_maintenance_deferred_for_core_diagnostic(&self, job: &StoredJob) -> bool {
        // JobServiceContext binds as getUserHandleForUid(job.getUid()), not sourceUserId.
        if !self.defer_permission_maintenance_for_core_diagnostic.load(Ordering::Acquire)
            || job.key.calling_uid < 0 || job.key.calling_uid / 100_000 != 0 {
            return false;
        }
        job.info.service().map_or(false, |(package, class)|
            package == "com.android.permissioncontroller" && matches!(class.as_str(),
                "com.android.permissioncontroller.hibernation.HibernationJobService"
                | "com.android.permissioncontroller.permission.service.PermissionEventCleanupJobService"))
    }

    fn schedule_write(&self, dirty_uid: Option<i32>) -> Result<(), ServiceError> {
        if let Some(uid) = dirty_uid {
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .pending_write_uids.insert(uid);
        }
        let mut writer = self.write_state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if writer.scheduled { return Ok(()); }
        let handler = self.write_handler.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match handler.as_ref().ok_or(ServiceError::Order("JobStore IoThread writer"))?
            .send_delayed((), 2_000, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => {},
            Err(HandlerError::CallbackFailed(error)) => return Err(ServiceError::Original(error)),
            Err(error) => return Err(ServiceError::Original(CallbackFailure::new(error))),
        }
        writer.scheduled = true;
        Ok(())
    }

    fn flush_jobs(&self) -> Result<(), ServiceError> {
        {
            let mut writer = self.write_state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            writer.scheduled = false;
            if writer.in_progress {
                drop(writer);
                return self.schedule_write(None);
            }
            writer.in_progress = true;
        }
        let result = (|| {
            let snapshot = {
                let mut state = self.state.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let store = match &state.store {
                    Load::Loaded(store) => store.persistence_copy(),
                    Load::Failed(error) => return Err(ServiceError::Store(error.to_string())),
                    Load::Loading => return Err(ServiceError::Order("JobStore async load")),
                };
                let uids = std::mem::take(&mut state.pending_write_uids)
                    .into_iter().collect::<Vec<_>>();
                (store, uids)
            };
            let (mut store, uids) = snapshot;
            let write_result = store.write_pending_snapshots(&uids);
            let mut state = self.state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Load::Loaded(live) = &mut state.store { live.finish_write_from(&store); }
            write_result.map_err(|error| match error.original_failure() {
                Some(original) => ServiceError::Original(original),
                None => ServiceError::Store(error.to_string()),
            })
        })();
        // Read/write IO/XML errors are caught per file inside JobStore. An unexpected
        // Runtime-style failure escapes the Runnable before its final write-lock cleanup.
        if result.is_ok() {
            self.write_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .in_progress = false;
        }
        result
    }

    /// Creates the service authority, publishes LocalService, then posts JobStore.initAsync
    /// to process-shared IoThread. The AOSP constructor next starts BatteryStateTracker and
    /// constructs every StateController before returning. Failure of the original CM LISTEN
    /// or NPMS registration stops construction at the third slot; no Host may infer service
    /// readiness from the earlier LocalService publication or async disk dispatch.
    pub fn new(context: NativeApplicationContext,
        activity_thread: Arc<NativeSystemActivityThread>,
        settings: NativeSettingsIntClient,
        device_config: SystemServerDeviceConfig,
        quota_boot_state: Arc<dyn QuotaBootState>,
        data_dir: PathBuf, sources: JobSchedulerSourceInputs)
        -> Result<Arc<Self>, ServiceError> {
        let debug_history = admission::debug_history_size();
        admission::initialize_histograms();
        let JobSchedulerSourceInputs { packages, caller: caller_source } = sources;
        let app_thread = AppSchedulingModuleThread::get()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?;
        let activity_manager = ActivityManagerInternal::get()
            .ok_or(ServiceError::Incomplete("ActivityManagerInternal LocalService"))?;
        let usage_stats = crate::native_usage_stats_internal_client::UsageStatsInternal::get();
        let handler = app_thread.new_handler()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?;
        // API-34 constructs Constants and JobConcurrencyManager before the quota tracker,
        // LocalService publication, and asynchronous JobStore load. Its MemInfoReader has not
        // read procfs and no execution context exists yet.
        let m_lock = Arc::new(Monitor::new());
        let job_constants = JobConstants::new();
        let job_package_tracker = Arc::new(JobPackageTracker::new());
        let concurrency_manager = JobConcurrencyManager::new(&context, m_lock.clone(),
            &activity_manager)?;
        // The shared tracker owns its receivers, alarms and rolling event state.
        let quota_policy = JobQuotaPolicy::original_defaults();
        let quota_tracker = CountQuotaTracker::new(context.clone(), activity_thread.clone(),
            quota_policy.categorizer(), quota_boot_state)
            .map_err(|error| ServiceError::Quota(error.to_string()))?;
        quota_policy.configure_original_defaults(&quota_tracker)
            .map_err(|error| ServiceError::Quota(error.to_string()))?;
        let service = Arc::new(Self {
            m_lock,
            state: Mutex::new(State { store: Load::Loading, battery_charging: false,
                battery_not_low: false, battery_sequence: -1, power_connected: false,
                last_reported_stable_power: None, last_reported_battery_not_low: None,
                device_idle_leases: None, device_idle_mode: false,
                phase_480_complete: false,
                phase_500_complete: false, _phase_600_complete: false,
                ready_to_rock: false,
                use_tare_policy: false,
                pending_write_uids: BTreeSet::new(),
                started_users: Vec::new(), backing_up_uids: BTreeSet::new(),
                pending_reason_cache: BTreeMap::new(),
                uid_to_package_cache: BTreeMap::new(),
                reported_active: false,
                last_completed_jobs: vec![None; 20],
                last_completed_time: [0; 20], last_completed_index: 0,
                last_cancelled_jobs: vec![None; debug_history],
                last_cancelled_time: vec![0; debug_history],
                last_cancelled_index: 0,
                cloud_media_provider_packages: BTreeMap::new(),
                media_changed_jobs: BTreeMap::new(), uid_proc_states: BTreeMap::new(),
                uid_bias_overrides: BTreeMap::new() }),
            load_done: Condvar::new(), _app_thread: app_thread,
            activity_thread: activity_thread.clone(), _handler: handler,
            context: context.clone(), device_config: device_config.clone(),
            settings,
            job_constants, _concurrency_manager: concurrency_manager,
            job_package_tracker,
            pending_queue: Mutex::new(PendingJobQueue::default()),
            constants_observer: Mutex::new(None),
            controllers: Mutex::new(Vec::with_capacity(13)),
            _app_state_tracker: Mutex::new(None),
            _quota_tracker: quota_tracker, _quota_policy: quota_policy,
            _standby_tracker: Mutex::new(None),
            _battery_tracker: Mutex::new(None),
            _prefetch: Mutex::new(None), _flexibility: Mutex::new(None), caller_source,
            permission_cache: Mutex::new(BTreeMap::new()),
            source_packages: packages.clone(),
            _activity_manager: activity_manager, usage_stats,
            write_handler: Mutex::new(None), write_state: Mutex::new(WriteState::default()),
            _phase_receiver: Mutex::new(None), _uid_observer: Mutex::new(None),
            _thermal_power: Mutex::new(None), _thermal_listener: Mutex::new(None),
            thermal_status: AtomicI32::new(0), _phase_device_idle: Mutex::new(None),
            defer_permission_maintenance_for_core_diagnostic: AtomicBool::new(false),
        });
        service._concurrency_manager.bind_service(&service);
        *service.constants_observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::new(JobConstantsObserver::new(&service, device_config)));
        // API-34 registers the same StandbyTracker with AppStandbyInternal after quota
        // category setup and before publishing JobSchedulerInternal to LocalServices.
        let standby = StandbyTracker::new(&service)?;
        *service._standby_tracker.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(standby);
        // The original constructor publishes its LocalService before JobStore.initAsync.
        if native_framework::native_local_services::add_typed_service(INTERNAL_NAME, service.clone()) != 0 {
            return Err(ServiceError::Publication(
                native_framework::native_local_services::DuplicateService.to_string()));
        }
        // JobStore.get constructs its directory/AtomicFile and captures mXmlTimestamp on
        // this thread. Only initAsync's file enumeration and inflation run on IoThread.
        let store = JobStore::prepare(data_dir)
            .map_err(|error| ServiceError::Store(error.to_string()))?;
        let io = IoThread::process_shared()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?;
        *service.write_handler.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(io.handler().typed(Arc::new(WriteDispatcher(Arc::downgrade(&service)))));
        let target = service.clone();
        let usage_for_load = service.usage_stats.clone();
        io.executor().execute_fallible(move || {
            let job_dir = store.data_dir().join("system/job");
            let loaded = store.load_into(|package, user|
                packages.package_uid(package, user),
                |package, user, elapsed| standby_bucket_for_package(
                    usage_for_load.as_ref(), package, user, elapsed));
            if let Err(StoreError::Directory(error)) = &loaded {
                let message = if !job_dir.is_dir() {
                    let _ = std::fs::create_dir_all(&job_dir);
                    "jobs directory isn't a directory"
                } else if error.kind() == std::io::ErrorKind::PermissionDenied {
                    "Not allowed to read job file directory"
                } else {
                    "Couldn't get job file list"
                };
                native_log_wtf::wtf_message(native_log_wtf::SYSTEM, "JobStore",
                    &format!("{message}: {error}"))
                    .map_err(CallbackFailure::new)?;
                // API-34 returns before countDown() on all of these directory failures.
                return Ok::<(), CallbackFailure>(());
            }
            if let Err(error) = &loaded {
                if let Some(original) = error.original_failure() {
                    // Error/opaque escaped the original per-file catch. Do not
                    // publish Failed or count down a load which did not complete.
                    return Err(original);
                }
            }
            let mut state = target.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let migration = loaded.as_ref().map_or(false, JobStore::legacy_file_present);
            state.store = match loaded {
                Ok(store) => Load::Loaded(store),
                Err(error) => Load::Failed(error),
            };
            drop(state);
            if migration {
                if let Err(error) = target.schedule_write(None) {
                    let _ = native_log_wtf::wtf_message(native_log_wtf::SYSTEM,
                        "JobStore", &format!("Cannot schedule split-file migration: {error}"));
                }
            }
            target.load_done.notify_all();
            Ok::<(), CallbackFailure>(())
        }).map_err(|error| ServiceError::Dispatch(error.to_string()))?;
        // BatteryStateTracker.startTracking is the synchronous constructor stage between
        // JobStore.initAsync dispatch and the first StateController.
        let battery = BatteryStateTracker::start(&service, &context, &activity_thread)?;
        *service._battery_tracker.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(battery);
        // The original first StateController is created after JobStore.initAsync dispatch.
        // UsageStats retains its listener identity; no restored JobStatus is tracked yet.
        let prefetch = PrefetchController::new(context.clone(), &service._app_thread)?;
        service.controllers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(StateController::Prefetch(prefetch.clone()));
        *service._prefetch.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(prefetch.clone());
        // FlexibilityController is immediately next in the original controller list. Its
        // default-disabled ctor still creates the Handler/AlarmQueue and queries automotive.
        let flexibility = FlexibilityController::new(context.clone(), &service._app_thread, prefetch)?;
        service.controllers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(StateController::Flexibility(flexibility.clone()));
        *service._flexibility.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(flexibility);
        // The third slot performs the real CM LISTEN registration followed by NPMS listener
        // registration. A failed latter call retains the former registration, and construction
        // never publishes a shortened controller table as a successful service.
        let connectivity = crate::native_job_store::connectivity_controller::ConnectivityController::new(
            &service, context.clone(), &service._app_thread)?;
        service.controllers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(StateController::Connectivity(connectivity));
        let time = TimeController::new(&service, context.clone());
        service.controllers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(StateController::Time(time));
        let idle = Arc::new(IdleController::new(&service, &context, &activity_thread)?);
        service.controllers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(StateController::Idle(idle));
        let battery = Arc::new(BatteryController::new(&service, &context, &activity_thread)?);
        service.controllers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(StateController::Battery(battery));
        let storage = Arc::new(StorageController::new(&service, &context, &activity_thread)?);
        service.controllers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(StateController::Storage(storage));
        let background = BackgroundJobsController::new(&service)?;
        service.controllers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(StateController::Background(background));
        let content = Arc::new(ContentObserverController::new(&service._app_thread)?);
        service.controllers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(StateController::Content(content));
        let device_idle = DeviceIdleJobsController::new(&service, &context, &activity_thread,
            &service._app_thread)?;
        service.controllers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(StateController::DeviceIdle(device_idle));
        let quota = QuotaController::new(&service, context.clone(), &service._app_thread)?;
        service.controllers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(StateController::Quota(quota));
        let component = ComponentController::new(&service, context, &activity_thread)?;
        service.controllers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(StateController::Component(component));
        let tare = TareController::new(&service);
        service.controllers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(StateController::Tare(tare));
        Ok(service)
    }

    pub(crate) fn initialize_battery_state(&self, not_low: bool, charging: bool) {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.battery_not_low = not_low;
        state.battery_charging = charging;
    }

    pub(crate) fn on_battery_broadcast(self: &Arc<Self>, event: BatteryEvent,
        sequence: Option<i32>) -> Result<(), ServiceError> {
        // BatteryStateTracker.onReceiveInternal serializes both its cached state and the
        // reverse controller callback pass with the same JobSchedulerService monitor.
        let _lock = self.m_lock.enter();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let changed = match event {
            BatteryEvent::Low if state.battery_not_low => {
                state.battery_not_low = false; true
            },
            BatteryEvent::Okay if !state.battery_not_low => {
                state.battery_not_low = true; true
            },
            BatteryEvent::Charging if !state.battery_charging => {
                state.battery_charging = true; true
            },
            BatteryEvent::Discharging if state.battery_charging => {
                state.battery_charging = false; true
            },
            _ => false,
        };
        if let Some(sequence) = sequence { state.battery_sequence = sequence; }
        drop(state);
        if changed {
            // This is the live constructor-prefix list, not an assumed 13-controller table:
            // broadcasts may arrive after registration but before construction completes.
            let controllers = self.controllers.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            for controller in controllers.iter().rev() {
                controller.on_battery_state_changed(self)?;
            }
        }
        Ok(())
    }

    pub(crate) fn report_battery_controller_state(self: &Arc<Self>)
        -> Result<(), ServiceError> {
        let _lock = self.m_lock.enter();
        let controller = self.controllers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).iter()
            .find_map(|controller| match controller {
                StateController::Battery(controller) => Some(controller.clone()), _ => None,
            });
        controller.map_or(Ok(()), |controller| controller.report_new_charging_state(self))
    }

    /// Reads the original mUidProcStates cache, including UNKNOWN for a never-observed UID.
    pub(crate) fn uid_proc_state(&self, uid: i32) -> i32 {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .uid_proc_states.get(&uid).copied().unwrap_or(-1)
    }

    /// Reads JobSchedulerService.mUidBiasOverride, not its load-adjusted evaluated job bias.
    pub(crate) fn uid_bias(&self, uid: i32) -> i32 {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .uid_bias_overrides.get(&uid).copied().unwrap_or(0)
    }

    pub(crate) fn connectivity_update_interval(&self) -> i64 {
        self.job_constants.values().conn_update_all_jobs_min_interval_ms
    }

    pub(crate) fn set_last_job_run_time(&self, package: &str, user: i32,
        elapsed: i64) -> Result<(), ServiceError> {
        self.usage_stats.as_ref().ok_or(ServiceError::Incomplete(
            "UsageStatsManagerInternal for JSC start"))?
            .set_last_job_run_time(package, user, elapsed)
            .map_err(|error| ServiceError::Dependency(error.to_string()))
    }

    pub(crate) fn initialize_power_connected(&self, connected: bool) {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.power_connected = connected;
    }

    pub(crate) fn on_power_broadcast(self: &Arc<Self>, connected: Option<bool>)
        -> Result<(), ServiceError> {
        // BatteryController.PowerTracker holds mLock across the power state transition and
        // maybeReportNewChargingStateLocked, including its StatsLog and controller callbacks.
        let _lock = self.m_lock.enter();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match connected {
            Some(value) if state.power_connected == value => return Ok(()),
            Some(value) => state.power_connected = value,
            None => {},
        }
        drop(state);
        let controller = self.controllers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).iter()
            .find_map(|controller| match controller {
                StateController::Battery(controller) => Some(controller.clone()), _ => None,
            });
        // A receiver can run during the constructor's earlier controller prefix, before the
        // BatteryController exists; no tracked JobStatus is then owned by that controller.
        controller.map_or(Ok(()), |controller| controller.report_new_charging_state(self))
    }

    pub(crate) fn is_power_connected(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .power_connected
    }

    /// The original BatteryController emits these before its one elapsed sample and the
    /// Flexibility/JobStatus loop. Keep the nullable last-reported fields on this same owner.
    pub(crate) fn log_battery_constraint_states(&self, stable_power: bool,
        battery_not_low: bool) {
        let (log_stable, log_not_low) = {
            let state = self.state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let stable = state.last_reported_stable_power != Some(stable_power);
            let not_low = state.last_reported_battery_not_low != Some(battery_not_low);
            (stable, not_low)
        };
        if log_stable {
            device_wide_job_constraint_changed(1, stable_power);
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .last_reported_stable_power = Some(stable_power);
        }
        if log_not_low {
            device_wide_job_constraint_changed(2, battery_not_low);
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .last_reported_battery_not_low = Some(battery_not_low);
        }
    }

    pub(crate) fn set_flexible_battery_constraints(&self) -> Result<(), ServiceError> {
        let flexibility = self._flexibility.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or(ServiceError::Order(
                "FlexibilityController before BatteryController report"))?;
        flexibility.set_constraint_satisfied(crate::native_job_store::job_status::CHARGING,
            self.is_battery_charging())?;
        flexibility.set_constraint_satisfied(crate::native_job_store::job_status::BATTERY_NOT_LOW,
            self.is_battery_not_low())
    }

    pub(crate) fn post_greedy_job_check(self: &Arc<Self>) -> Result<(), ServiceError> {
        self.send_job_message(JobMessage::CheckJobGreedy)
    }

    pub(crate) fn install_device_idle_leases(&self, user: Arc<PublishedAppIdArray>,
        temporary: Arc<PublishedAppIdArray>) -> Result<(), ServiceError> {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.device_idle_leases.is_some() {
            return Err(ServiceError::Order("DeviceIdleJobsController initialized twice"));
        }
        state.device_idle_leases = Some(DeviceIdleLeases { user, temporary });
        Ok(())
    }

    pub(crate) fn refresh_device_idle_user_lease(&self, local: &DeviceIdleInternal)
        -> Result<(), ServiceError> {
        // The original receiver holds JobSchedulerService.mLock while it calls the
        // DeviceIdleInternal LocalService and replaces this cached int[] reference.
        let lease = local.get_power_save_whitelist_user_app_ids()
            .map_err(ServiceError::DeviceIdle)?;
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let leases = state.device_idle_leases.as_mut().ok_or(ServiceError::Order(
            "DeviceIdleJobsController user whitelist before construction"))?;
        leases.user = lease;
        Ok(())
    }

    pub(crate) fn refresh_device_idle_temp_lease(&self, local: &DeviceIdleInternal)
        -> Result<(), ServiceError> {
        let lease = local.get_power_save_temp_whitelist_app_ids()
            .map_err(ServiceError::DeviceIdle)?;
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let leases = state.device_idle_leases.as_mut().ok_or(ServiceError::Order(
            "DeviceIdleJobsController temporary whitelist before construction"))?;
        leases.temporary = lease;
        Ok(())
    }

    /// Called with Job mLock by DeviceIdleJobsController before its JobSet traversal.
    pub(crate) fn set_device_idle_mode_state(&self, enabled: bool)
        -> Result<bool, ServiceError> {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.device_idle_leases.is_none() {
            return Err(ServiceError::Order("DeviceIdleJobsController mode before construction"));
        }
        let changed = state.device_idle_mode != enabled;
        state.device_idle_mode = enabled;
        drop(state);
        // JobStatus.getProtoConstraint(CONSTRAINT_DEVICE_NOT_DOZING) is enum value 9.
        // updateIdleMode emits on every delivery, even when the value did not change.
        device_wide_job_constraint_changed(9, !enabled);
        Ok(changed)
    }

    /// StateChangedListener.onDeviceIdleStateChanged runs after the controller releases mLock.
    /// Only an exit from idle can force the existing DeviceIdle LocalService active and post
    /// MSG_CHECK_JOB; its field write remains before the external callback, even on failure.
    pub(crate) fn on_device_idle_state_changed(self: &Arc<Self>, enabled: bool)
        -> Result<(), ServiceError> {
        if enabled { return Ok(()); }
        let _lock = self.m_lock.enter();
        if !self.ready_to_rock() { return Ok(()); }
        let local = self._phase_device_idle.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let activate_result = if let Some(local) = local {
            let activate = {
                let mut state = self.state.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.reported_active { false }
                else { state.reported_active = true; true }
            };
            if activate { local.set_jobs_active(true).map_err(ServiceError::DeviceIdle) }
            else { Ok(()) }
        } else { Ok(()) };
        // A Native LocalService failure cannot erase the original following Handler post.
        // Keep the mReportedActive prefix and surface the first failure after both attempts.
        let check_result = self.send_job_message(JobMessage::CheckJob);
        activate_result.and(check_result)
    }

    pub(crate) fn on_idle_state_changed(self: &Arc<Self>, idle: bool)
        -> Result<(), ServiceError> {
        let tracked = {
            let _lock = self.m_lock.enter();
        // JobStatus.getProtoConstraint(CONSTRAINT_IDLE) is enum value 6. The original
            // IdleController emits this under JobSchedulerService.mLock before Flexibility or
            // tracked JobStatus updates, even when there are no tracked jobs.
            device_wide_job_constraint_changed(6, idle);
            let now = native_system_clock_client::elapsed_realtime();
            let controllers = self.controllers.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            for controller in &controllers {
                if let StateController::Flexibility(flexibility) = controller {
                    flexibility.set_constraint_satisfied(crate::native_job_store::job_status::IDLE, idle)?;
                    break;
                }
            }
            match controllers.iter().find_map(|controller| match controller {
                StateController::Idle(controller) => Some(controller), _ => None,
            }) {
                Some(controller) => controller.update_tracked_jobs(self, idle, now)?,
                None => Vec::new(),
            }
        };
        self.on_controller_jobs_changed(tracked)
    }

    pub(crate) fn on_storage_broadcast(self: &Arc<Self>, not_low: bool)
        -> Result<(), ServiceError> {
        // StorageController reads the elapsed clock before entering mLock, then updates only
        // its tracked JobStatus set while holding that lock. Loading still has an empty set.
        let now_elapsed = native_system_clock_client::elapsed_realtime();
        let changed = {
            let _lock = self.m_lock.enter();
            let controller = self.controllers.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).iter()
                .find_map(|controller| match controller {
                    StateController::Storage(controller) => Some(controller.clone()),
                    _ => None,
                });
            match controller {
                Some(controller) => controller.update_tracked_jobs(self, not_low, now_elapsed)?,
                // The receiver can run before the StorageController constructor reaches its
                // insertion point; the original tracker then has no tracked JobStatus yet.
                None => None,
            }
        };
        // The original callback is outside mLock and fires on every STORAGE_OK, including
        // an empty JobSet and an unchanged storage state. It is not a successful no-op.
        if not_low { self.send_job_message(JobMessage::CheckJobGreedy)?; }
        else if let Some(tracked) = changed { self.on_controller_jobs_changed(tracked)?; }
        Ok(())
    }

    /// Storage's HandlerThread calls this retained Job-owned listener. Resolve even a null
    /// authority through the per-user Context PackageManager before taking mLock, as Java does.
    pub(crate) fn on_cloud_provider_changed(self: &Arc<Self>, user_id: i32,
        authority: Option<&str>) -> Result<(), ServiceError> {
        let user = u32::try_from(user_id).map_err(|_| ServiceError::Dependency(
            format!("invalid cloud media provider user {user_id}")))?;
        let context = self.context.create_system_context_as_user(user);
        let manager = context.package_manager().map_err(ServiceError::Package)?
            .ok_or(ServiceError::Incomplete("cloud provider Context PackageManager"))?;
        let new_package = manager.resolve_content_provider(authority, 0)
            .map_err(ServiceError::Package)?.map(|provider| provider.packageName);
        let _lock = self.m_lock.enter();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let old_package = state.cloud_media_provider_packages.get(&user_id)
            .cloned().flatten();
        if old_package == new_package { return Ok(()); }
        state.cloud_media_provider_packages.insert(user_id, new_package.clone());
        self.send_media_message(MediaMessage::CheckMediaExemption {
            user_id, old_package, new_package,
        })
    }

    /// ComponentController holds this same original reentrant mLock while resolving each
    /// service process; the JobStore Mutex is only used to copy stable JobStatus references.
    pub(crate) fn job_monitor(&self) -> &Monitor { &self.m_lock }

    /// Shares the same reentrant mLock with every JobServiceContext.
    pub(crate) fn job_monitor_arc(&self) -> Arc<Monitor> { self.m_lock.clone() }

    /// Retains the original system Context for each eagerly allocated context.
    pub(crate) fn context_for_job_context(&self) -> NativeApplicationContext {
        self.context.clone()
    }

    pub(crate) fn activity_thread_for_job_context(&self)
        -> Arc<NativeSystemActivityThread> { self.activity_thread.clone() }

    /// Reads the shared SettingsProvider on every call, as WorkSource's original static
    /// helper does. A chained source retains its two-node WorkChain backing arrays.
    pub(crate) fn derive_work_source(&self, source_uid: i32,
        source_package: Option<&str>) -> Result<WorkSource, ServiceError> {
        let chained = self.settings.global("chained_battery_attribution_enabled", 0)
            .map_err(ServiceError::Settings)? == 1;
        if chained {
            let mut source = WorkSource::default();
            source.create_work_chain().add_node(source_uid, source_package)
                .add_node(1_000, Some("JobScheduler"));
            Ok(source)
        } else {
            Ok(match source_package {
                Some(package) => WorkSource::from_uid_and_package(source_uid, package),
                None => WorkSource::from_uid(source_uid),
            })
        }
    }

    pub(crate) fn standby_bucket_for_source(&self, package: &str, user: i32)
        -> Result<i32, ServiceError> {
        standby_bucket_for_package(self.usage_stats.as_ref(), package, user,
            native_system_clock_client::elapsed_realtime())
            .map_err(|error| ServiceError::Store(error.to_string()))
    }

    pub(crate) fn runtime_free_quota_max_limit_ms(&self) -> i64 {
        self.job_constants.values().runtime_free_quota_max_limit_ms
    }

    /// JobServiceContext samples these only after constructing its per-execution parameters.
    /// QuotaController owns the timed-session accounting, not a second JSC-local quota cache.
    pub(crate) fn execution_time_limits(&self, job: &StoredJob)
        -> Result<(i64, i64), ServiceError> {
        let fields = job.info.fields();
        let runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order("JobStatus runtime before execution limits"))?
            .clone();
        let user_initiated = fields.flags & (1 << 5) != 0
            && job.internal_flags & ((1 << 1) | (1 << 2)) == 0;
        let expedited = fields.flags & (1 << 4) != 0
            && runtime.expedited_quota_approved && runtime.expedited_tare_approved;
        let constants = self.job_constants.values();
        let minimum = if user_initiated {
            return Err(ServiceError::Incomplete(
                "JobScheduler UIJ permission and transfer-time execution guarantee"));
        } else if expedited {
            if self.effective_standby_bucket(job)? == 5 {
                constants.runtime_min_ej_guarantee_ms.min(5 * 60_000)
            } else { constants.runtime_min_ej_guarantee_ms }
        } else { constants.runtime_min_guarantee_ms };
        let (service_package, _) = job.info.service().ok_or(ServiceError::Order(
            "JobStatus service before timeout blame"))?;
        let blame_source = job.key.calling_uid.rem_euclid(100_000) < 10_000;
        let blame_user = if blame_source { job.source_user_id }
            else { job.key.calling_uid / 100_000 };
        let blame_package = if blame_source {
            job.source_package.as_deref().ok_or(ServiceError::Order(
                "JobStatus source package before timeout quota"))?
        } else { &service_package };
        let timeout_tag = if expedited { "timeout-ej" } else { "timeout-reg" };
        let upper = if self._quota_tracker.is_within_quota(blame_user,
            blame_package, Some(timeout_tag))
            .map_err(|error| ServiceError::Quota(error.to_string()))? {
            constants.runtime_free_quota_max_limit_ms
        } else { constants.runtime_min_guarantee_ms };
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .use_tare_policy {
            return Err(ServiceError::Incomplete(
                "TareController getMaxJobExecutionTimeMsLocked ON accounting"));
        }
        let quota = self.controllers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).iter()
            .find_map(|controller| match controller {
                StateController::Quota(quota) => Some(quota.clone()), _ => None,
            }).ok_or(ServiceError::Order("QuotaController before JSC execution"))?;
        let maximum = quota.max_job_execution_time_ms(job)?;
        Ok((minimum, upper.min(maximum)))
    }

    /// Original JobStatus.setConstraintSatisfied under the shared mLock. The two possible
    /// getEffectiveStandbyBucket calls remain lazy and ordered around field mutation; a
    /// failed post-change dependency read leaves that mutation in place.
    pub(crate) fn set_job_constraint(&self, job: &StoredJob, bit: u32, now: i64,
        value: bool) -> Result<bool, ServiceError> {
        let fields = job.info.fields();
        let requested_expedited = fields.flags & (1 << 4) != 0;
        let process_present = job.service_process_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
        let before_state = job.runtime.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or(ServiceError::Order("JobStatus runtime before constraint update"))?.clone();
        if (before_state.satisfied & bit != 0) == value { return Ok(false); }
        let before_ready = if !value && before_state.ready_gate(requested_expedited) {
            let bucket = self.effective_standby_bucket(job)?;
            before_state.is_ready(process_present, bucket, requested_expedited)
        } else { false };
        let after_state = {
            let mut runtime = job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let runtime = runtime.as_mut().ok_or(ServiceError::Order(
                "JobStatus runtime during constraint update"))?;
            runtime.update_constraint_fields(bit, now, value, fields.periodic,
                requested_expedited);
            runtime.clone()
        };
        let after_ready = if after_state.ready_gate(requested_expedited) {
            let bucket = self.effective_standby_bucket(job)?;
            after_state.is_ready_with(after_state.satisfaction_for_change(bit),
                process_present, bucket, requested_expedited)
        } else { false };
        job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or(ServiceError::Order(
                "JobStatus runtime after constraint update"))?
            .finish_constraint_change(bit, before_ready, after_ready);
        Ok(true)
    }

    /// JobStatus.getEffectiveStandbyBucket synchronously calls this same service's
    /// JobSchedulerInternal.isAppConsideredBuggy. Preserve the three CountQuotaTracker reads
    /// and their short-circuit order, but do not enter them until isReady reaches this test.
    pub(crate) fn effective_standby_bucket(&self, job: &StoredJob)
        -> Result<i32, ServiceError> {
        let (service_package, _) = job.info.service().ok_or(ServiceError::Order(
            "JobStatus service component before effective standby bucket"))?;
        let calling_user = job.key.calling_uid / 100_000;
        let blame_source = (0..10_000).contains(&job.key.calling_uid);
        let blame_user = if blame_source { job.source_user_id } else { calling_user };
        let blame_package = if blame_source {
            job.source_package.as_deref().ok_or(ServiceError::Order(
                "JobStatus source package before timeout attribution"))?
        } else { &service_package };
        let buggy = !self._quota_tracker.is_within_quota(calling_user, &service_package,
                Some("anr")).map_err(|error| ServiceError::Quota(error.to_string()))?
            || !self._quota_tracker.is_within_quota(calling_user, &service_package,
                Some(".schedulePersisted()"))
                .map_err(|error| ServiceError::Quota(error.to_string()))?
            || !self._quota_tracker.is_within_quota(blame_user, blame_package,
                Some("timeout-total"))
                .map_err(|error| ServiceError::Quota(error.to_string()))?;
        let actual = job.standby_bucket();
        if actual == 6 {
            if buggy {
                let package = job.source_package.as_deref().unwrap_or(&service_package);
                let name = if service_package == package { package.to_owned() }
                    else { format!("{service_package}/{package}") };
                log::warn!(target: "JobScheduler.JobStatus",
                    "Exempted app {name} considered buggy");
            }
            return Ok(actual);
        }
        let uid_active = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order("JobStatus runtime before standby query"))?
            .uid_active;
        let fields = job.info.fields();
        if uid_active || (fields.flags & (1 << 3) != 0 && !fields.periodic) { return Ok(0); }
        let highest = if buggy { 1 } else { 0 };
        if actual != 5 && actual != 4 && job.media_backup_exemption {
            return Ok(highest.max(1.min(actual)));
        }
        Ok(highest.max(actual))
    }

    pub(crate) fn is_battery_charging(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).battery_charging
    }

    pub(crate) fn is_battery_not_low(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .battery_not_low
    }

    pub(crate) fn device_idle_state_for(&self, job: &StoredJob)
        -> Result<(bool, bool, bool), ServiceError> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let leases = state.device_idle_leases.as_ref().ok_or(ServiceError::Order(
            "DeviceIdleJobsController whitelist before tracking"))?;
        let app_id = job.source_uid.rem_euclid(100_000);
        Ok((state.device_idle_mode, leases.user.contains_sorted(app_id),
            leases.temporary.contains(app_id)))
    }

    pub(crate) fn component_jobs(&self, user: i32, package: Option<&str>)
        -> Result<Vec<StoredJob>, ServiceError> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &state.store {
            Load::Loading => Ok(Vec::new()),
            Load::Loaded(store) => Ok(store.component_jobs(user, package)),
            Load::Failed(error) => Err(ServiceError::Store(error.to_string())),
        }
    }

    pub(crate) fn all_jobs(&self) -> Result<Vec<StoredJob>, ServiceError> {
        self.with_loaded(JobStore::all_jobs)
    }

    /// JobStore exists before its IoThread restore; its source-UID JobSet is then empty,
    /// rather than an async-load error, for an already registered controller callback.
    pub(crate) fn jobs_for_source_uid(&self, uid: i32)
        -> Result<Vec<StoredJob>, ServiceError> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &state.store {
            Load::Loading => Ok(Vec::new()),
            Load::Loaded(store) => Ok(store.jobs_for_source_uid(uid)),
            Load::Failed(error) => Err(ServiceError::Store(error.to_string())),
        }
    }

    /// The original getPackagesForUidLocked caches only non-null, nonempty results. Its
    /// SparseSetArray values are ArraySets: signed Java String hash order, stable on collisions.
    /// The caller holds mLock; never hold this Rust state borrow over IPackageManager.
    pub(crate) fn packages_for_uid_locked(&self, uid: i32)
        -> Result<Option<Vec<String>>, ServiceError> {
        if let Some(packages) = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .uid_to_package_cache.get(&uid).cloned() { return Ok(Some(packages)); }
        let package_manager = NativePackageClient::process_package_manager()
            .ok_or(ServiceError::Order("AppGlobals PackageManager before Job UID query"))?;
        let packages = match NativePackageClient::package_names_for_uid_on_binder(
            package_manager, uid) {
            Ok(packages) => packages,
            // JobSchedulerService catches only the checked RemoteException here. A local
            // service exception keeps its original failure path and cannot become null.
            Err(error) if error.is_remote_transport_failure() => return Ok(None),
            Err(error) => return Err(ServiceError::Package(error)),
        };
        let Some(packages) = packages else { return Ok(None); };
        if packages.is_empty() { return Ok(None); }
        let mut array_set = Vec::new();
        for package in packages {
            if array_set.contains(&package) { continue; }
            let hash = package.encode_utf16().fold(0i32, |hash, unit|
                hash.wrapping_mul(31).wrapping_add(i32::from(unit)));
            let index = array_set.iter().rposition(|existing: &String| {
                existing.encode_utf16().fold(0i32, |hash, unit|
                    hash.wrapping_mul(31).wrapping_add(i32::from(unit))) <= hash
            }).map_or(0, |index| index + 1);
            array_set.insert(index, package);
        }
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .uid_to_package_cache.insert(uid, array_set.clone());
        Ok(Some(array_set))
    }

    /// Snapshots the same JobStore iteration; a still-loading original store is empty.
    pub(crate) fn background_jobs(&self, filter_uid: i32)
        -> Result<Vec<StoredJob>, ServiceError> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &state.store {
            // The original JobStore object exists but remains empty until its IoThread read.
            Load::Loading => Ok(Vec::new()),
            Load::Loaded(store) => Ok(store.all_jobs().into_iter()
                .filter(|job| filter_uid <= 0 || job.source_uid == filter_uid).collect()),
            Load::Failed(error) => Err(ServiceError::Store(error.to_string())),
        }
    }

    /// Shared StateChangedListener path for controller-produced changed JobStatus identities.
    pub(crate) fn on_controller_jobs_changed(self: &Arc<Self>, changed: Vec<StoredJob>)
        -> Result<(), ServiceError> {
        if changed.is_empty() { return Ok(()); }
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for job in &changed {
            state.media_changed_jobs.insert(Arc::as_ptr(&job.runtime) as usize,
                job.clone());
        }
        drop(state);
        // StateChangedListener enqueues before resetting PendingJobReasonCache. Keep a
        // send failure's already-added changed-list prefix without moving the cache reset
        // ahead of the original Handler insertion.
        self.send_media_message(MediaMessage::CheckChangedJobList)?;
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for job in &changed { state.pending_reason_cache.remove(&job.key); }
        Ok(())
    }

    fn send_media_message(self: &Arc<Self>, message: MediaMessage)
        -> Result<(), ServiceError> {
        let what = message.what();
        // Runtime's queued Pending retains this strong dispatcher until delivery/removal,
        // matching the original non-static JobHandler's lifetime without a retained cycle.
        let handler = self._handler.typed(Arc::new(MediaDispatcher(self.clone())));
        match handler.send(message, MessageOptions { what, ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(ServiceError::Original(error)),
            Err(error) => Err(ServiceError::Original(CallbackFailure::new(error))),
        }
    }

    /// JobHandler MSG_CHECK_MEDIA_EXEMPTION (9) followed by
    /// MSG_CHECK_CHANGED_JOB_LIST (8). Both messages use mLock and the same JobSet; a restored
    /// job has no trigger-content URIs because JobStore never persists them.
    pub(crate) fn handle_media_message(self: &Arc<Self>, message: MediaMessage)
        -> Result<(), ServiceError> {
        let _lock = self.m_lock.enter();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // JobHandler holds mLock and returns before its switch while !mReadyToRock.
        if !state.ready_to_rock { return Ok(()); }
        match message {
            MediaMessage::CheckMediaExemption { user_id, old_package, new_package } => {
                let changed = match &mut state.store {
                    Load::Loading => Vec::new(),
                    Load::Loaded(store) => store.update_media_backup_exemptions(user_id,
                        old_package.as_deref(), new_package.as_deref()),
                    Load::Failed(error) => return Err(ServiceError::Store(error.to_string())),
                };
                for job in changed {
                    state.media_changed_jobs.insert(Arc::as_ptr(&job.runtime) as usize, job);
                }
                self.send_media_message(MediaMessage::CheckChangedJobList)?;
            },
            MediaMessage::CheckChangedJobList => {
                // checkChangedJobListLocked removes duplicates before checking the list.
                self._handler.remove_messages(8);
                drop(state);
                self.check_changed_jobs()?;
                return self.maybe_run_pending_jobs();
            },
        }
        // The shared mLock remains held, but release the Rust field borrow before the common
        // JobHandler tail reenters the pending queue and DeviceIdle owner.
        drop(state);
        self.maybe_run_pending_jobs()
    }

    /// JobHandler.MSG_CHECK_CHANGED_JOB_LIST uses the same MaybeReadyJobQueueFunctor as the
    /// non-greedy full scan, but only for the strong JobStatus identities in mChangedJobList.
    /// Clear the list only after the full pass and post-processing; a failure keeps its prefix.
    fn check_changed_jobs(&self) -> Result<(), ServiceError> {
        let changed = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .media_changed_jobs.values().cloned().collect::<Vec<_>>();
        if changed.is_empty() { return Ok(()); }
        let constants = self.job_constants.values();
        let mut runnable = Vec::new();
        let mut forced = 0;
        let mut unbatched = 0;
        for job in changed {
            let running = self._concurrency_manager.is_job_running(&job);
            if self.is_ready_to_be_executed(&job, false)? {
                let (package, _) = job.info.service().ok_or(ServiceError::Order(
                    "JobStatus service before changed-job app-start-mode check"))?;
                if self._activity_manager.is_app_start_mode_disabled(
                    job.key.calling_uid, &package)
                    .map_err(ServiceError::ConcurrencyBinder)? {
                    if running {
                        return Err(ServiceError::Incomplete(
                            "MSG_CHECK_CHANGED_JOB_LIST stop running app-start-disabled job"));
                    }
                    let removed = self.pending_queue.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).remove(&job);
                    if removed { self.job_package_tracker.note_nonpending(&job); }
                    continue;
                }
                if self.should_force_batch(&job, &constants)? {
                    forced += 1;
                    let mut runtime = job.runtime.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let runtime = runtime.as_mut().ok_or(ServiceError::Order(
                        "JobStatus runtime before changed-job batching"))?;
                    if runtime.first_force_batched_time == 0 {
                        runtime.first_force_batched_time =
                            native_system_clock_client::elapsed_realtime();
                    }
                } else { unbatched += 1; }
                if !running { runnable.push(job); }
            } else if running {
                let (reason, internal, debug) = if !self.job_status_ready_for_controller(&job)? {
                    let reason = job.runtime.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                        .ok_or(ServiceError::Order(
                            "JobStatus runtime before changed-job stop reason"))?
                        .reason_ready_to_unready;
                    if job.standby_bucket() == 5 && reason == 12 {
                        (reason, 6, "cancelled due to restricted bucket")
                    } else { (reason, 1, "cancelled due to unsatisfied constraints") }
                } else if self.running_job_restricted(&job)? {
                    (4, 5, "restricted due to thermal")
                } else {
                    let reason = job.runtime.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                        .ok_or(ServiceError::Order(
                            "JobStatus runtime before unknown changed-job stop"))?
                        .reason_ready_to_unready;
                    (reason, -1, "couldn't figure out why the job should stop running")
                };
                self._concurrency_manager.stop_job_on_service_context(&job, reason,
                    internal, debug)?;
            } else {
                let removed = self.pending_queue.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).remove(&job);
                if removed { self.job_package_tracker.note_nonpending(&job); }
            }
        }
        if unbatched > 0 || forced >= constants.min_ready_non_active_jobs_count {
            for job in runnable.iter().rev() { self.job_package_tracker.note_pending(job); }
            self.pending_queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .add_all(&runnable);
        } else if !runnable.is_empty() {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for job in &runnable { state.pending_reason_cache.insert(job.key.clone(), 13); }
        }
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .media_changed_jobs.clear();
        Ok(())
    }

    pub(crate) fn on_tare_mode_initialized(&self, mode: i32) -> Result<(), ServiceError> {
        // ConstantsObserver.start reads this under mLock after the listener registration.
        let _lock = self.m_lock.enter();
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .use_tare_policy = mode == 1;
        Ok(())
    }

    pub(crate) fn on_tare_enabled_mode_changed(&self, mode: i32)
        -> Result<(), ServiceError> {
        let _lock = self.m_lock.enter();
        let changed = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let changed = state.use_tare_policy != (mode == 1);
            state.use_tare_policy = mode == 1;
            changed
        };
        if changed {
            let controllers = self.controllers.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if controllers.len() != 13 {
                return Err(ServiceError::Incomplete(
                    "TARE mode callback before complete mControllers"));
            }
            for controller in &controllers { controller.on_constants_updated(mode == 1)?; }
            // onControllerStateChanged(null) posts the original JobHandler check message.
            return Err(ServiceError::Incomplete(
                "TARE mode transition onControllerStateChanged(null)"));
        }
        Ok(())
    }

    pub(crate) fn on_job_properties_changed(&self, properties: NativeDeviceConfigProperties)
        -> Result<(), ServiceError> {
        let controllers = self.controllers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if controllers.len() != 13 {
            return Err(ServiceError::Incomplete(
                "ConstantsObserver complete mControllers before property callback"));
        }
        // Java's first prepare loop is outside mLock. The callback's second loop reenters
        // mLock and retains each already-applied value if a later query fails.
        for controller in &controllers { controller.prepare_for_updated_constants()?; }
        let _lock = self.m_lock.enter();
        let mut api_quota_updated = false;
        let mut concurrency_updated = false;
        let mut runtime_updated = false;
        let mut persistence_updated = false;
        for key in properties.properties.keys() {
            if matches!(key.as_str(), "enable_api_quotas" | "enable_execution_safeguards_udc"
                | "aq_schedule_count" | "aq_schedule_window_ms"
                | "aq_schedule_throw_exception" | "aq_schedule_return_failure"
                | "es_u_timeout_uij_count" | "es_u_timeout_ej_count"
                | "es_u_timeout_reg_count" | "es_u_timeout_total_count"
                | "es_u_timeout_window_ms" | "es_u_anr_count" | "es_u_anr_window_ms") {
                if !api_quota_updated {
                    self._quota_policy.update_from_device_config(&self.device_config,
                        &self._quota_tracker)?;
                    api_quota_updated = true;
                }
            } else if matches!(key.as_str(), "min_ready_non_active_jobs_count"
                | "max_non_active_job_batch_delay_ms") {
                self.job_constants.update_batching(&self.device_config)?;
            } else if matches!(key.as_str(), "heavy_use_factor" | "moderate_use_factor") {
                self.job_constants.update_use_factors(&self.device_config)?;
            } else if matches!(key.as_str(), "min_linear_backoff_time_ms"
                | "min_exp_backoff_time_ms" | "system_stop_to_failure_ratio") {
                self.job_constants.update_backoff(&self.device_config)?;
            } else if matches!(key.as_str(), "conn_congestion_delay_frac"
                | "conn_prefetch_relax_frac" | "conn_low_signal_strength_relax_frac"
                | "conn_use_cell_signal_strength" | "conn_update_all_jobs_min_interval_ms") {
                self.job_constants.update_connectivity(&self.device_config)?;
            } else if key == "prefetch_force_batch_relax_threshold_ms" {
                self.job_constants.update_prefetch(&self.device_config)?;
            } else if matches!(key.as_str(), "runtime_free_quota_max_limit_ms"
                | "runtime_min_guarantee_ms" | "runtime_min_ej_guarantee_ms"
                | "runtime_min_ui_guarantee_ms" | "runtime_ui_limit_ms"
                | "runtime_min_ui_data_transfer_guarantee_buffer_factor"
                | "runtime_min_ui_data_transfer_guarantee_ms"
                | "runtime_cumulative_ui_limit_ms"
                | "runtime_use_data_estimates_for_limits") {
                if !runtime_updated {
                    self.job_constants.update_runtime(&self.device_config)?;
                    runtime_updated = true;
                }
            } else if matches!(key.as_str(), "max_num_persisted_job_work_items"
                | "persist_in_split_files") {
                if !persistence_updated {
                    self.job_constants.update_persisting(&self.device_config)?;
                    if !self.job_constants.values().persist_in_split_files {
                        return Err(ServiceError::Incomplete(
                            "JobStore setUseSplitFiles(false) single-file migration"));
                    }
                    persistence_updated = true;
                }
            } else if key.starts_with("concurrency_") && !concurrency_updated {
                self._concurrency_manager.update_config(&self.device_config)?;
                concurrency_updated = true;
            } else {
                for controller in &controllers { controller.process_constant(&properties, key)?; }
            }
        }
        let use_tare_policy = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).use_tare_policy;
        for controller in &controllers {
            controller.on_constants_updated(use_tare_policy)?;
        }
        Ok(())
    }

    fn phase_500_prefix_before_storage(self: &Arc<Self>) -> Result<(), ServiceError> {
        // Job's constructor is not allowed to return after a shorter controller list. This
        // guard prevents phase-500 listener side effects on a partially built service.
        let controllers = self.controllers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if controllers.len() != 13 {
            return Err(ServiceError::Incomplete(
                "complete mControllers constructor before ConstantsObserver.start"));
        }
        let observer = self.constants_observer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or(ServiceError::Order("Job ConstantsObserver before construction"))?;
        observer.start(self)?;
        for controller in &controllers { controller.on_system_services_ready()?; }
        let tracker = crate::native_appstate_tracker_device_idle::NativeAppStateTrackerDeviceIdleOwner::get()
            .ok_or(ServiceError::Incomplete("AppStateTracker LocalService at phase 500"))?;
        *self._app_state_tracker.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(tracker);
        Ok(())
    }

    fn register_cloud_provider_listener(self: &Arc<Self>) -> Result<(), ServiceError> {
        let storage = CloudMediaProviderState::get_local_service().ok_or(ServiceError::Incomplete(
            "StorageManagerInternal LocalService"))?;
        storage.register_cloud_provider_change_listener(Arc::new(
            JobCloudProviderListener(self.clone())))
            .map_err(ServiceError::CloudProvider)
    }

    fn register_phase_receivers(self: &Arc<Self>) -> Result<(), ServiceError> {
        // ContextImpl/LoadedApk reuses one dispatcher and Binder identity for these three
        // registerReceiverAsUser(ALL) calls. A failed later registration leaves earlier AMS
        // registration live, just as the original constructor-owned receiver does.
        let object = NativeBroadcastReceiverObject::new(Box::new(JobPhaseReceiver(self.clone())));
        let receiver = self.activity_thread.broadcast_receiver_in_context(
            &self.context, &object, None).map_err(ServiceError::Receiver)?;
        let mut package_filter = IntentFilter::default();
        for action in ["android.intent.action.PACKAGE_FULLY_REMOVED",
            "android.intent.action.PACKAGE_ADDED", "android.intent.action.PACKAGE_CHANGED",
            "android.intent.action.PACKAGE_RESTARTED",
            "android.intent.action.QUERY_PACKAGE_RESTART"] {
            package_filter.add_action(action);
        }
        package_filter.add_data_scheme("package");
        receiver.register_filter(ReceiverRegistrationSpec {
            filter: package_filter, package_name: self.context.package_name(),
            feature_id: None, receiver_id: None, required_permission: None,
            user_id: -1, flags: 0,
        }).map_err(ServiceError::Receiver)?;
        let mut uid_filter = IntentFilter::default();
        uid_filter.add_action("android.intent.action.UID_REMOVED");
        receiver.register_filter(ReceiverRegistrationSpec {
            filter: uid_filter, package_name: self.context.package_name(),
            feature_id: None, receiver_id: None, required_permission: None,
            user_id: -1, flags: 0,
        }).map_err(ServiceError::Receiver)?;
        let mut user_filter = IntentFilter::default();
        user_filter.add_action("android.intent.action.USER_REMOVED");
        user_filter.add_action("android.intent.action.USER_ADDED");
        receiver.register_filter(ReceiverRegistrationSpec {
            filter: user_filter, package_name: self.context.package_name(),
            feature_id: None, receiver_id: None, required_permission: None,
            user_id: -1, flags: 0,
        }).map_err(ServiceError::Receiver)?;
        *self._phase_receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(receiver);
        Ok(())
    }

    fn register_phase_uid_observer(self: &Arc<Self>) -> Result<(), ServiceError> {
        let observer = RawUidObserver::new(Arc::new(JobUidObserver(self.clone())));
        // PROCSTATE | GONE | IDLE | ACTIVE; PROCESS_STATE_UNKNOWN and null package.
        let registered = observer.register(1 | 2 | 4 | 8, -1, None);
        *self._uid_observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(observer);
        match registered {
            Ok(()) => Ok(()),
            Err(RawUidObserverRegistrationError::Transaction(error))
                if error.local_exception().is_none() && error.is_remote_transport_failure() =>
                    Ok(()),
            Err(error) => Err(ServiceError::Dependency(format!(
                "JobScheduler registerUidObserver: {error}"))),
        }
    }

    fn cancel_jobs_for_nonexistent_users(&self) -> Result<(), ServiceError> {
        let users = UserManagerInternal::get().ok_or(ServiceError::Incomplete(
            "UserManagerInternal LocalService at phase 500"))?.user_ids()
            .map_err(ServiceError::PhaseBinder)?;
        let users = users.into_iter().map(|user| i32::try_from(user).map_err(|_|
            ServiceError::Dependency(format!("UserManagerInternal invalid user {user}"))))
            .collect::<Result<Vec<_>, _>>()?;
        let _lock = self.m_lock.enter();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &mut state.store {
            Load::Loaded(store) => { store.remove_unlisted_users(&users); Ok(()) },
            Load::Failed(error) => Err(ServiceError::Store(error.to_string())),
            Load::Loading => Err(ServiceError::Order("phase 480 JobStore load")),
        }
    }

    fn register_thermal_restriction(self: &Arc<Self>) -> Result<(), ServiceError> {
        let power = self.context.power_manager().map_err(ServiceError::PhaseBinder)?
            .ok_or(ServiceError::Incomplete("ThermalStatusRestriction PowerManager"))?;
        let listener: Arc<dyn OnThermalStatusChangedListener> =
            Arc::new(JobThermalListener(self.clone()));
        power.add_thermal_status_listener(listener.clone())
            .map_err(ServiceError::ThermalListener)?;
        *self._thermal_power.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(power);
        *self._thermal_listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(listener);
        Ok(())
    }

    fn on_phase_broadcast(&self, delivery: &BroadcastDelivery) -> Result<(), ServiceError> {
        match delivery.intent.action.as_deref() {
            Some("android.intent.action.PACKAGE_CHANGED") => self.on_package_changed(delivery),
            Some("android.intent.action.PACKAGE_FULLY_REMOVED"
                | "android.intent.action.PACKAGE_ADDED"
                | "android.intent.action.PACKAGE_RESTARTED"
                | "android.intent.action.QUERY_PACKAGE_RESTART"
                | "android.intent.action.UID_REMOVED"
                | "android.intent.action.USER_REMOVED"
                | "android.intent.action.USER_ADDED") => Err(ServiceError::Incomplete(
                    "phase-500 Job package/UID/user broadcast cancellation and cache callbacks")),
            _ => Ok(()),
        }
    }

    pub(crate) fn has_permission(&self, permission: &'static str, uid: u32, pid: i32)
        -> Result<bool, CallbackFailure> {
        let mut cache = self.permission_cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let permissions = cache.entry(uid).or_default();
        if let Some(granted) = permissions.get(&(pid, permission)) {
            return Ok(*granted);
        }
        let granted = self.caller_source.check_permission(permission, uid, pid)?;
        permissions.insert((pid, permission), granted);
        Ok(granted)
    }

    fn on_package_changed(&self, delivery: &BroadcastDelivery) -> Result<(), ServiceError> {
        let intent = &delivery.intent;
        let uid = intent.extra_uid.unwrap_or(-1);
        self.permission_cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&(uid as u32));
        let package = intent.data.scheme_specific_part.as_deref();
        let Some(package) = package.filter(|_| uid != -1) else {
            native_log_output::warning(native_log_output::SYSTEM, "JobScheduler",
                &format!("PACKAGE_CHANGED for {} / uid {uid}", package.unwrap_or("null")));
            return Ok(());
        };
        let Some(components) = intent.extra_changed_component_name_list.as_ref().and_then(Option::as_deref)
        else { return Ok(()); };
        if components.iter().any(|component| component.as_deref() == Some(package)) {
            let manager = NativePackageClient::connect().map_err(ServiceError::Package)?
                .ok_or(ServiceError::Order("AppGlobals PackageManager before PACKAGE_CHANGED"))?;
            match manager.application_enabled_setting(package, uid / 100_000) {
                Ok(2 | 3) => {
                    let _guard = self.m_lock.enter();
                    self.cancel_jobs_for_disabled_package_locked(package, uid)?;
                }
                Ok(_) => {}
                // A package can be uninstalled before this queued change reaches the receiver.
                Err(error) if error.exception_code() == binder::ExceptionCode::ILLEGAL_ARGUMENT
                    || native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {}
                Err(error) => return Err(ServiceError::Package(error)),
            }
        }
        let _guard = self.m_lock.enter();
        let controllers = self.controllers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        for controller in controllers.iter().rev() {
            controller.reevaluate_uid(uid)?;
        }
        Ok(())
    }

    fn send_job_message(self: &Arc<Self>, message: JobMessage) -> Result<(), ServiceError> {
        let what = message.what();
        let handler = self._handler.typed(Arc::new(JobDispatcher(self.clone())));
        match handler.send(message, MessageOptions { what, ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(ServiceError::Original(error)),
            Err(error) => Err(ServiceError::Original(CallbackFailure::new(error))),
        }
    }

    /// StateChangedListener.onRunJobNow posts the same JobStatus reference for Handler
    /// reevaluation; it does not enqueue the job directly on the alarm callback thread.
    pub(crate) fn post_individual_job_check(self: &Arc<Self>, job: StoredJob)
        -> Result<(), ServiceError> {
        self.send_job_message(JobMessage::CheckIndividual(Box::new(job)))
    }

    fn handle_job_message(&self, message: JobMessage) -> Result<(), ServiceError> {
        let _lock = self.m_lock.enter();
        if !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .ready_to_rock { return Ok(()); }
        match message {
            JobMessage::CheckIndividual(job) => {
                if self.is_ready_to_be_executed(&job, true)? {
                    self.job_package_tracker.note_pending(&job);
                    self.pending_queue.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).add((*job).clone());
                }
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .media_changed_jobs.remove(&(Arc::as_ptr(&job.runtime) as usize));
                self.maybe_run_pending_jobs()
            },
            JobMessage::CheckJob => self.check_restored_jobs(false),
            JobMessage::CheckJobGreedy => self.check_restored_jobs(true),
            JobMessage::UidState { uid, process_state, capability } => {
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .uid_proc_states.insert(uid, process_state);
                let _event = capability;
                Err(ServiceError::Incomplete("MSG_UID_STATE_CHANGED JobStatus/Controller callbacks"))
            },
            JobMessage::UidGone { uid, disabled } => {
                // MSG_UID_GONE first runs updateUidState(CACHED_EMPTY, NONE), then optional
                // cancellation and DeviceIdleJobsController.setUidActiveLocked(false).
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .uid_proc_states.insert(uid, 19);
                let _event = disabled;
                Err(ServiceError::Incomplete("MSG_UID_GONE bias/controller, cancellation and DeviceIdle"))
            },
            JobMessage::UidIdle { uid, disabled } => {
                let _event = (uid, disabled);
                Err(ServiceError::Incomplete("MSG_UID_IDLE cancellation and DeviceIdle"))
            },
            JobMessage::UidActive { uid } => {
                let _event = uid;
                Err(ServiceError::Incomplete("MSG_UID_ACTIVE DeviceIdleJobsController update"))
            },
        }
    }

    /// The boot Handler evaluates the same JobSet and updates the original pending queue.
    /// A nonempty queue continues into ConcurrencyManager even with no running context yet.
    fn check_restored_jobs(&self, greedy: bool) -> Result<(), ServiceError> {
        let queue_all = greedy || self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).reported_active;
        if queue_all { self._handler.remove_messages(3); self._handler.remove_messages(2); }
        self._handler.remove_messages(1);
        self._handler.remove_messages(8);
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .media_changed_jobs.clear();
        self.clear_pending_job_queue();
        self._concurrency_manager.stop_non_ready_active_jobs(self)?;
        let constants = self.job_constants.values();
        let mut ready_jobs = Vec::new();
        let mut force_batched_count = 0;
        let mut unbatched_count = 0;
        for job in self.all_jobs()? {
            if self.is_ready_to_be_executed(&job, queue_all)? {
                if !queue_all {
                    let (package, _) = job.info.service().ok_or(ServiceError::Order(
                        "JobStatus service before app-start-mode check"))?;
                    if self._activity_manager.is_app_start_mode_disabled(
                        job.key.calling_uid, &package)
                        .map_err(ServiceError::ConcurrencyBinder)? { continue; }
                    if self.should_force_batch(&job, &constants)? {
                        force_batched_count += 1;
                        let mut runtime = job.runtime.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        let runtime = runtime.as_mut().ok_or(ServiceError::Order(
                            "JobStatus runtime before batching"))?;
                        if runtime.first_force_batched_time == 0 {
                            runtime.first_force_batched_time =
                                native_system_clock_client::elapsed_realtime();
                        }
                    } else { unbatched_count += 1; }
                }
                ready_jobs.push(job);
            }
        }
        if queue_all || unbatched_count > 0
            || force_batched_count >= constants.min_ready_non_active_jobs_count {
            for job in ready_jobs.iter().rev() { self.job_package_tracker.note_pending(job); }
            self.pending_queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .add_all(&ready_jobs);
        } else if !ready_jobs.is_empty() {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for job in &ready_jobs {
                state.pending_reason_cache.insert(job.key.clone(), 13);
            }
        }
        self.maybe_run_pending_jobs()
    }

    fn clear_pending_job_queue(&self) {
        let old = {
            let mut pending = self.pending_queue.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            pending.reset_iterator();
            let mut jobs = Vec::new();
            while let Some(job) = pending.next() { jobs.push(job); }
            pending.clear();
            jobs
        };
        for job in old { self.job_package_tracker.note_nonpending(&job); }
    }

    fn should_force_batch(&self, job: &StoredJob,
        constants: &crate::native_job_store::constants::ConstantsValues) -> Result<bool, ServiceError> {
        let fields = job.info.fields();
        let runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order("JobStatus runtime before batching"))?.clone();
        let expedited = fields.flags & (1 << 4) != 0
            && runtime.expedited_quota_approved && runtime.expedited_tare_approved;
        let user_initiated = fields.flags & (1 << 5) != 0
            && job.internal_flags & ((1 << 1) | (1 << 2)) == 0;
        if expedited || user_initiated { return Ok(false); }
        let bucket = self.effective_standby_bucket(job)?;
        if bucket == 5 { return Ok(true); }
        if fields.flags & 4 != 0 {
            return Err(ServiceError::Incomplete(
                "PrefetchController next estimated launch time for ready batching"));
        }
        if runtime.num_failures.wrapping_add(runtime.num_system_stops) > 0 {
            return Ok(false);
        }
        let elapsed = native_system_clock_client::elapsed_realtime();
        let expired = runtime.first_force_batched_time > 0
            && elapsed - runtime.first_force_batched_time
                >= constants.max_non_active_job_batch_delay_ms;
        Ok(constants.min_ready_non_active_jobs_count > 1 && bucket != 0 && bucket != 6
            && !expired)
    }

    pub(crate) fn maybe_run_pending_jobs(&self) -> Result<(), ServiceError> {
        self._concurrency_manager.assign_jobs_to_contexts(self)?;
        self.report_active()
    }

    fn report_active(&self) -> Result<(), ServiceError> {
        let active = self.pending_queue.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).size() > 0
            || self._concurrency_manager.has_non_doze_running_jobs();
        let changed = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.reported_active == active { false }
            else { state.reported_active = active; true }
        };
        if changed {
            let device_idle = self._phase_device_idle.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(device_idle) = device_idle {
                device_idle.set_jobs_active(active).map_err(ServiceError::DeviceIdle)?;
            }
        }
        Ok(())
    }

    pub(crate) fn pending_queue_size(&self) -> usize {
        self.pending_queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner).size()
    }

    /// PendingJobQueue's iterator is stateful. Copy its current priority order while mLock is
    /// held, then let ConcurrencyManager make callbacks without retaining its Rust mutex.
    /// The same diagnostic execution exclusion also retires any queued reference before
    /// assignment/completion selection. This balances pending accounting, not JobStore removal,
    /// cancel, retry, bind, onStart or completion of the unexecuted job.
    pub(crate) fn pending_jobs_in_order(&self) -> Vec<StoredJob> {
        let mut queue = self.pending_queue.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        queue.reset_iterator();
        let mut jobs = Vec::new();
        let mut deferred = Vec::new();
        while let Some(job) = queue.next() {
            if self.permission_maintenance_deferred_for_core_diagnostic(&job) {
                deferred.push(job);
            } else { jobs.push(job); }
        }
        deferred.retain(|job| queue.remove(job));
        drop(queue);
        for job in deferred { self.job_package_tracker.note_nonpending(&job); }
        jobs
    }

    /// The original startJobLocked removes the pending reference only after the bind attempt,
    /// then balances JobPackageTracker iff the queue really contained that object.
    pub(crate) fn remove_pending_after_start(&self, job: &StoredJob) {
        let removed = self.pending_queue.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).remove(job);
        if removed { self.job_package_tracker.note_nonpending(job); }
    }

    pub(crate) fn reset_pending_reason_cache(&self, job: &StoredJob) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_reason_cache.remove(&job.key);
    }

    pub(crate) fn note_concurrency(&self, total: i32, foreground: i32) {
        self.job_package_tracker.note_concurrency(total, foreground);
    }

    pub(crate) fn controllers_for_execution(&self)
        -> Result<Vec<StateController>, ServiceError> {
        let controllers = self.controllers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if controllers.len() != 13 {
            return Err(ServiceError::Incomplete("JCM full mControllers execution table"));
        }
        Ok(controllers)
    }

    pub(crate) fn touch_job(&self, job: &StoredJob) -> Result<(), ServiceError> {
        if job.info.fields().persisted { self.schedule_write(Some(job.key.calling_uid)) }
        else { Ok(()) }
    }

    fn source_uid_for_reschedule(&self, job: &StoredJob) -> Result<i32, ServiceError> {
        match (job.source_package.as_deref(), job.source_user_id) {
            (Some(package), user) if user >= 0 => self.source_packages
                .package_uid(package, user).map_err(|error| ServiceError::Store(error.to_string())),
            _ => Ok(-1),
        }
    }

    fn stop_tracking_completed(&self, job: &StoredJob, incoming: Option<&StoredJob>,
        remove_persisted: bool) -> Result<bool, ServiceError> {
        // Restored JobStore records have no pending/executing JobWorkItems or ClipData grants;
        // a later enqueue/ClipData producer must populate and transfer those original fields.
        let _ = incoming;
        self.reset_pending_reason_cache(job);
        let removed = {
            let mut state = self.state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match &mut state.store {
                Load::Loaded(store) => store.remove_identity(job).is_some(),
                Load::Failed(error) => return Err(ServiceError::Store(error.to_string())),
                Load::Loading => return Err(ServiceError::Order("JobStore async load")),
            }
        };
        if !removed { log::warn!("Job didn't exist in JobStore: {}", job.key.job_id); }
        if removed && remove_persisted && job.info.fields().persisted {
            self.schedule_write(Some(job.key.calling_uid))?;
        }
        if self.ready_to_rock() {
            for controller in self.controllers_for_execution()? {
                controller.stop_job(job)?;
            }
        }
        Ok(removed)
    }

    fn start_tracking_rescheduled(&self, job: StoredJob,
        previous: &StoredJob) -> Result<(), ServiceError> {
        self.start_tracking_job(job, Some(previous))
    }

    fn start_tracking_job(&self, job: StoredJob,
        previous: Option<&StoredJob>) -> Result<(), ServiceError> {
        if !*job.prepared.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            native_log_wtf::wtf_message(native_log_wtf::SYSTEM, "JobScheduler",
                "Not yet prepared when started tracking")
                .map_err(|error| ServiceError::Original(error.into_callback_failure()))?;
        }
        let now = native_system_clock_client::elapsed_realtime();
        job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or(ServiceError::Order("JobStatus runtime before tracking"))?
            .enqueue_time = now;
        {
            let mut state = self.state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match &mut state.store {
                Load::Loaded(store) => { store.replace(job.clone()); },
                Load::Failed(error) => return Err(ServiceError::Store(error.to_string())),
                Load::Loading => return Err(ServiceError::Order("JobStore async load")),
            }
            state.pending_reason_cache.remove(&job.key);
        }
        if job.info.fields().persisted { self.schedule_write(Some(job.key.calling_uid))?; }
        if self.ready_to_rock() {
            for controller in self.controllers_for_execution()? {
                // startTrackingJobLocked calls maybeStopTracking(newJob, null) first when
                // lastJob is non-null, then maybeStartTracking(newJob, lastJob).
                if previous.is_some() { controller.stop_job(&job)?; }
                controller.track_job(self, &job)?;
            }
        }
        Ok(())
    }

    fn reschedule_for_failure(&self, job: &StoredJob, stop_reason: i32,
        internal_stop_reason: i32) -> Result<Option<StoredJob>, ServiceError> {
        let previous = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order("JobStatus runtime before failed reschedule"))?
            .clone();
        let user_visible = job.info.fields().flags & (1 << 5) != 0
            && job.internal_flags & ((1 << 1) | (1 << 2)) == 0
            || previous.started_as_user_initiated_job;
        if internal_stop_reason == 11 && user_visible { return Ok(None); }
        let fields = job.info.fields();
        let constants = self.job_constants.values();
        let now = native_system_clock_client::elapsed_realtime();
        let wall = SystemTime::now().duration_since(UNIX_EPOCH)
            .unwrap_or_default().as_millis() as i64;
        let (failures, system_stops) = if internal_stop_reason == 10
            || internal_stop_reason == 3 || internal_stop_reason == 12
            || stop_reason == 13 {
            (previous.num_failures.wrapping_add(1), previous.num_system_stops)
        } else {
            (previous.num_failures, previous.num_system_stops.wrapping_add(1))
        };
        let attempts = failures.wrapping_add(system_stops
            / constants.system_stop_to_failure_ratio);
        let earliest = if attempts == 0 { 0 } else {
            let delay = if fields.backoff_policy == 0 {
                fields.initial_backoff.max(constants.min_linear_backoff_time_ms)
                    .wrapping_mul(i64::from(attempts))
            } else {
                let backoff = fields.initial_backoff.max(constants.min_exp_backoff_time_ms);
                ((backoff as f64) * 2_f64.powi(attempts.wrapping_sub(1))) as i64
            };
            now.wrapping_add(delay.min(5 * 60 * 60 * 1000))
        };
        let mut internal_flags = job.internal_flags;
        if stop_reason == 13 { internal_flags |= 1 << 1; }
        let cumulative = *job.cumulative_execution_time.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if cumulative >= constants.runtime_cumulative_ui_limit_ms
            && fields.flags & (1 << 5) != 0 && internal_flags & ((1 << 1) | (1 << 2)) == 0 {
            internal_flags |= 1 << 2;
        }
        let original_latest = if fields.periodic { job.original_latest_elapsed }
            else { i64::MAX };
        let source_uid = self.source_uid_for_reschedule(job)?;
        let rescheduled = job.rescheduled(RescheduleSpec {
            earliest, latest: i64::MAX, original_latest, failures, system_stops,
            last_success: job.last_successful_run_time, last_failed: wall,
            cumulative, internal_flags,
        }, source_uid).map_err(|error| match error.original_failure() {
            Some(original) => ServiceError::Original(original),
            None => ServiceError::Store(error.to_string()),
        })?;
        for controller in self.controllers_for_execution()? {
            controller.reschedule_for_failure(job)?;
        }
        Ok(Some(rescheduled))
    }

    fn reschedule_periodic(&self, job: &StoredJob) -> Result<StoredJob, ServiceError> {
        let fields = job.info.fields();
        let now = native_system_clock_client::elapsed_realtime();
        let wall = SystemTime::now().duration_since(UNIX_EPOCH)
            .unwrap_or_default().as_millis() as i64;
        let period = fields.interval.clamp(900_000, 365 * 24 * 60 * 60 * 1000);
        let flex = fields.flex.clamp(300_000, period);
        let mut original_latest = job.original_latest_elapsed;
        if original_latest < 0 || original_latest == i64::MAX {
            log::error!("Invalid periodic original latest: {original_latest}");
            original_latest = now;
        }
        let diff = now.wrapping_sub(original_latest).wrapping_abs();
        let mut buffer = 0;
        let latest = if now > original_latest {
            let mut windows = diff / period + 1;
            if period != flex && period - flex - (diff % period) <= flex / 6 {
                windows += 1;
            }
            original_latest.wrapping_add(period.wrapping_mul(windows))
        } else {
            if diff < 30 * 60 * 1000 && diff < period / 6 {
                buffer = (30 * 60 * 1000).min(period / 6 - diff);
            }
            original_latest.wrapping_add(period)
        };
        let (earliest, latest) = if latest < now {
            log::error!("Periodic latest runtime was in the past: {latest}");
            (now.wrapping_add(period).wrapping_sub(flex), now.wrapping_add(period))
        } else {
            (latest.wrapping_sub(flex.min(period - buffer)), latest)
        };
        let source_uid = self.source_uid_for_reschedule(job)?;
        job.rescheduled(RescheduleSpec {
            earliest, latest, original_latest: latest, failures: 0, system_stops: 0,
            last_success: wall, last_failed: job.last_failed_run_time,
            cumulative: 0, internal_flags: job.internal_flags,
        }, source_uid).map_err(|error| match error.original_failure() {
            Some(original) => ServiceError::Original(original),
            None => ServiceError::Store(error.to_string()),
        })
    }

    /// Called by JobServiceContext after its Binder/service/WakeLock cleanup and before JCM
    /// returns the context to the idle pool. The same JobStore identity decides whether an
    /// app-scheduled replacement survives the old execution's callback.
    pub(crate) fn on_job_completed(self: &Arc<Self>, job: &StoredJob, stop_reason: i32,
        internal_stop_reason: i32, needs_reschedule: bool) -> Result<(), ServiceError> {
        let _lock = self.m_lock.enter();
        let now = native_system_clock_client::elapsed_realtime();
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = state.last_completed_index;
            state.last_completed_jobs[index] = Some(job.clone());
            state.last_completed_time[index] = now;
            state.last_completed_index = (index + 1) % 20;
        }
        // The original callback has no cleanup finally: an exception here cuts off
        // unprepare, replacement tracking and reportActive at this exact point.
        self.maybe_process_buggy_job(job, internal_stop_reason)?;
        if internal_stop_reason == 7 || internal_stop_reason == 8 {
            job.unprepare();
            return self.report_active();
        }
        let rescheduled = if needs_reschedule {
            self.reschedule_for_failure(job, stop_reason, internal_stop_reason)?
        } else { None };
        if let Some(rescheduled) = &rescheduled {
            let user_initiated = rescheduled.info.fields().flags & (1 << 5) != 0
                && rescheduled.internal_flags & ((1 << 1) | (1 << 2)) == 0;
            if !user_initiated && (internal_stop_reason == 3 || internal_stop_reason == 2) {
                let mut runtime = rescheduled.runtime.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let runtime = runtime.as_mut().ok_or(ServiceError::Order(
                    "JobStatus runtime before failure deferral"))?;
                runtime.dynamic |= crate::native_job_store::job_status::DEVICE_NOT_DOZING
                    | crate::native_job_store::job_status::BACKGROUND_NOT_RESTRICTED;
                runtime.ready_dynamic = runtime.dynamic != 0
                    && runtime.dynamic == (runtime.satisfied & runtime.dynamic);
            }
        }
        let removed = self.stop_tracking_completed(job, rescheduled.as_ref(),
            !job.info.fields().periodic)?;
        if !removed {
            let replacement = self.with_loaded(|store| store.job(&job.key).cloned())?;
            if let Some(replacement) = replacement {
                return self.send_job_message(JobMessage::CheckIndividual(Box::new(replacement)));
            }
            return Ok(());
        }
        let replacement_result = if let Some(rescheduled) = rescheduled {
            rescheduled.prepare();
            self.start_tracking_rescheduled(rescheduled, job)
        } else if job.info.fields().periodic {
            self.reschedule_periodic(job).and_then(|periodic| {
                periodic.prepare();
                self.start_tracking_rescheduled(periodic, job)
            })
        } else { Ok(()) };
        replacement_result?;
        job.unprepare();
        self.report_active()
    }

    fn maybe_process_buggy_job(&self, job: &StoredJob,
        internal_stop_reason: i32) -> Result<(), ServiceError> {
        let runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order("JobStatus runtime before timeout quota"))?
            .clone();
        let constants = self.job_constants.values();
        let timed_out = if internal_stop_reason == 3 { true }
            else if runtime.made_active <= 0 { false }
            else {
                let duration = (native_handler_runtime::uptime_millis() as i64)
                    .wrapping_sub(runtime.made_active);
                duration >= if runtime.started_as_user_initiated_job {
                    constants.runtime_min_ui_guarantee_ms
                } else if runtime.started_as_expedited_job {
                    constants.runtime_min_ej_guarantee_ms
                } else { constants.runtime_min_guarantee_ms }
            };
        let (service_package, _) = job.info.service().ok_or(ServiceError::Order(
            "JobStatus service before timeout blame"))?;
        if timed_out {
            let blame_source = job.key.calling_uid.rem_euclid(100_000) < 10_000;
            let user = if blame_source { job.source_user_id }
                else { job.key.calling_uid / 100_000 };
            let package = if blame_source {
                job.source_package.as_deref().ok_or(ServiceError::Order(
                    "JobStatus source package before timeout blame"))?
            } else { &service_package };
            let tag = if runtime.started_as_user_initiated_job { "timeout-uij" }
                else if runtime.started_as_expedited_job { "timeout-ej" }
                else { "timeout-reg" };
            self._quota_tracker.note_event(user, package, Some(tag))
                .map_err(|error| ServiceError::Quota(error.to_string()))?;
            if !self._quota_tracker.note_event(user, package, Some("timeout-total"))
                .map_err(|error| ServiceError::Quota(error.to_string()))? {
                return Err(ServiceError::Incomplete(
                    "AppStandbyInternal.restrictApp after Job timeout quota"));
            }
        }
        if internal_stop_reason == 12 {
            let user = job.key.calling_uid / 100_000;
            if !self._quota_tracker.note_event(user, &service_package, Some("anr"))
                .map_err(|error| ServiceError::Quota(error.to_string()))? {
                return Err(ServiceError::Incomplete(
                    "AppStandbyInternal.restrictApp after Job ANR quota"));
            }
        }
        Ok(())
    }

    pub(crate) fn ready_to_execute_running(&self, job: &StoredJob)
        -> Result<bool, ServiceError> {
        self.is_ready_to_be_executed(job, false)
    }

    fn is_ready_to_be_executed(&self, job: &StoredJob, reject_active: bool)
        -> Result<bool, ServiceError> {
        let requested_ej = job.info.fields().flags & (1 << 4) != 0;
        let ready = self.job_status_ready(job, requested_ej)?;
        let ready = if ready { true } else {
            let controllers = self.controllers.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            for controller in controllers.iter().rev() { controller.evaluate_state(job)?; }
            self.job_status_ready(job, requested_ej)?
        };
        if !ready { return Ok(false); }
        // Java evaluates all three facts before testing their conjunction.
        let exists = self.with_loaded(|store| store.contains_job(job))?;
        let (user_started, backing_up) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let source_started = state.started_users.contains(&job.source_user_id);
            (source_started && (job.source_user_id == job.key.calling_uid / 100_000
                || state.started_users.contains(&(job.key.calling_uid / 100_000))),
                state.backing_up_uids.contains(&job.source_uid))
        };
        if !exists || !user_started || backing_up { return Ok(false); }
        if self.is_thermally_restricted(job)? { return Ok(false); }
        let pending = self.pending_queue.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).contains(job);
        if pending || (reject_active && self._concurrency_manager.is_job_running(job)) {
            return Ok(false);
        }
        let process = job.service_process_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(process) = process else { return Ok(false); };
        let usable = !self._activity_manager.is_app_bad(Some(&process), job.key.calling_uid);
        // Preserve every original controller/existence/user/backup/restriction/component
        // evaluation first. This diagnostic declines execution, not the underlying job facts.
        Ok(usable && !self.permission_maintenance_deferred_for_core_diagnostic(job))
    }

    /// StateController.wouldBeReadyWithConstraintLocked probes JobStatus first, then checks
    /// the live JobSet/user/backup/restriction/component conditions. Pending or active status
    /// is deliberately excluded from this controller scheduling question.
    pub(crate) fn would_be_ready_with_constraint(&self, job: &StoredJob, bit: u32)
        -> Result<bool, ServiceError> {
        let requested_ej = job.info.fields().flags & (1 << 4) != 0;
        let runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order("JobStatus runtime before readiness probe"))?
            .clone();
        if !runtime.would_be_ready_gate(bit, requested_ej) { return Ok(false); }
        let bucket = self.effective_standby_bucket(job)?;
        let process = job.service_process_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
        if !runtime.would_be_ready_with(bit, process, bucket, requested_ej) {
            return Ok(false);
        }
        let exists = self.with_loaded(|store| store.contains_job(job))?;
        let (started, backing_up) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let calling_user = job.key.calling_uid / 100_000;
            (state.started_users.contains(&job.source_user_id)
                && (job.source_user_id == calling_user
                    || state.started_users.contains(&calling_user)),
                state.backing_up_uids.contains(&job.source_uid))
        };
        if !exists || !started || backing_up { return Ok(false); }
        if self.is_thermally_restricted(job)? { return Ok(false); }
        let process = job.service_process_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        Ok(process.as_deref().map_or(false, |name|
            !self._activity_manager.is_app_bad(Some(name), job.key.calling_uid)))
    }

    fn job_status_ready(&self, job: &StoredJob, requested_ej: bool)
        -> Result<bool, ServiceError> {
        let runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order("JobStatus runtime before readiness"))?.clone();
        if !runtime.ready_gate(requested_ej) { return Ok(false); }
        let bucket = self.effective_standby_bucket(job)?;
        let process = job.service_process_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
        Ok(runtime.is_ready(process, bucket, requested_ej))
    }

    pub(crate) fn job_status_ready_for_controller(&self, job: &StoredJob)
        -> Result<bool, ServiceError> {
        self.job_status_ready(job, job.info.fields().flags & (1 << 4) != 0)
    }

    fn is_thermally_restricted(&self, job: &StoredJob) -> Result<bool, ServiceError> {
        let status = self.thermal_status.load(Ordering::SeqCst);
        if status >= 3 { return Ok(true); }
        let fields = job.info.fields();
        let ui_requested = fields.flags & (1 << 5) != 0;
        let demoted = job.internal_flags & (1 << 1) != 0
            || (ui_requested && job.internal_flags & (1 << 2) != 0);
        let priority = if demoted { fields.priority.min(400) } else { fields.priority };
        let runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let runtime = runtime.as_ref().ok_or(ServiceError::Order(
            "JobStatus runtime before thermal restriction"))?;
        let expedited = fields.flags & (1 << 4) != 0
            && runtime.expedited_quota_approved && runtime.expedited_tare_approved;
        let user_initiated = ui_requested && !demoted;
        if status >= 2 {
            if user_initiated { return Ok(false); }
            if expedited { return Ok(false); }
            return Ok(priority != 400 || !self._concurrency_manager.is_job_running(job));
        }
        Ok(status >= 1 && (priority == 100
            || (priority == 200 && !self._concurrency_manager.is_job_running(job))))
    }

    pub(crate) fn running_job_restricted(&self, job: &StoredJob)
        -> Result<bool, ServiceError> {
        if self.evaluate_job_bias(job) >= 30 { return Ok(false); }
        self.is_thermally_restricted(job)
    }

    /// JobPackageTracker adjustment is read while the original service mLock is held, so
    /// recently pending jobs can lower the bias before WorkCountTracker classifies them.
    pub(crate) fn evaluate_job_bias(&self, job: &StoredJob) -> i32 {
        let base = job.info.fields().bias;
        let selected = if base >= 30 { base } else {
            let bias = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .uid_bias_overrides.get(&job.source_uid).copied().unwrap_or(0);
            if bias == 0 { base } else { bias }
        };
        if selected >= 40 { return selected; }
        let factor = self.job_package_tracker.load_factor(job);
        let constants = self.job_constants.values();
        if factor >= constants.heavy_use_factor { selected - 80 }
        else if factor >= constants.moderate_use_factor { selected - 40 }
        else { selected }
    }

    fn on_thermal_status_changed(self: &Arc<Self>, status: i32)
        -> Result<(), ServiceError> {
        let before = self.thermal_status.swap(status, Ordering::SeqCst);
        let significant = (1..=3).contains(&status) || (before >= 1 && status < 1)
            || (before < 3 && status > 3);
        if significant {
            self.send_job_message(JobMessage::CheckJob)?;
            if before < status && self.ready_to_rock() {
                return Err(ServiceError::Incomplete(
                    "ThermalStatusRestriction stop overtime running JobServiceContext"));
            }
        }
        Ok(())
    }

    /// Returns the original pre-clear caller checks; an unavailable authority is an error.
    pub fn caller_source(&self) -> &dyn JobSchedulerCallerSource {
        self.caller_source.as_ref()
    }

    /// Original SystemService.onStart publishes the Binder service before phase 480.
    pub fn on_start(self: &Arc<Self>) -> Result<(), ServiceError> {
        native_framework::native_framework_service_manager::add_service("jobscheduler",
            binder_service::new_binder(self.clone()))
            .map_err(|error| ServiceError::Publication(error.to_string()))
    }

    /// Original phase 480 waits for the JobStore load latch before phase 500 can proceed.
    pub fn on_phase_480(&self) -> Result<(), ServiceError> {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        while matches!(state.store, Load::Loading) {
            state = self.load_done.wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        match &state.store {
            Load::Loaded(_) => { state.phase_480_complete = true; Ok(()) },
            Load::Failed(error) => Err(ServiceError::Store(error.to_string())),
            Load::Loading => unreachable!(),
        }
    }

    /// Original phase-500 ordering, including all three registrations of the same receiver.
    pub fn on_phase_500(self: &Arc<Self>) -> Result<(), ServiceError> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.phase_480_complete { return Err(ServiceError::Order("phase 480")); }
        drop(state);
        self.phase_500_prefix_before_storage()?;
        self.register_cloud_provider_listener()?;
        self.register_phase_receivers()?;
        self.register_phase_uid_observer()?;
        self._concurrency_manager.on_system_ready(&self.context, &self.activity_thread)?;
        self.cancel_jobs_for_nonexistent_users()?;
        self.register_thermal_restriction()?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .phase_500_complete = true;
        Ok(())
    }

    /// Original phase 600 marks mReadyToRock before the LocalService lookup and context pool,
    /// then tracks each recovered JobStatus through all thirteen controllers before MSG_CHECK_JOB.
    pub fn on_phase_600(self: &Arc<Self>) -> Result<(), ServiceError> {
        let _lock = self.m_lock.enter();
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !state.phase_500_complete { return Err(ServiceError::Order("phase 500")); }
            state.ready_to_rock = true;
        }
        *self._phase_device_idle.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            DeviceIdleInternal::get();
        self._concurrency_manager.on_third_party_apps_can_start(self,
            &self.job_package_tracker)?;
        let controllers = self.controllers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if controllers.len() != 13 {
            return Err(ServiceError::Incomplete("phase-600 full mControllers table"));
        }
        for job in self.all_jobs()? {
            for controller in &controllers { controller.track_job(self, &job)?; }
        }
        self.send_job_message(JobMessage::CheckJob)?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            ._phase_600_complete = true;
        Ok(())
    }

    /// SystemService.onUserStarting appends under mLock but does not post CHECK_JOB itself.
    pub fn on_user_starting(&self, user_id: i32) {
        let _lock = self.m_lock.enter();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.started_users.contains(&user_id) { state.started_users.push(user_id); }
    }

    /// SystemService.onUserStopping removes the user under mLock without an immediate check.
    pub fn on_user_stopping(&self, user_id: i32) {
        let _lock = self.m_lock.enter();
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .started_users.retain(|id| *id != user_id);
    }

    /// onUserCompletedEvent posts the same Handler check for starting/unlocked event bits.
    pub fn on_user_completed_event(self: &Arc<Self>, starting: bool, unlocked: bool)
        -> Result<(), ServiceError> {
        if starting || unlocked { self.send_job_message(JobMessage::CheckJob) }
        else { Ok(()) }
    }

    /// Original UID-scoped pending JobInfo query, guarded by the JobSet monitor.
    pub fn pending_jobs(&self, uid: i32, namespace: Option<&str>)
        -> Result<Vec<JobInfo>, ServiceError> {
        let _lock = self.m_lock.enter();
        self.with_loaded(|store| store.jobs_for_uid_namespace(uid, namespace))
    }

    /// JobSchedulerStub.getPendingJob holds the original mLock while matching the calling UID,
    /// sanitized namespace and job ID. Retain that JobStatus's JobInfo before dropping the lock;
    /// a local canonical asInterface call keeps this SAME JobInfo allocation.
    pub fn pending_job(&self, uid: i32, namespace: Option<&str>, job_id: i32)
        -> Result<Option<JobInfo>, ServiceError> {
        let _lock = self.m_lock.enter();
        let key = JobKey { calling_uid: uid, namespace: namespace.map(str::to_owned), job_id };
        self.with_loaded(|store| store.job(&key).map(|job| job.info.clone()))
    }

    /// Original JobSchedulerInternal system-owned job query for Sync attribution migration.
    pub fn system_scheduled_own_jobs(&self, namespace: Option<&str>)
        -> Result<Vec<JobInfo>, ServiceError> {
        self.with_loaded(|store| store.system_scheduled_own_jobs(namespace))
    }

    /// Returns a copy of JobStore's original first-load/last-save counters.
    pub fn persist_stats(&self) -> Result<PersistStats, ServiceError> {
        self.with_loaded(JobStore::stats)
    }

    /// Readiness is distinct from loaded persisted jobs and remains false until phase 600.
    pub fn ready_to_rock(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .ready_to_rock
    }

    fn with_loaded<T>(&self, read: impl FnOnce(&JobStore) -> T) -> Result<T, ServiceError> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &state.store {
            Load::Loaded(store) => Ok(read(store)),
            Load::Failed(error) => Err(ServiceError::Store(error.to_string())),
            Load::Loading => Err(ServiceError::Order("JobStore async load")),
        }
    }
}
