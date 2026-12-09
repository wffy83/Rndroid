// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! UsageStatsService's locked-user event and component-usage state. The original onStart
//! publication order is wired, but unreached Binder methods, registered receiver effects,
//! phase callbacks, and CE queries remain explicit gates; publication is not readiness.
#![allow(missing_docs)]

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[cfg(target_os = "android")]
use native_framework::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_file_output_stream as file_output;
#[cfg(not(native_services_image))]
use native_file_output_stream_client as file_output;
#[cfg(target_os = "android")]
use native_framework::native_activity_manager_framework_client;
#[cfg(target_os = "android")]
use native_framework::native_content_settings_client;
#[cfg(target_os = "android")]
use native_framework::native_intent;
#[cfg(target_os = "android")]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[cfg(not(native_services_image))]
extern crate self as native_usage_stats_service;
#[cfg(not(native_services_image))]
extern crate native_appstandby_networkpolicy;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod proto;
mod ce_proto_v5;
mod ce_database;
mod ce_migration;
mod ce_user;
mod binder_service;
mod on_start_receivers;
mod on_start_values;
mod unlock;
mod activity_events;

use native_atomic_file::{atomic_file_exists, fail_atomic_write, finish_atomic_write,
    open_atomic_read, start_atomic_write};
use native_framework::native_activity_thread_runtime::{NativeApplicationContext, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeContextAppOpsManager, NativeContextPackageManager,
    NativeContextUserManager, NativeSystemActivityThread, ReceiverRegistrationSpec};
use crate::native_appscheduling_thread::AppSchedulingModuleThread;
use crate::native_appstandby_networkpolicy::{AppIdleStateChangeListener,
    NativeAppStandbyNetworkPolicyOwner};
use native_activity_manager_framework_client::{RawUidObserver,
    RawUidObserverCallbacks, RawUidObserverRegistrationError};
use native_content_settings_client::{NativeAppStandbySettingsClient,
    NativeUsageStatsSettingsClient};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_intent::IntentFilter;
use native_framework::native_package_monitor::{PackageMonitorContext, PackageMonitorRegistration};
use on_start_receivers::{UidRemovedReceiver, UsagePackageMonitorReceiver,
    UserActionsReceiver};
use on_start_values::{standby_change_listener, AppTimeLimitController,
    BroadcastResponseStatsTracker};
use native_file_path_client::FilePath;
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher};
use native_system_clock_client::elapsed_realtime;
use native_system_time::current_time_millis;
use native_context_abi::StatusRef;
use native_framework::native_array_set;
use native_configuration::{wire::ConfigurationWire, Configuration};
use crate::native_usage_stats_internal_client::{EstimatedLaunchTimeChangedListener, UsageEventListener, UsageEvent};
mod event_reference;
use native_monitor_client::Monitor as ReentrantMonitor;
use native_package_manager_internal_client::PackageManagerInternal;
use native_framework::native_local_services::LocalService;
use crate::native_system_service::{SystemService, TargetUser, PHASE_BOOT_COMPLETED,
    PHASE_SYSTEM_SERVICES_READY};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::c_void;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex, MutexGuard, Once, Weak};

const TAG: &str = "UsageStatsService";
const FLUSH_INTERVAL: u64 = 20 * 60 * 1000;
const GLOBAL_FILE: &str = "globalcomponentusage";
const TIME_CHANGE_THRESHOLD_MILLIS: i64 = 2_000;
static TIME_CORRECTION_INITIALIZED: Once = Once::new();
static TIME_CORRECTION_ENABLED: AtomicBool = AtomicBool::new(true);
static DEBUG_RESPONSE_INITIALIZED: Once = Once::new();
static DEBUG_RESPONSE_STATS: AtomicBool = AtomicBool::new(false);
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
type SharedEvent = Arc<Mutex<proto::Event>>;

fn time_correction_enabled() -> bool {
    // AOSP's static final is read once when UsageStatsService is first initialized, not on
    // each UserUsageStatsService query and not by rereading the property from every user.
    TIME_CORRECTION_INITIALIZED.call_once(|| {
        let enabled = native_system_properties::get_boolean("persist.debug.time_correction", true)
            .expect("literal system property key has no NUL");
        TIME_CORRECTION_ENABLED.store(enabled, Ordering::Relaxed);
    });
    TIME_CORRECTION_ENABLED.load(Ordering::Relaxed)
}

fn debug_response_stats() -> bool {
    // Original UsageStatsService class-initialization value, not a per-event property query.
    DEBUG_RESPONSE_INITIALIZED.call_once(|| DEBUG_RESPONSE_STATS.store(
        native_log_output::is_loggable(TAG, 3), Ordering::Relaxed));
    DEBUG_RESPONSE_STATS.load(Ordering::Relaxed)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
#[derive(Debug)]
struct Unfinished(String);
impl std::fmt::Display for Unfinished {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "UsageStatsService unfinished: {}", self.0)
    }
}
impl std::error::Error for Unfinished {}
fn unfinished(operation: &str) -> Box<dyn std::error::Error + Send + Sync> {
    Box::new(Unfinished(operation.to_owned()))
}

// The same original errors cross these internal Rust Result boundaries. Never capture a
// CallbackFailure a second time as an opaque error, losing its Exception/Error membership.
fn callback_failure(cause: Box<dyn std::error::Error + Send + Sync>) -> CallbackFailure {
    let cause = match cause.downcast::<CallbackFailure>() {
        Ok(cause) => return *cause, Err(cause) => cause,
    };
    let cause = match cause.downcast::<binder::Status>() {
        Ok(cause) => return native_framework::native_binder_death::failure::status_to_callback_failure(*cause),
        Err(cause) => cause,
    };
    let cause = match cause.downcast::<native_framework::native_job_scheduler_client::Error>() {
        Ok(cause) => return cause.into_callback_failure(), Err(cause) => cause,
    };
    let cause = match cause.downcast::<native_framework::native_job_info::Error>() {
        Ok(cause) => return native_framework::native_job_scheduler_client::job_info_failure(*cause),
        Err(cause) => cause,
    };
    let cause = match cause.downcast::<native_file_path_client::OperationError>() {
        Ok(cause) => return match cause.into_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(cause) => CallbackFailure::new(cause),
        }, Err(cause) => cause,
    };
    let cause = match cause.downcast::<file_stream::Error>() {
        Ok(cause) => return match cause.into_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(cause) => CallbackFailure::new(cause),
        }, Err(cause) => cause,
    };
    let cause = match cause.downcast::<file_output::Error>() {
        Ok(cause) => return match cause.into_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(cause) => CallbackFailure::new(cause),
        }, Err(cause) => cause,
    };
    let cause = match cause.downcast::<io::Error>() {
        Ok(cause) => return match native_atomic_file::into_uncaught(*cause) {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(cause) => match native_framework::native_xml::into_uncaught(cause) {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(cause) => CallbackFailure::new(cause),
            },
        }, Err(cause) => cause,
    };
    CallbackFailure::from_boxed(cause)
}

/// Rust-only view of the same UsageStatsManagerInternal reference captured in NMS init.
/// It preserves the single LocalServices allocation and never publishes or fetches another one.
#[derive(Clone)]
pub struct UsageStatsLocalServiceLease(crate::native_usage_stats_internal_client::UsageStatsInternal);

impl UsageStatsLocalServiceLease {
    /// Original LocalService.getAppStandbyBucket on the same published Service, without
    /// re-looking up a service or crossing the legacy diagnostic String callback.
    pub fn get_app_standby_bucket(&self, package: Option<&str>, user: i32, elapsed: i64)
        -> std::result::Result<i32, CallbackFailure> {
        let owner = unsafe { &*self.0.original_local_service().context().cast::<UsageStatsService>() };
        owner.app_standby().map_err(CallbackFailure::from_boxed)?
            .get_app_standby_bucket_classified(package, user, elapsed)
    }

    /// Original UsageStatsManagerInternal delegate; same captured LocalService, then the
    /// original AppStandby Handler's MSG_REPORT_SYNC_SCHEDULED. No Usage mLock or new lookup.
    pub fn report_sync_scheduled(&self, package: &str, user: i32, exempted: bool)
        -> std::result::Result<(), CallbackFailure> {
        let owner = unsafe { &*self.0.original_local_service().context().cast::<UsageStatsService>() };
        owner.app_standby().map_err(CallbackFailure::from_boxed)?
            .report_sync_scheduled(package, user, exempted)
    }

    /// Original exempted-start delegate, before SyncAdapter binding at the consumer.
    pub fn report_exempted_sync_start(&self, package: &str, user: i32)
        -> std::result::Result<(), CallbackFailure> {
        let owner = unsafe { &*self.0.original_local_service().context().cast::<UsageStatsService>() };
        owner.app_standby().map_err(CallbackFailure::from_boxed)?
            .report_exempted_sync_start(package, user)
    }

    /// Original LocalService.reportInterruptiveNotification on this same retained owner.
    /// The Arc receiver is retained from its original publication context, not looked up again.
    pub fn report_interruptive_notification(&self, package: &str, channel: Option<&str>, user: i32)
        -> std::result::Result<(), CallbackFailure> {
        let pointer = self.0.original_local_service().context().cast::<UsageStatsService>();
        let owner = unsafe {
            Arc::increment_strong_count(pointer);
            Arc::from_raw(pointer)
        };
        owner.report_interruptive_notification(package, channel, user).map_err(CallbackFailure::from_boxed)
    }
    /// Validates the original publisher's table before this owner interprets its own context.
    pub fn from_internal(internal: &crate::native_usage_stats_internal_client::UsageStatsInternal)
        -> std::result::Result<Self, CallbackFailure> {
        let (table, _) = UsageStatsService::original_internal_registration();
        let original = internal.original_local_service();
        if !std::ptr::eq(unsafe {
            original.table::<crate::native_usage_stats_internal_client::UsageStatsInternalTable>()
        }, table) || original.context().is_null() {
            return Err(CallbackFailure::from_boxed(unfinished(
                "captured UsageStatsManagerInternal does not belong to this original owner")));
        }
        Ok(Self(internal.clone()))
    }

    /// Original LocalService.reportNotificationRemoved on the retained UsageStatsService.
    /// No UsageStatsService.mLock, Handler post or Binder identity clear is added here.
    pub fn report_notification_removed(&self, package: &str, user: i32, elapsed: i64)
        -> std::result::Result<(), CallbackFailure> {
        let owner = unsafe { &*self.0.original_local_service().context().cast::<UsageStatsService>() };
        owner.report_notification_removed(package, user, elapsed)
    }

    /// Original posted delegate on the same captured owner, without another service lookup.
    pub fn report_notification_posted(&self, package: &str, user: i32, elapsed: i64)
        -> std::result::Result<(), CallbackFailure> {
        let owner = unsafe { &*self.0.original_local_service().context().cast::<UsageStatsService>() };
        owner.report_notification_posted(package, user, elapsed)
    }

    /// Original updated delegate on the same captured owner.
    pub fn report_notification_updated(&self, package: &str, user: i32, elapsed: i64)
        -> std::result::Result<(), CallbackFailure> {
        let owner = unsafe { &*self.0.original_local_service().context().cast::<UsageStatsService>() };
        owner.report_notification_updated(package, user, elapsed)
    }
}
fn file(path: &Path) -> Result<FilePath> {
    let path = path.to_str().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput,
        "UsageStats pathname is not Unicode"))?;
    Ok(FilePath::new(Some(&path.to_utf16_vec()))
        .map_err(native_file_path_client::OperationError::from)?)
}
fn error(message: String) { native_log_output::error(native_log_output::SYSTEM, TAG, &message); }
fn warning(message: String) { native_log_output::warning(native_log_output::SYSTEM, TAG, &message); }

// Shared I/O transports retain policy/allocation failures as typed causes. Never swallow them
// as disk errors. Classification of arbitrary non-I/O Throwables at catch(Exception) remains
// unfinished; retain and propagate those causes until the shared Throwable boundary is paired.
fn uncaught(cause: &(dyn std::error::Error + 'static)) -> bool {
    if let Some(cause) = cause.downcast_ref::<native_proto_input::Error>() {
        return matches!(cause, native_proto_input::Error::Allocation(_));
    }
    if let Some(cause) = cause.downcast_ref::<native_proto_output::Error>() {
        return matches!(cause, native_proto_output::Error::Allocation);
    }
    !ce_migration::exception_error(cause)
}

fn pending_file_caught(cause: &(dyn std::error::Error + 'static)) -> bool {
    // Java's outer per-AtomicFile catch(Exception) swallows I/O, malformed protobuf and
    // Configuration value failures, but not allocation failure or a Native implementation
    // gate (the deprecated LocaleProto reader is still explicit).
    if let Some(cause) = cause.downcast_ref::<CallbackFailure>() {
        return native_framework::native_throwable_sdk::is_exception(cause);
    }
    if let Some(cause) = cause.downcast_ref::<io::Error>() {
        return ce_migration::exception_error(cause);
    }
    if let Some(cause) = cause.downcast_ref::<native_proto_input::Error>() {
        return !matches!(cause, native_proto_input::Error::Allocation(_));
    }
    if let Some(cause) = cause.downcast_ref::<native_configuration::ProtoReadError>() {
        return match cause {
            native_configuration::ProtoReadError::Input(inner) =>
                !matches!(inner, native_proto_input::Error::Allocation(_)),
            native_configuration::ProtoReadError::LocaleLayout(_) => true,
            native_configuration::ProtoReadError::Original(cause) =>
                native_framework::native_throwable_sdk::is_exception(cause),
            native_configuration::ProtoReadError::LegacyLocale => false,
        };
    }
    false
}

#[derive(Default)]
struct State {
    // Null UserUsageStatsService entries are real started-but-locked users, not empty statistics.
    user_states: BTreeMap<i32, Option<ce_user::CeUser>>,
    reported_events: BTreeMap<i32, Vec<SharedEvent>>,
    component_usage: Vec<(String, i64)>,
    // UsageStatsService.mUsageSource is assigned only after the phase-500 procfs/observer edge.
    usage_source: i32,
    real_time_snapshot: i64,
    system_time_snapshot: i64,
    // Original mVisibleActivities is populated by the actual Activity lifecycle replay.
    visible_activities: BTreeMap<i32, ActivityData>,
}

struct ActivityData {
    task_root_package: Option<String>,
    task_root_class: Option<String>,
    usage_source_package: Option<String>,
    last_event: i32,
}

/// One original UsageStatsService state/monitor and H identity; no additional queue or thread.
pub struct UsageStatsService {
    // Java synchronized(mLock) is recursive. The short Rust state Mutex only protects
    // individual borrows; the monitor preserves the original outer critical section across
    // callbacks that may re-enter this service on the same thread.
    state_monitor: ReentrantMonitor,
    state: Mutex<State>,
    // The original CopyOnWriteArraySet can be read independently of mLock.
    unlocked_users: Mutex<BTreeSet<i32>>,
    // Original mUsageEventListeners monitor is separate from mLock. The single reached
    // AppHibernation listener is registered during its constructor, before its onStart.
    usage_event_listener_monitor: ReentrantMonitor,
    usage_event_listeners: Mutex<Vec<Arc<UsageEventListenerReference>>>,
    // The original CopyOnWriteArraySet is independent of mLock and keeps insertion order.
    // A callback snapshots these strong references before calling out to PrefetchController.
    launch_time_listeners: Mutex<Vec<Arc<LaunchTimeListenerReference>>>,
    // Original per-user LaunchTimeAlarmQueue and SparseSetArray pending notifications.
    launch_time_alarms: Mutex<BTreeMap<i32, Arc<crate::native_alarm_queue::AlarmQueue<unlock::LaunchKey>>>>,
    pending_launch_times: Mutex<BTreeMap<i32, native_array_set::StringSet>>,
    usage_reporters: Mutex<BTreeMap<i32, Arc<activity_events::ReporterTokens>>>,
    start: Mutex<StartState>,
    data_directory: PathBuf,
    context: NativeApplicationContext,
    activity_thread: Arc<NativeSystemActivityThread>,
    background_handler: Handler,
    app_scheduling_thread: Arc<AppSchedulingModuleThread>,
    app_standby_phase500_sources: Mutex<Option<(NativeAppStandbySettingsClient,
        SystemServerDeviceConfig)>>,
    usage_phase500_settings: Mutex<Option<NativeUsageStatsSettingsClient>>,
    // mUidObserver is one retained Binder identity, initialized before new() returns.
    uid_observer: Mutex<Option<RawUidObserver>>,
    // SparseIntArray guarded by its own monitor, held across the procfs write.
    uid_to_kernel_counter: Mutex<BTreeMap<i32, i32>>,
    package_monitor: Mutex<Option<PackageMonitorRegistration>>,
}

#[derive(Default)]
struct StartState {
    attempted: bool,
    app_ops: Option<NativeContextAppOpsManager>,
    user_manager: Option<Arc<NativeContextUserManager>>,
    package_manager: Option<NativeContextPackageManager>,
    package_manager_internal: Option<PackageManagerInternal>,
    handler: Option<Handler>,
    app_standby: Option<Arc<NativeAppStandbyNetworkPolicyOwner>>,
    response_stats: Option<Arc<BroadcastResponseStatsTracker>>,
    app_time_limit: Option<Arc<AppTimeLimitController>>,
    standby_listener: Option<Arc<dyn AppIdleStateChangeListener>>,
    dpm_internal: Option<Arc<crate::native_device_policy_internal_client::DevicePolicyManagerInternal>>,
    shortcut_internal: Option<LocalService>,
}

/// The one UsageStats owner registered at its original SystemServiceManager core-services slot.
/// This adapter adds no second service state; every phase/user callback targets the same Arc.
pub struct UsageStatsSystemService {
    owner: Arc<UsageStatsService>,
}
impl UsageStatsSystemService {
    pub fn new(owner: Arc<UsageStatsService>) -> Arc<Self> { Arc::new(Self { owner }) }
}
impl SystemService for UsageStatsSystemService {
    fn name(&self) -> &'static str { "com.android.server.usage.UsageStatsService" }

    fn on_start(&self) -> std::result::Result<(), String> {
        self.owner.start().map_err(|error| error.to_string())
    }

    fn on_boot_phase(&self, phase: i32) -> std::result::Result<(), String> {
        if phase == PHASE_SYSTEM_SERVICES_READY {
            // Legacy diagnostic projection of the single typed phase-500 path below.
            return self.on_boot_phase_typed(phase).map_err(|failure| match failure {
                crate::native_system_service::SystemServicePhaseFailure::Diagnostic(message) => message,
                crate::native_system_service::SystemServicePhaseFailure::Original(original) =>
                    original.to_string(),
            });
        }
        let app_standby = self.owner.app_standby().map_err(|error| error.to_string())?;
        match phase {
            PHASE_BOOT_COMPLETED => app_standby.on_boot_completed().map_err(|error| error.to_string()),
            _ => Ok(()),
        }
    }

    fn on_boot_phase_typed(&self, phase: i32)
        -> std::result::Result<(), crate::native_system_service::SystemServicePhaseFailure> {
        use crate::native_system_service::SystemServicePhaseFailure;
        if phase == PHASE_SYSTEM_SERVICES_READY {
            // Keep phase-500's existing diagnostics distinct from a newly paired exception.
            // SSM calls this typed entry and receives the same original CF without wrapping.
            let app_standby = self.owner.app_standby()
                .map_err(|error| SystemServicePhaseFailure::Diagnostic(error.to_string()))?;
            let (settings, device_config) = lock(&self.owner.app_standby_phase500_sources)
                .clone().ok_or_else(|| SystemServicePhaseFailure::Diagnostic(
                    "AppStandby shared Settings/DeviceConfig sources were not attached".to_owned()))?;
            app_standby.on_system_services_ready(settings, device_config).map_err(|failure| {
                match failure {
                    crate::native_appstandby_networkpolicy::SystemServicesReadyFailure::Diagnostic(message) =>
                        SystemServicePhaseFailure::Diagnostic(message),
                    crate::native_appstandby_networkpolicy::SystemServicesReadyFailure::Original(original) =>
                        SystemServicePhaseFailure::Original(original),
                }
            })?;
            return self.owner.on_system_services_ready()
                .map_err(SystemServicePhaseFailure::Diagnostic);
        }
        if phase != PHASE_BOOT_COMPLETED {
            return self.on_boot_phase(phase).map_err(SystemServicePhaseFailure::Diagnostic);
        }
        let owner = lock(&self.owner.start).app_standby.clone().ok_or_else(||
            SystemServicePhaseFailure::Original(
                native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                        Some("UsageStatsService.mAppStandby was null")))))?;
        owner.on_boot_completed().map_err(SystemServicePhaseFailure::Original)
    }

    fn on_user_starting(&self, user: &TargetUser) -> std::result::Result<(), String> {
        self.owner.on_user_starting(user.user_id() as i32);
        Ok(())
    }

    fn on_user_unlocking(&self, user: &TargetUser) -> std::result::Result<(), String> {
        self.owner.post_user_unlocking(user.user_id() as i32)
            .map_err(|error| error.to_string())
    }

    fn on_user_unlocking_typed(&self, user: &TargetUser)
        -> std::result::Result<(), crate::native_system_service::SystemServicePhaseFailure> {
        self.owner.post_user_unlocking(user.user_id() as i32).map_err(|error|
            crate::native_system_service::SystemServicePhaseFailure::Original(
                callback_failure(error)))
    }

    fn on_user_stopping(&self, user: &TargetUser) -> std::result::Result<(), String> {
        self.owner.on_user_stopping(user.user_id() as i32)
            .map_err(|error| error.to_string())
    }

    fn on_user_stopping_typed(&self, user: &TargetUser)
        -> std::result::Result<(), crate::native_system_service::SystemServicePhaseFailure> {
        self.owner.on_user_stopping(user.user_id() as i32).map_err(|error|
            crate::native_system_service::SystemServicePhaseFailure::Original(
                callback_failure(error)))
    }
}

struct UsageEventListenerReference(UsageEventListener);
unsafe impl Send for UsageEventListenerReference {}
unsafe impl Sync for UsageEventListenerReference {}
impl Drop for UsageEventListenerReference {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.context); } }
}
struct LaunchTimeListenerReference(EstimatedLaunchTimeChangedListener);
unsafe impl Send for LaunchTimeListenerReference {}
unsafe impl Sync for LaunchTimeListenerReference {}
impl Drop for LaunchTimeListenerReference {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.context); } }
}

struct UsageUidObserver(Weak<UsageStatsService>);
impl RawUidObserverCallbacks for UsageUidObserver {
    fn on_uid_state_changed(&self, uid: i32, proc_state: i32, _sequence: i64,
        _capability: i32) -> binder::Result<()> {
        if let Some(owner) = self.0.upgrade() {
            owner.send(Message::UidStateChanged(uid, proc_state), 0).map_err(|error|
                binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                    Some(&format!("UsageStats UID observer Handler: {error}"))))?;
        }
        Ok(())
    }

    fn on_uid_gone(&self, uid: i32, _disabled: bool) -> binder::Result<()> {
        // UidObserver.onUidGone delegates to onUidStateChanged(NONEXISTENT, 0, NONE).
        self.on_uid_state_changed(uid, 20, 0, 0)
    }
}

enum Message { OnStart, Flush, Report(i32, SharedEvent), UnlockUser(i32), RemoveUser(i32),
    UidStateChanged(i32, i32), LaunchTimesOnUnlock(i32), NotifyLaunchTimes }
impl Message {
    fn what(&self) -> i32 {
        match self { Self::OnStart => 7, Self::Flush => 1, Self::Report(..) => 0,
            Self::UnlockUser(_) => 5, Self::RemoveUser(_) => 2,
            Self::UidStateChanged(..) => 3, Self::LaunchTimesOnUnlock(_) => 8,
            Self::NotifyLaunchTimes => 9 }
    }
}
struct Dispatcher(Arc<UsageStatsService>);
impl TypedEventDispatcher<Message> for Dispatcher {
    fn dispatch(&self, _: Message) { unreachable!("UsageStats uses fallible Handler dispatch"); }
    fn try_dispatch(&self, message: Message) -> std::result::Result<(), CallbackFailure> {
        let result = match message {
            Message::OnStart => self.0.load_global_component_usage(),
            Message::Flush => self.0.flush_to_disk(),
            Message::Report(user, event) => self.0.report_unlocked_event(user, event),
            Message::UnlockUser(user) => self.0.dispatch_user_unlocked(user),
            Message::RemoveUser(user) => self.0.on_user_removed_message(user),
            Message::UidStateChanged(uid, state) => self.0.update_uid_kernel_counter(uid, state),
            Message::LaunchTimesOnUnlock(user) => self.0.handle_launch_times_on_unlock(user),
            Message::NotifyLaunchTimes => self.0.notify_launch_times_changed(),
        };
        result.map_err(|error| callback_failure(error))
    }
}

impl UsageStatsService {
    /// Original constructor stores Context and Injector dependencies but does not instantiate
    /// Usage H or AppStandby before SystemServiceManager invokes onStart.
    pub fn new(context: NativeApplicationContext,
        activity_thread: Arc<NativeSystemActivityThread>, data_directory: PathBuf,
        background_handler: Handler, app_scheduling_thread: Arc<AppSchedulingModuleThread>) -> Arc<Self> {
        let _ = time_correction_enabled();
        let _ = debug_response_stats();
        extern "C" { fn getuid() -> u32; }
        let owner = Arc::new(Self { state_monitor: ReentrantMonitor::new(),
            state: Mutex::new(State::default()), unlocked_users: Mutex::new(BTreeSet::new()),
            usage_event_listener_monitor: ReentrantMonitor::new(),
            usage_event_listeners: Mutex::new(Vec::new()),
            launch_time_listeners: Mutex::new(Vec::new()),
            launch_time_alarms: Mutex::new(BTreeMap::new()),
            usage_reporters: Mutex::new(BTreeMap::new()),
            pending_launch_times: Mutex::new(BTreeMap::new()),
            start: Mutex::new(StartState::default()), data_directory, context,
            activity_thread, background_handler, app_scheduling_thread,
            app_standby_phase500_sources: Mutex::new(None),
            usage_phase500_settings: Mutex::new(None),
            uid_observer: Mutex::new(None), uid_to_kernel_counter: Mutex::new(BTreeMap::new()),
            package_monitor: Mutex::new(Some(PackageMonitorRegistration::new(
                unsafe { getuid() }))) });
        *lock(&owner.uid_observer) = Some(RawUidObserver::new(
            Arc::new(UsageUidObserver(Arc::downgrade(&owner)))));
        owner
    }

    /// Retains the original system Context resolver and process-shared DeviceConfig client.
    /// No Settings/DeviceConfig access occurs until the SSM phase-500 callback reaches
    /// AppStandbyController's original ConstantsObserver.start slot.
    pub fn attach_app_standby_phase500_sources(&self,
        settings: NativeAppStandbySettingsClient,
        device_config: SystemServerDeviceConfig) -> std::result::Result<(), String> {
        let mut slot = lock(&self.app_standby_phase500_sources);
        if slot.is_some() { return Err("AppStandby phase-500 sources already attached".into()); }
        *slot = Some((settings, device_config));
        Ok(())
    }

    /// Captures only the original shared Context resolver view; the Global value is read
    /// after AppStandby, DPM/Shortcut, RoleManager and procfs/UID-observer steps at phase 500.
    pub fn attach_usage_phase500_settings(&self, settings: NativeUsageStatsSettingsClient)
        -> std::result::Result<(), String> {
        let mut slot = lock(&self.usage_phase500_settings);
        if slot.is_some() { return Err("UsageStats phase-500 Settings source already attached".into()); }
        *slot = Some(settings);
        Ok(())
    }

    /// The original UsageStatsService phase-500 suffix begins only after the same AppStandby
    /// instance completes its callback. Nullable LocalServices are cached only when present;
    /// the response tracker then registers on the process BackgroundThread before procfs test.
    fn on_system_services_ready(self: &Arc<Self>) -> std::result::Result<(), String> {
        if let Some(dpm) = crate::native_device_policy_internal_client::DevicePolicyManagerInternal::get_service() {
            lock(&self.start).dpm_internal = Some(Arc::new(dpm));
        }
        if let Some(shortcut) = native_framework::native_local_services::LocalService::get(
            "android.content.pm.ShortcutServiceInternal") {
            lock(&self.start).shortcut_internal = Some(shortcut);
        }
        let response = lock(&self.start).response_stats.as_ref().cloned()
            .ok_or("UsageStats BroadcastResponseStatsTracker is null")?;
        response.on_system_services_ready(&self.context)?;

        // File.exists() returns false for absent/inaccessible procfs; it does not turn a
        // registration failure into the missing-file branch.
        if Path::new("/proc/uid_procstat/set").exists() {
            let observer = lock(&self.uid_observer).as_ref().cloned()
                .ok_or("UsageStats retained UID observer Binder is null")?;
            observer.register(3, -1, None).map_err(|error| match error {
                // The Java caller catches only RemoteException and wraps it in RuntimeException.
                RawUidObserverRegistrationError::Transaction(status)
                    if status.exception_code() == binder::ExceptionCode::TRANSACTION_FAILED =>
                        format!("RuntimeException(RemoteException: {status})"),
                other => format!("UsageStats registerUidObserver: {other}"),
            })?;
        } else {
            native_log_output::warning(native_log_output::SYSTEM, TAG,
                "Missing procfs interface: /proc/uid_procstat/set");
        }
        let settings = lock(&self.usage_phase500_settings).clone()
            .ok_or("UsageStats phase-500 Settings source is null")?;
        let _monitor = self.state_monitor.enter();
        let usage_source = settings.usage_source()?;
        lock(&self.state).usage_source = usage_source;
        Ok(())
    }

    /// MSG_UID_STATE_CHANGED: the independent SparseIntArray monitor spans both put and the
    /// original FileUtils.stringToFile attempt. A failed write is only warned; the new counter
    /// remains cached, so a duplicate state does not retry until it changes again.
    fn update_uid_kernel_counter(&self, uid: i32, proc_state: i32) -> Result<()> {
        let counter = if proc_state <= 2 { 0 } else { 1 }; // PROCESS_STATE_TOP = 2.
        let mut current = lock(&self.uid_to_kernel_counter);
        if current.get(&uid).copied().unwrap_or(0) != counter {
            current.insert(uid, counter);
            if let Err(error) = std::fs::write("/proc/uid_procstat/set",
                format!("{uid} {counter}").as_bytes()) {
                native_log_output::warning(native_log_output::SYSTEM, TAG,
                    &format!("Failed to update counter set: {error}"));
            }
        }
        Ok(())
    }

    /// Runs the original synchronous onStart assignment, registration, publication, and H-post
    /// order. Returning does not establish service readiness: reached callbacks and later
    /// phase/CE paths still have explicit gates until their original effects are paired.
    pub fn start(self: &Arc<Self>) -> Result<()> {
        {
            let mut start = lock(&self.start);
            if start.attempted { return Err(unfinished("onStart invoked more than once")); }
            start.attempted = true;
        }
        let app_ops = self.context.appops_manager()?;
        lock(&self.start).app_ops = app_ops;
        let user_manager = self.context.user_manager()?;
        lock(&self.start).user_manager = user_manager.map(Arc::new);
        let package_manager = self.context.package_manager()?;
        lock(&self.start).package_manager = package_manager;
        lock(&self.start).package_manager_internal = PackageManagerInternal::get();
        lock(&self.start).handler = Some(self.background_handler.create_handler(false, false));

        let app_standby_handler = self.app_scheduling_thread.new_handler()?;
        let app_standby = NativeAppStandbyNetworkPolicyOwner::new(
            self.data_directory.join("system"),
            app_standby_handler);
        app_standby.complete_constructor(&self.context, &self.activity_thread)?;
        lock(&self.start).app_standby = Some(Arc::clone(&app_standby));
        let response_stats = Arc::new(BroadcastResponseStatsTracker::new(Arc::clone(&app_standby))?);
        lock(&self.start).response_stats = Some(response_stats);
        let app_time_limit = AppTimeLimitController::new(self.context.clone(),
            &self.handler()?, self);
        lock(&self.start).app_time_limit = Some(Arc::new(app_time_limit));

        let listener = standby_change_listener(self);
        app_standby.add_listener(Arc::clone(&listener));
        lock(&self.start).standby_listener = Some(listener);

        let package_context = PackageMonitorContext {
            application_context: self.context.clone(),
            package_name: self.context.package_name(),
            feature_id: None,
            user_id: self.context.registration_user_id(),
        };
        // Registration can synchronously enter ActivityManager; do not hold a new Rust lock
        // across it. On partial failure, retain PackageMonitor's accepted dispatcher/filters.
        let mut package_monitor = lock(&self.package_monitor).take()
            .ok_or_else(|| unfinished("onStart PackageMonitor identity was lost"))?;
        let registration = package_monitor.register(&self.activity_thread, &package_context,
            Box::new(UsagePackageMonitorReceiver::new(self)), &self.handler()?, Some(-1), true);
        *lock(&self.package_monitor) = Some(package_monitor);
        registration.map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;

        let mut user_filter = IntentFilter::default();
        user_filter.add_action("android.intent.action.USER_REMOVED");
        user_filter.add_action("android.intent.action.USER_STARTED");
        self.register_all_user_receiver(Box::new(UserActionsReceiver::new(self)), user_filter)?;
        let mut uid_filter = IntentFilter::default();
        uid_filter.add_action("android.intent.action.UID_REMOVED");
        self.register_all_user_receiver(Box::new(UidRemovedReceiver::new(self)), uid_filter)?;

        self.capture_start_times();
        self.publish_internal().map_err(|error|
            io::Error::new(io::ErrorKind::Other, error))?;
        app_standby.publish_internal().map_err(|error|
            io::Error::new(io::ErrorKind::Other, error))?;
        binder_service::publish(self)?;
        self.post_on_start()
    }

    fn register_all_user_receiver(&self, receiver: Box<dyn NativeBroadcastReceiver>,
        filter: IntentFilter) -> Result<()> {
        let receiver = NativeBroadcastReceiverObject::new(receiver);
        let registered = self.activity_thread.broadcast_receiver_in_context(
            &self.context, &receiver, Some(&self.handler()?))?;
        registered.register_filter(ReceiverRegistrationSpec {
            filter, package_name: self.context.package_name(), feature_id: None,
            receiver_id: None, required_permission: None, user_id: -1, flags: 0,
        })?;
        // Context/LoadedApk retains the accepted dispatcher. The Java onStart method does not
        // keep either receiver facade or unregister them after successful registration.
        drop(registered);
        Ok(())
    }

    fn handler(&self) -> Result<Handler> {
        lock(&self.start).handler.clone().ok_or_else(|| unfinished("onStart H assignment"))
    }

    /// The same AppStandby Arc assigned by this owner's onStart, for later original consumers.
    pub fn app_standby(&self) -> Result<Arc<NativeAppStandbyNetworkPolicyOwner>> {
        lock(&self.start).app_standby.clone()
            .ok_or_else(|| unfinished("onStart AppStandby constructor"))
    }

    /// Original onStart's two assignments, after receiver registration and before publication.
    pub fn capture_start_times(&self) {
        let mut state = lock(&self.state);
        state.real_time_snapshot = elapsed_realtime();
        state.system_time_snapshot = current_time_millis();
    }

    /// Must be called only after the original LocalServices and Binder publications.
    pub fn post_on_start(self: &Arc<Self>) -> Result<()> { self.send(Message::OnStart, 0) }

    /// USER_REMOVED receiver posts MSG_REMOVE_USER before its synchronous ResponseStats cleanup.
    /// A quitting Handler's false enqueue result is ignored, as by Java sendToTarget().
    pub(in crate::native_usage_stats_service) fn post_user_removed(self: &Arc<Self>, user: i32) -> Result<()> {
        self.send(Message::RemoveUser(user), 0)
    }

    fn on_user_removed_message(&self, user: i32) -> Result<()> {
        // The first operation inside the original H callback is mUserState.remove under mLock.
        // In the present locked-user prefix this is the started-but-null entry. Do not remove
        // mUserUnlockedStates here: the Java callback does not do so either.
        let _monitor = self.state_monitor.enter();
        let mut state = lock(&self.state);
        native_log_output::info(native_log_output::SYSTEM, TAG,
            &format!("Removing user {user} and all data."));
        state.user_states.remove(&user);
        Err(unfinished("MSG_REMOVE_USER AppTimeLimit/launch alarms/pending changes/AppStandby/jobs suffix"))
    }

    /// UID_REMOVED takes UsageStatsService.mLock before its tracker cleanup call. The tracker
    /// producer maps are not yet admitted; preserve this first missing operation explicitly.
    pub(in crate::native_usage_stats_service) fn on_uid_removed(&self, uid: i32) -> Result<()> {
        let tracker = lock(&self.start).response_stats.clone()
            .ok_or_else(|| unfinished("UID_REMOVED before ResponseStats constructor"))?;
        let _monitor = self.state_monitor.enter();
        // Keep Java's recursive mLock held, but release the implementation borrow before
        // invoking another owner that can synchronously re-enter UsageStatsService.
        tracker.on_uid_removed(uid)
    }

    /// USER_REMOVED receiver calls the tracker synchronously after enqueueing H.MSG_REMOVE_USER.
    pub(in crate::native_usage_stats_service) fn on_response_user_removed(&self, user: i32) -> Result<()> {
        let tracker = lock(&self.start).response_stats.clone()
            .ok_or_else(|| unfinished("USER_REMOVED before ResponseStats constructor"))?;
        tracker.on_user_removed(user)
    }

    // Keep the original static table and operations in this owner. Returning its identity is
    // Rust-only; captured views validate this same table without adding another C operation.
    fn original_internal_registration() -> (
        &'static crate::native_usage_stats_internal_client::UsageStatsInternalTable,
        unsafe extern "C" fn(*mut c_void),
    ) {
        unsafe extern "C" fn report_configuration_change(
            context: *mut c_void, wire: *const ConfigurationWire, user: i32,
            error_out: *mut c_void, fail: crate::native_usage_stats_internal_client::Failure,
        ) -> bool {
            Arc::increment_strong_count(context.cast::<UsageStatsService>());
            let service = Arc::from_raw(context.cast::<UsageStatsService>());
            let result = if wire.is_null() {
                warning("Configuration event reported with a null config".to_owned());
                Ok(())
            } else {
                service.report_configuration_change((*wire).copy_value(), user)
            };
            drop(service);
            match result {
                Ok(()) => true,
                Err(cause) => {
                    let message = cause.to_string();
                    fail(error_out, message.as_ptr(), message.len());
                    false
                }
            }
        }
        unsafe extern "C" fn report_event(
            context: *mut c_void, bytes: *const u8, length: usize, user: i32, kind: i32,
            error_out: *mut c_void,
            fail: unsafe extern "C" fn(*mut c_void, *const u8, usize),
        ) -> bool {
            let package = if length == 0 { Ok("") } else {
                std::str::from_utf8(std::slice::from_raw_parts(bytes, length))
            };
            unsafe { Arc::increment_strong_count(context.cast::<UsageStatsService>()); }
            let service = unsafe { Arc::from_raw(context.cast::<UsageStatsService>()) };
            let result = package
                .map_err(|cause| cause.to_string())
                .and_then(|package| service
                    .report_event(Some(package), user, kind)
                    .map_err(|cause| cause.to_string()));
            drop(service);
            match result {
                Ok(()) => true,
                Err(message) => {
                    fail(error_out, message.as_ptr(), message.len());
                    false
                }
            }
        }
        unsafe fn report_package_event(context: *mut c_void, package: &str, user: i32, kind: i32)
            -> std::result::Result<(), CallbackFailure> {
            Arc::increment_strong_count(context.cast::<UsageStatsService>());
            let service = Arc::from_raw(context.cast::<UsageStatsService>());
            match service.report_event(Some(package), user, kind) {
                Ok(()) => Ok(()),
                Err(original) => match original.downcast::<CallbackFailure>() {
                    Ok(original) => Err(*original),
                    Err(original) => Err(CallbackFailure::from_boxed(original)),
                },
            }
        }
        unsafe fn report_activity_event(context: *mut c_void,
            component: &native_intent::ComponentName, user: i32, kind: i32, instance: i32,
            task_root: Option<&native_intent::ComponentName>)
            -> std::result::Result<(), CallbackFailure> {
            Arc::increment_strong_count(context.cast::<UsageStatsService>());
            let service = Arc::from_raw(context.cast::<UsageStatsService>());
            match service.report_activity_event(component, user, kind, instance, task_root) {
                Ok(()) => Ok(()),
                Err(original) => match original.downcast::<CallbackFailure>() {
                    Ok(original) => Err(*original),
                    Err(original) => Err(CallbackFailure::from_boxed(original)),
                },
            }
        }
        unsafe extern "C" fn release(context: *mut c_void) {
            drop(Arc::from_raw(context.cast::<UsageStatsService>()));
        }
        unsafe extern "C" fn register_listener(context: *mut c_void,
            listener: *const UsageEventListener) {
            let service = &*context.cast::<UsageStatsService>();
            let listener = &*listener;
            let _monitor = service.usage_event_listener_monitor.enter();
            let mut listeners = lock(&service.usage_event_listeners);
            if listeners.iter().any(|entry| entry.0.identity == listener.identity) { return; }
            (listener.retain)(listener.context);
            // ArraySet stores signed hashes in order and appends after equal-hash entries.
            // Callback order must not silently become registration order once Quota joins.
            let index = listeners.iter().position(|entry|
                entry.0.identity_hash > listener.identity_hash).unwrap_or(listeners.len());
            listeners.insert(index, Arc::new(UsageEventListenerReference(*listener)));
        }
        unsafe extern "C" fn unregister_listener(context: *mut c_void, identity: usize) {
            let service = &*context.cast::<UsageStatsService>();
            let _monitor = service.usage_event_listener_monitor.enter();
            let removed = {
                let mut listeners = lock(&service.usage_event_listeners);
                listeners.iter().position(|entry| entry.0.identity == identity)
                    .map(|index| listeners.remove(index))
            };
            drop(removed);
        }
        unsafe extern "C" fn register_launch_time_changed_listener(context: *mut c_void,
            listener: *const EstimatedLaunchTimeChangedListener) {
            let service = &*context.cast::<UsageStatsService>();
            let listener = &*listener;
            let mut listeners = lock(&service.launch_time_listeners);
            if listeners.iter().any(|entry| entry.0.identity == listener.identity) { return; }
            (listener.retain)(listener.context);
            listeners.push(Arc::new(LaunchTimeListenerReference(*listener)));
        }
        unsafe extern "C" fn unregister_launch_time_changed_listener(
            context: *mut c_void, identity: usize) {
            let service = &*context.cast::<UsageStatsService>();
            let removed = {
                let mut listeners = lock(&service.launch_time_listeners);
                listeners.iter().position(|entry| entry.0.identity == identity)
                    .map(|index| listeners.remove(index))
            };
            // CopyOnWrite iterators retain their original listener objects after removal;
            // release only after dropping the registry lock and any in-flight snapshot.
            drop(removed);
        }
        unsafe fn get_estimated_package_launch_time(context: *mut c_void, package: &str,
            user: i32) -> std::result::Result<i64, CallbackFailure> {
            let pointer = context.cast::<UsageStatsService>();
            Arc::increment_strong_count(pointer);
            let owner = Arc::from_raw(pointer);
            owner.estimated_package_launch_time(user, package).map_err(|error|
                callback_failure(error))
        }
        unsafe extern "C" fn get_app_standby_bucket(
            context: *mut c_void, bytes: *const u8, length: usize, user: i32, elapsed: i64,
            error_out: *mut c_void, fail: crate::native_usage_stats_internal_client::Failure,
        ) -> i32 {
            let package = if length == 0 { Ok("") } else {
                std::str::from_utf8(std::slice::from_raw_parts(bytes, length))
            };
            Arc::increment_strong_count(context.cast::<UsageStatsService>());
            let service = Arc::from_raw(context.cast::<UsageStatsService>());
            let result = package.map_err(|cause| cause.to_string())
                .and_then(|package| service.app_standby()
                    .map_err(|cause| cause.to_string())?
                    .get_app_standby_bucket(package, user, elapsed));
            drop(service);
            match result {
                Ok(bucket) => bucket,
                Err(message) => { fail(error_out, message.as_ptr(), message.len()); -1 }
            }
        }
        unsafe extern "C" fn query_usage_stats_for_user(
            context: *mut c_void, user: i32, interval: i32, begin: i64, end: i64,
            obfuscate_instant_apps: bool,
            item: crate::native_usage_stats_internal_client::UsageStatsItem,
            reply: crate::native_usage_stats_internal_client::UsageStatsQueryReply,
            output: *mut c_void,
        ) {
            let service = &*context.cast::<UsageStatsService>();
            // UsageStatsService.queryUsageStats first enters mLock, then reads the independent
            // CopyOnWrite unlocked-user set. A locked user returns null, not an empty list.
            let _monitor = service.state_monitor.enter();
            let mut state = lock(&service.state);
            if !lock(&service.unlocked_users).contains(&user) {
                warning(format!("Failed to query usage stats for locked user {user}"));
                reply(output, false, StatusRef::OK);
                return;
            }
            let Some(Some(user_service)) = state.user_states.get_mut(&user) else {
                // Original getUserUsageStatsServiceLocked logs WTF for a null entry; the
                // enclosing query then returns null because the user stopped/was removed.
                error(format!("Failed to fetch usage stats service for user {user}. The user might not have been initialized yet."));
                reply(output, false, StatusRef::OK);
                return;
            };
            let result = user_service.query_usage_values(interval, begin, end, ||
                Err(unfinished("UserUsageStatsService time-change onStatsReloaded AppStandby callback")));
            match result {
                Ok(None) => reply(output, false, StatusRef::OK),
                Ok(Some(values)) if obfuscate_instant_apps && !values.is_empty() => {
                    // The reached CacheQuota caller supplies false. True requires the original
                    // live PackageManagerInternal.isPackageEphemeral per row and a new
                    // UsageStats obfuscated copy; never leak real package names as success.
                    let status = binder::Status::new_exception_str(
                        binder::ExceptionCode::UNSUPPORTED_OPERATION,
                        Some("UsageStats live instant-app obfuscation is unfinished"));
                    reply(output, false, StatusRef::borrow(&status));
                }
                Ok(Some(values)) => {
                    for value in &values {
                        let transferred = value.clone();
                        item(output, transferred.as_owner_reference());
                        std::mem::forget(transferred);
                    }
                    reply(output, true, StatusRef::OK);
                }
                Err(cause) => {
                    if let Some(status) = cause.downcast_ref::<binder::Status>() {
                        reply(output, false, StatusRef::borrow(status));
                        return;
                    }
                    let status = binder::Status::new_exception_str(
                        binder::ExceptionCode::UNSUPPORTED_OPERATION,
                        Some(&format!("UsageStats CE query failed: {cause}")));
                    reply(output, false, StatusRef::borrow(&status));
                }
            }
        }
        unsafe extern "C" fn set_last_job_run_time(context: *mut c_void,
            package: *const u8, length: usize, user: i32, elapsed: i64) -> *mut c_void {
            let owner = &*context.cast::<UsageStatsService>();
            let package = std::str::from_utf8_unchecked(std::slice::from_raw_parts(package, length));
            let result = owner.app_standby().and_then(|standby|
                standby.set_last_job_run_time(package, user, elapsed));
            match result {
                Ok(()) => std::ptr::null_mut(),
                Err(error) => native_handler_runtime::CallbackFailure::from_boxed(error).into_owned_handle(),
            }
        }
        unsafe extern "C" fn get_idle_uids_for_user(context: *mut c_void, user: i32,
            reply: unsafe extern "C" fn(*mut c_void, *const i32, usize),
            output: *mut c_void) -> *mut c_void {
            let owner = &*context.cast::<UsageStatsService>();
            let result = owner.app_standby().map_err(CallbackFailure::from_boxed)
                .and_then(|standby| standby.get_idle_uids_for_user(user));
            match result {
                Ok(values) => {
                    reply(output, values.as_ptr(), values.len());
                    std::ptr::null_mut()
                }
                Err(error) => error.into_owned_handle(),
            }
        }
        unsafe fn report_content_provider_usage(context: *mut c_void,
            authority: &str, package: &str, user: i32) -> std::result::Result<(), CallbackFailure> {
            let owner = &*context.cast::<UsageStatsService>();
            owner.app_standby().map_err(CallbackFailure::from_boxed)?
                .post_report_content_provider_usage(authority, package, user)
        }
        static TABLE: crate::native_usage_stats_internal_client::UsageStatsInternalTable =
            crate::native_usage_stats_internal_client::UsageStatsInternalTable {
                report_event, get_app_standby_bucket, register_listener, unregister_listener,
                report_activity_event,
                query_usage_stats_for_user,
                register_launch_time_changed_listener,
                unregister_launch_time_changed_listener,
                get_estimated_package_launch_time,
                report_configuration_change,
                report_package_event,
                set_last_job_run_time,
                get_idle_uids_for_user,
                report_content_provider_usage,
            };
        (&TABLE, release)
    }

    /// Publishes the same process-local UsageStatsManagerInternal edge consumed by AMS.
    /// The UsageStats service remains the sole owner of event queuing and persistence.
    pub fn publish_internal(self: &Arc<Self>) -> std::result::Result<(), String> {
        let (table, release) = Self::original_internal_registration();
        unsafe {
            native_framework::native_local_services::add_service(
                "android.app.usage.UsageStatsManagerInternal",
                Arc::into_raw(self.clone()).cast_mut().cast(),
                (table as *const crate::native_usage_stats_internal_client::UsageStatsInternalTable).cast(),
                release,
            )
        }
        .map_err(|error| error.to_string())
    }

    /// Original LocalService delegate; the tracker assigned during onStart remains the owner.
    pub fn report_notification_removed(&self, package: &str, user: i32, elapsed: i64)
        -> std::result::Result<(), CallbackFailure> {
        let tracker = lock(&self.start).response_stats.clone()
            .ok_or_else(|| CallbackFailure::from_boxed(unfinished(
                "reportNotificationRemoved before ResponseStats constructor")))?;
        tracker.report_notification_removed(package, user, elapsed)
    }

    /// Original LocalService posted report; no service mLock, identity clear or Handler post.
    pub fn report_notification_posted(&self, package: &str, user: i32, elapsed: i64)
        -> std::result::Result<(), CallbackFailure> {
        let tracker = lock(&self.start).response_stats.clone()
            .ok_or_else(|| CallbackFailure::from_boxed(unfinished(
                "reportNotificationPosted before ResponseStats constructor")))?;
        tracker.report_notification_posted(package, user, elapsed)
    }

    /// Original LocalService updated report to the original tracker instance.
    pub fn report_notification_updated(&self, package: &str, user: i32, elapsed: i64)
        -> std::result::Result<(), CallbackFailure> {
        let tracker = lock(&self.start).response_stats.clone()
            .ok_or_else(|| CallbackFailure::from_boxed(unfinished(
                "reportNotificationUpdated before ResponseStats constructor")))?;
        tracker.report_notification_updated(package, user, elapsed)
    }

    fn send(self: &Arc<Self>, message: Message, delay: u64) -> Result<()> {
        let options = MessageOptions { what: message.what(), ..MessageOptions::default() };
        match self.handler()?.typed(Arc::new(Dispatcher(self.clone()))).send_delayed(message, delay, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Original void send ignores false.
            Err(HandlerError::CallbackFailed(error)) => Err(Box::new(error)),
            Err(error) => Err(error.into()),
        }
    }

    /// LocalService.reportEvent's current device/standby-event consumer. Null package is a warning,
    /// not an empty package event. The original caller's identity is not cleared here.
    pub fn report_event(self: &Arc<Self>, package: Option<&str>, user: i32, kind: i32) -> Result<()> {
        let Some(package) = package else {
            warning(format!("Event reported without a package name, eventType:{kind}"));
            return Ok(());
        };
        self.report_or_queue(user, proto::Event::simple(package.to_owned(),
            elapsed_realtime(), kind, 0))
    }

    /// Original nonnull component overload. All supplied fields are copied into the same
    /// UsageEvents.Event before the existing unlocked H or locked-user queue path.
    pub fn report_activity_event(self: &Arc<Self>, component: &native_intent::ComponentName,
        user: i32, kind: i32, instance: i32, task_root: Option<&native_intent::ComponentName>)
        -> Result<()> {
        let mut event = proto::Event::simple(component.package_name().to_owned(),
            elapsed_realtime(), kind, 0);
        event.class_name = Some(component.class_name().to_owned());
        event.instance_id = instance;
        event.task_root_package = task_root.map(|root| root.package_name().to_owned());
        event.task_root_class = task_root.map(|root| root.class_name().to_owned());
        self.report_or_queue(user, event)
    }

    /// LocalService.reportConfigurationChange constructs a private Event copy before either
    /// posting H.MSG_REPORT_EVENT or retaining it in the locked-user pending queue.
    pub fn report_configuration_change(self: &Arc<Self>, configuration: Configuration,
        user: i32) -> Result<()> {
        let mut event = proto::Event::simple("android".to_owned(), elapsed_realtime(), 5, 0);
        event.configuration = Some(configuration);
        self.report_or_queue(user, event)
    }

    pub fn report_standby_change(self: &Arc<Self>, package: &str, user: i32,
        bucket: i32, reason: i32) -> Result<()> {
        self.report_or_queue(user, proto::Event::simple(package.to_owned(),
            elapsed_realtime(), 11, (bucket << 16) | (reason & 0xffff)))
    }

    /// Original LocalService creates type12 after its nullable channel validation and sends
    /// it through the existing report-or-locked-queue path with the elapsed-time timestamp.
    pub fn report_interruptive_notification(self: &Arc<Self>, package: &str,
        channel: Option<&str>, user: i32) -> Result<()> {
        let Some(channel) = channel else {
            warning("Event reported without a package name or a channel ID".to_owned());
            return Ok(());
        };
        let mut event = proto::Event::simple(package.to_owned(), elapsed_realtime(), 12, 0);
        event.notification_channel_id = Some(channel.to_owned());
        self.report_or_queue(user, event)
    }

    fn report_or_queue(self: &Arc<Self>, user: i32, event: proto::Event) -> Result<()> {
        let event = Arc::new(Mutex::new(event));
        if lock(&self.unlocked_users).contains(&user) {
            return self.send(Message::Report(user, event), 0);
        }
        let _monitor = self.state_monitor.enter();
        self.queue_locked(&mut lock(&self.state), user, event)
    }

    /// H.MSG_REPORT_EVENT. The original instant-app lookup is outside mLock; conversion,
    /// global component usage or the user's intervals update inside the same recursive
    /// monitor. Listeners run only after mLock is released. The original shared default
    /// arm is not a per-kind allowlist; unpaired specialized state/payload arms stay explicit.
    fn report_unlocked_event(self: &Arc<Self>, user: i32, shared: SharedEvent) -> Result<()> {
        let kind = lock(&shared).kind;
        if matches!(kind, 1 | 2 | 23 | 24) {
            return self.report_activity_unlocked(user, shared);
        }
        if matches!(kind, 7 | 8 | 9 | 19..=22 | 30) {
            // These have dedicated UsageStats accounting or event payloads, not the
            // common default update. No current startup producer invokes these arms.
            return Err(unfinished(&format!(
                "specialized reportEvent(type={kind}) accounting/payload is not paired")));
        }
        let package_manager = lock(&self.start).package_manager_internal.clone()
            .ok_or_else(|| unfinished("reportEvent PackageManagerInternal lookup"))?;
        let package = lock(&shared).package.clone();
        let instant = package_manager.is_package_ephemeral(user, &package)?;
        let mut event = lock(&shared);
        if instant {
            event.flags |= 1; // UsageEvents.Event.FLAG_IS_PACKAGE_INSTANT_APP.
        }
        {
            let _monitor = self.state_monitor.enter();
            let mut state = lock(&self.state);
            if !lock(&self.unlocked_users).contains(&user) {
                native_log_wtf::wtf(native_log_output::SYSTEM, TAG,
                    &format!("Failed to report event for locked user {user} ({}/{} eventType:{} instanceId:{})",
                        event.package, event.class_name.as_deref().unwrap_or("null"),
                        event.kind, event.instance_id), None);
                return Ok(());
            }
            let notify;
            if event.kind != 31 {
                let Some(Some(user_service)) = state.user_states.get_mut(&user) else {
                    native_log_wtf::wtf(native_log_output::SYSTEM, TAG,
                        &format!("Failed to fetch usage stats service for user {user}. The user might not have been initialized yet."), None);
                    return Ok(());
                };
                let reloaded = || self.app_standby()?.post_one_time_check_idle_states()
                    .map_err(|error| error.into());
                let updated = || self.send(Message::Flush, FLUSH_INTERVAL);
                notify = if event.kind == 5 {
                    user_service.report_configuration_change(&mut event, reloaded, updated)?
                } else if matches!(event.kind, 15..=18) {
                    user_service.report_device_state(&mut event, reloaded, updated)?
                } else { user_service.report_default_event(&mut event, reloaded, updated)? };
                drop(state);
            } else {
                let actual_system_time = current_time_millis();
                if time_correction_enabled() {
                    let actual_realtime = elapsed_realtime();
                    let expected = actual_realtime.wrapping_sub(state.real_time_snapshot)
                        .wrapping_add(state.system_time_snapshot);
                    let difference = actual_system_time.wrapping_sub(expected);
                    // Java Math.abs(Long.MIN_VALUE) remains negative.
                    if difference.wrapping_abs() > TIME_CHANGE_THRESHOLD_MILLIS {
                        native_log_output::info(native_log_output::SYSTEM, TAG,
                            &format!("Time changed in by {} seconds", difference / 1000));
                        state.real_time_snapshot = actual_realtime;
                        state.system_time_snapshot = actual_system_time;
                    }
                }
                event.elapsed = event.elapsed.wrapping_sub(state.real_time_snapshot).max(0)
                    .wrapping_add(state.system_time_snapshot);
                proto::put(&mut state.component_usage, event.package.clone(), event.elapsed, false);
                let Some(Some(user_service)) = state.user_states.get_mut(&user) else {
                    native_log_wtf::wtf(native_log_output::SYSTEM, TAG,
                        &format!("Failed to fetch usage stats service for user {user}. The user might not have been initialized yet."), None);
                    return Ok(());
                };
                notify = user_service.report_component_used(&event.package, event.elapsed,
                    || self.app_standby()?.post_one_time_check_idle_states().map_err(Into::into),
                    || self.send(Message::Flush, FLUSH_INTERVAL))?;
                drop(state);
            }
            drop(event);
            if notify { self.send(Message::Flush, FLUSH_INTERVAL)?; }
        }
        self.notify_usage_event_listeners(user, &event_reference::from_shared(shared))
    }
    #[allow(dead_code)]
    fn notify_usage_event_listeners(&self, user: i32, event: &UsageEvent) -> Result<()> {
        // This is invoked only AFTER UserUsageStatsService.reportEvent under mLock has
        // completed and mLock is released. Configuration and component-used events can now
        // reach it; unsupported event types still stop at their explicit Handler gate.
        unsafe extern "C" fn receive(out: *mut c_void, status: StatusRef) {
            *out.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
        }
        // Original synchronized(mUsageEventListeners) is recursive. A separate short Vec lock
        // must not span the callback: the listener can register/remove on the same thread.
        // Keep the original entry-count snapshot but resolve each valueAt(i) at its turn.
        let _monitor = self.usage_event_listener_monitor.enter();
        let size = lock(&self.usage_event_listeners).len();
        for index in 0..size {
            let listener = lock(&self.usage_event_listeners).get(index).cloned()
                .ok_or_else(|| unfinished("Usage listener ArraySet changed during indexed callback"))?;
            let mut result = None;
            unsafe { (listener.0.invoke)(listener.0.context, user, event.as_reference(), receive,
                (&mut result as *mut Option<binder::Result<()>>).cast()); }
            if let Err(error) = result.expect("paired UsageStats event listener callback") {
                return Err(Box::new(callback_failure(Box::new(error))));
            }
        }
        Ok(())
    }
    /// Original H.MSG_NOTIFY_ESTIMATED_LAUNCH_TIMES_CHANGED callback loop for one package,
    /// after that H has queried the new estimate. The producer of H.MSG9 and the getter's
    /// AppStandby/CE dependencies are separate later gates; registration itself never invokes
    /// this method. CopyOnWrite snapshots preserve insertion order and in-flight references.
    pub fn invoke_estimated_launch_time_changed(&self, user: i32, package: &str,
        new_estimated_launch_time: i64) -> Result<()> {
        unsafe extern "C" fn receive(out: *mut c_void, status: StatusRef) {
            *out.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
        }
        let listeners = lock(&self.launch_time_listeners).clone();
        for listener in &listeners {
            let mut result = None;
            unsafe { (listener.0.invoke)(listener.0.context, user, package.as_ptr(),
                package.len(), new_estimated_launch_time, receive,
                (&mut result as *mut Option<binder::Result<()>>).cast()); }
            if let Err(error) = result.expect("paired UsageStats estimated-launch listener callback") {
                return Err(Box::new(callback_failure(Box::new(error))));
            }
        }
        Ok(())
    }
    fn queue_locked(self: &Arc<Self>, state: &mut State, user: i32, event: SharedEvent) -> Result<()> {
        let events = state.reported_events.entry(user).or_default();
        events.push(event);
        if events.len() == 1 { self.send(Message::Flush, FLUSH_INTERVAL)?; }
        Ok(())
    }

    pub fn on_user_starting(&self, user: i32) {
        let _monitor = self.state_monitor.enter();
        lock(&self.state).user_states.insert(user, None);
    }

    /// Original SystemService.onUserUnlocking only obtains H/MSG_UNLOCKED_USER (what=5) and
    /// posts it; installed-package queries and CE initialization happen later on that H.
    /// The ignored `Handler.sendMessage` false result is not promoted to a new readiness gate.
    pub fn post_user_unlocking(self: &Arc<Self>, user: i32) -> Result<()> {
        self.send(Message::UnlockUser(user), 0)
    }

    /// `loadPendingEventsLocked` builds a temporary list per sorted AtomicFile and merges it
    /// only after that file's entire read/parse/close succeeds. A corrupt file cannot erase
    /// earlier files' events or leak its own partially decoded events into the replay queue.
    /// This is called only after MSG5's original JobScheduler and DPMS predecessors complete.
    fn load_pending_events_locked(&self, user: i32, pending: &mut Vec<proto::Event>) -> Result<()> {
        let directory = self.data_directory.join("system_de").join(user.to_string())
            .join("usagestats");
        let Some(mut files) = file(&directory)?.list_files().map_err(io::Error::from)? else {
            return Ok(());
        };
        files.sort_by(|left, right| left.as_utf16().cmp(right.as_utf16()));
        for entry in files {
            let pathname = String::from_utf16(entry.as_utf16()).map_err(|cause|
                io::Error::new(io::ErrorKind::InvalidData, cause))?;
            let path = PathBuf::from(pathname);
            let read = (|| -> Result<Vec<proto::Event>> {
                let mut input = open_atomic_read(&path)?;
                let primary: Result<Vec<proto::Event>> = (|| {
                    let mut bytes = Vec::new();
                    input.read_to_end(&mut bytes)?;
                    proto::read_pending(&bytes)
                })();
                let close = input.close().map_err(|cause| callback_failure(Box::new(cause)));
                match (primary, close) {
                    (Ok(events), Ok(())) => Ok(events),
                    (Err(primary), Ok(())) => Err(primary),
                    (Ok(_), Err(close)) => Err(Box::new(close)),
                    (Err(primary), Err(close)) => {
                        let primary = callback_failure(primary);
                        let Some(readout) = native_framework::native_throwable_sdk::borrowed_readout(&primary) else {
                            // Both actual failures remain held. Unknown Native primary cannot
                            // acquire an invented Exception/suppressed representation.
                            return Err(Box::new(primary));
                        };
                        let Some(cause) = native_framework::native_throwable_sdk::retained_cause(&close) else {
                            return Err(Box::new(primary));
                        };
                        match unsafe { native_framework::native_throwable_sdk::add_suppressed(readout, cause) } {
                            Ok(()) => Err(Box::new(primary)),
                            Err(failure) => Err(Box::new(failure)),
                        }
                    },
                }
            })();
            match read {
                Ok(events) => pending.extend(events),
                Err(cause) if pending_file_caught(cause.as_ref()) => error(format!(
                    "Could not read {} for user {user}", path.display())),
                Err(cause) => {
                    let failure = callback_failure(cause);
                    if native_framework::native_throwable_sdk::is_exception(&failure) {
                        error(format!("Could not read {} for user {user}", path.display()));
                    } else { return Err(Box::new(failure)); }
                },
            }
        }
        Ok(())
    }

    fn dispatch_user_unlocked(self: &Arc<Self>, user: i32) -> Result<()> {
        // Transfer the actual producer once before Java catch(Exception) membership is read.
        // Known SDK/Parcel errors keep their declared class; MissingOwner/unknown stay opaque.
        let result = self.on_user_unlocked(user).map_err(|cause|
            Box::new(callback_failure(cause)) as Box<dyn std::error::Error + Send + Sync>);
        match result {
            Ok(()) => Ok(()),
            // A missing Native owner is not an original Java Exception. Never let H's
            // stopped-user recovery convert our explicit implementation gate into success.
            Err(cause) if !unlock::is_exception(cause.as_ref()) => Err(cause),
            // The currently reached installed-package query throws a Binder exception. Other
            // future CE failures need their Throwable class paired before they enter this catch.
            Err(cause) => {
                // API-34 H catches Exception, asks the same Context UserManager whether the
                // user is still unlocked, rethrows the original failure if true, and logs only
                // when it was stopped/removed. A failed UserManager query replaces the prior
                // exception, just as an exception thrown by the catch block would.
                let user_manager = lock(&self.start).user_manager.clone()
                    .ok_or_else(|| binder::Status::new_exception_str(
                        binder::ExceptionCode::NULL_POINTER,
                        Some("UsageStatsService H mUserManager is null")))?;
                if user_manager.is_user_unlocked(user)? { Err(cause) }
                else {
                    warning(format!("Attempted to unlock stopped or removed user {user}"));
                    Ok(())
                }
            },
        }
    }

    fn get_installed_packages(&self, user: i32) -> Result<Option<HashMap<String, i64>>> {
        let package_manager = lock(&self.start).package_manager.clone();
        let Some(package_manager) = package_manager else { return Ok(None); };
        let packages = package_manager.usage_stats_installed_packages_as_user(user)?;
        let mut installed = HashMap::with_capacity(packages.len());
        for package in packages.into_iter().rev() {
            installed.insert(package.packageName, package.firstInstallTimeMillis);
        }
        // The CE initializer is still gated before it can enumerate this map. At that boundary
        // retain Java HashMap's observable iteration/bucket order if the initializer depends on
        // it; Rust's randomized iteration is not evidence of an equivalent later traversal.
        Ok(Some(installed))
    }

    pub fn on_user_stopping(self: &Arc<Self>, user: i32) -> Result<()> {
        let _monitor = self.state_monitor.enter();
        let mut state = lock(&self.state);
        if !lock(&self.unlocked_users).contains(&user) {
            return self.persist_pending_locked(&mut state, user);
        }
        drop(state);
        self.report_unlocked_event(user,
            Arc::new(Mutex::new(proto::Event::simple(
                "android".to_owned(), elapsed_realtime(), 29, 0))))?;
        let mut state = lock(&self.state);
        if let Some(Some(service)) = state.user_states.get_mut(&user) {
            service.user_stopped()?;
        }
        lock(&self.unlocked_users).remove(&user);
        state.user_states.insert(user, None);
        drop(state);
        let queue = lock(&self.launch_time_alarms).get(&user).cloned();
        if let Some(queue) = queue {
            queue.remove_all_alarms();
            lock(&self.launch_time_alarms).remove(&user);
        }
        Ok(())
    }

    fn load_global_component_usage(&self) -> Result<()> {
        let _monitor = self.state_monitor.enter();
        let mut state = lock(&self.state);
        let mut path = self.data_directory.join("system/usagestats").join(GLOBAL_FILE);
        if !atomic_file_exists(&path)? {
            path = self.data_directory.join("system_de/usagestats").join(GLOBAL_FILE);
            if !atomic_file_exists(&path)? { return Ok(()); }
            native_log_output::info(native_log_output::SYSTEM, TAG,
                "Reading globalcomponentusage file from old location");
        }
        let read = || -> Result<Vec<(String, i64)>> {
            let mut input = open_atomic_read(&path)?;
            let mut bytes = Vec::new();
            input.read_to_end(&mut bytes)?;
            let values = proto::read_global(&bytes)?;
            input.close().map_err(|cause| cause.into_io())?;
            Ok(values)
        };
        match read() {
            Ok(values) => for (name, time) in values { proto::put(&mut state.component_usage, name, time, true); },
            Err(cause) if uncaught(cause.as_ref()) => return Err(cause),
            Err(_) => error(format!("Could not read {}", path.display())),
        }
        Ok(())
    }

    fn persist_pending_locked(&self, state: &mut State, user: i32) -> Result<()> {
        let Some(events) = state.reported_events.get_mut(&user) else { return Ok(()); };
        if events.is_empty() { return Ok(()); }
        let de = self.data_directory.join("system_de").join(user.to_string());
        let directory = de.join("usagestats");
        let target = file(&directory)?;
        if !target.mkdir().map_err(io::Error::from)? && !target.exists().map_err(io::Error::from)? {
            if file(&de)?.exists().map_err(io::Error::from)? { error(format!("Failed to create {}", directory.display())); }
            else {
                warning(format!("User {user} was already removed! Discarding pending events"));
                events.clear();
            }
            return Ok(());
        }
        let path = directory.join(format!("pendingevents_{}", current_time_millis()));
        if atomic_output(&path, || proto::pending(events.iter().map(|event| lock(event))),
            &format!("Failed to write {} for user {user}", path.display()))? {
            events.clear();
        }
        Ok(())
    }

    fn flush_to_disk(self: &Arc<Self>) -> Result<()> {
        {
            let _monitor = self.state_monitor.enter();
            let mut state = lock(&self.state);
            let event = proto::Event::simple("android".to_owned(), elapsed_realtime(), 25, 0);
            let users: Vec<i32> = state.user_states.keys().copied().collect();
            for &user in &users {
                // Original reportEventToAllUserId makes a distinct Event and uses the same
                // report-or-queue ingress. Unlocked users post MSG0, not synchronous report.
                let copy = Arc::new(Mutex::new(event.clone()));
                if lock(&self.unlocked_users).contains(&user) {
                    drop(state);
                    self.send(Message::Report(user, copy), 0)?;
                    state = lock(&self.state);
                } else { self.queue_locked(&mut state, user, copy)?; }
            }
            for user in users {
                if lock(&self.unlocked_users).contains(&user) {
                    if let Some(Some(service)) = state.user_states.get_mut(&user) {
                        service.persist_active_stats()?;
                    }
                    continue;
                }
                self.persist_pending_locked(&mut state, user)?;
            }
            self.handler()?.remove_messages(1);
        }
        self.app_standby()?.flush_to_disk().map_err(|e|
            io::Error::new(io::ErrorKind::Other, e).into())
    }
}

// Preserve startWrite -> serialize -> finishWrite -> null; failure invokes failWrite, including
// an allocation failure, but only Exception-like failures are swallowed by the original catch.
fn atomic_output(path: &Path, encode: impl FnOnce() -> Result<Vec<u8>>,
    failure_message: &str) -> Result<bool> {
    let mut stream = None;
    let write = (|| -> Result<()> {
        stream = Some(start_atomic_write(path)?.0);
        let bytes = encode()?;
        stream.as_mut().expect("startWrite assigned stream").write_all(&bytes)?;
        finish_atomic_write(path, stream.as_ref().expect("startWrite assigned stream"))?;
        stream = None;
        Ok(())
    })();
    // catch precedes finally in the original, including its logging order.
    let propagate = write.as_ref().err().map_or(false, |cause| uncaught(cause.as_ref()));
    if write.is_err() && !propagate { error(failure_message.to_owned()); }
    if let Some(stream) = stream { fail_atomic_write(path, &stream)?; }
    let succeeded = write.is_ok();
    if propagate { write?; }
    Ok(succeeded)
}


#[cfg(native_services_image)]
use native_framework::{native_atomic_file, native_configuration, native_context_abi, native_proto_input, native_proto_output, native_system_properties};
