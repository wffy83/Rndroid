// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkStatsService's original construction and phase-550 owner. The same instance owns
//! its recorders, observers, Binder callbacks and lifecycle; incomplete branches must remain
//! explicit rather than being published as successful behavior.
// Retain original Throwable/output-result leases in their owning error variants. Boxing every
// Result site solely for Clippy would add an allocation on the exception path.
#![allow(clippy::result_large_err)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_system_clock_client;
use crate::dependencies::{should_run_comparison, ComparisonError, Counter, Dependencies};
use crate::non_monotonic_observer::DropBoxNonMonotonicObserver;
use crate::recorder::{CombiningFailure, NetworkStatsRecorder};
use crate::settings::{Config, DefaultNetworkStatsSettings};
use crate::{factory::NetworkStatsFactory, interface_map_updater::InterfaceMapUpdater,
    maps::StatsMaps, observers::{DataUsageRequest, NetworkStatsObservers,
        ObserverRegistrationError, UsageCallback},
    settings_observer::{CombineSubtypeSettings, SettingsObserver},
    sk_destroy_listener::SkDestroyListener,
    subscriptions_monitor::{NetworkStatsSubscriptionsMonitor, RatTypeDelegate}};
use native_context_sdk::{Context as NativeApplicationContext, AlarmManager as NativeContextAlarmManager};
use native_context_sdk::{BroadcastDelivery, BroadcastPendingResult,
    Error as ContextReceiverError, NativeBroadcastReceiver, NativeBroadcastReceiverObject,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use native_file_path_client::FilePath;
use native_framework::native_file_rotator::{Error as RotatorError, FileRotator};
use native_event_log_client::{write_event_array, EventItem};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerThread,
    MessageOptions, TypedEventDispatcher, THREAD_PRIORITY_DEFAULT};
use native_throwable_print_abi::{BorrowedException, Cause};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{Interface, SpIBinder, Status, StatusCode, WpIBinder};
use native_framework_binder_client::{attach_interface, LocalInterface};
use native_network_stats_manager_client::usage_abi::{LocalStatsService, LocalUsageCallback,
    NormalizedRequest, RequestRef, SERVICE_DESCRIPTOR, CALLBACK_DESCRIPTOR};
use once_cell::sync::Lazy;
use std::{error::Error as StdError, ffi::c_void, fmt, io,
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}};

/// The original receiver-null exception at NetworkStatsRecorder's constructor, which occurs
/// after both `getSystemService(DROPBOX_SERVICE)` and FileRotator construction have completed.
pub struct NullRecorderDropBox(CallbackFailure);
impl NullRecorderDropBox {
    fn new() -> Self { Self(native_throwable_sdk::null_pointer_failure()) }
    /// Borrows the original null receiver at its original constructor position.
    pub fn readout(&self) -> BorrowedException {
        native_throwable_sdk::borrowed_readout(&self.0).unwrap_or(BorrowedException::UNAVAILABLE)
    }
    fn into_cause(self) -> Cause {
        native_throwable_sdk::retained_cause(&self.0)
            .expect("specific constructor retains its original Throwable")
    }
}
impl fmt::Display for NullRecorderDropBox {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("java.lang.NullPointerException")
    }
}
impl fmt::Debug for NullRecorderDropBox {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, out)
    }
}
impl StdError for NullRecorderDropBox {}

/// Original `buildRecorder` producer failures in evaluation order.
pub enum RecorderBuildError {
    /// The Context cached-system-service lookup failed before FileRotator construction.
    Context(CallbackFailure),
    /// The FileRotator constructor failed after the Context query.
    Rotator(RotatorError<CombiningFailure>),
    /// Recorder.requireNonNull(dropBox) failed after FileRotator construction.
    NullDropBox(NullRecorderDropBox),
}
impl fmt::Display for RecorderBuildError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Context(error) => error.fmt(out),
            Self::Rotator(_) => out.write_str("FileRotator construction failed"),
            Self::NullDropBox(error) => error.fmt(out),
        }
    }
}
impl fmt::Debug for RecorderBuildError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, out)
    }
}
impl StdError for RecorderBuildError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Context(error) => Some(error),
            Self::Rotator(_) => None,
            Self::NullDropBox(error) => Some(error),
        }
    }
}
impl RecorderBuildError {
    fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Context(error) => error,
            Self::Rotator(error) => cause_callback_failure(error.into_cause()),
            Self::NullDropBox(error) => cause_callback_failure(error.into_cause()),
        }
    }
}

/// One original `NetworkStatsService.buildRecorder` call. The result does not cache DropBox
/// between recorder constructions; Context's own CachedServiceFetcher retains the shared
/// manager. The null check stays inside the Recorder-constructor position, after FileRotator.
pub fn build_recorder(
    context: &NativeApplicationContext,
    observer: Arc<DropBoxNonMonotonicObserver>,
    prefix: &str,
    config: Config,
    include_tags: bool,
    base_dir: &FilePath,
    wipe_on_error: bool,
) -> Result<NetworkStatsRecorder<DropBoxNonMonotonicObserver>, RecorderBuildError> {
    let dropbox = context
        .dropbox_manager()
        .map_err(|error| RecorderBuildError::Context(error.into_callback_failure()))?;
    let rotator = FileRotator::new::<CombiningFailure>(
        base_dir.clone(),
        prefix.to_utf16_vec(),
        config.rotate_age_millis,
        config.delete_age_millis,
    )
    .map_err(RecorderBuildError::Rotator)?;
    let dropbox =
        dropbox.ok_or_else(|| RecorderBuildError::NullDropBox(NullRecorderDropBox::new()))?;
    Ok(NetworkStatsRecorder::new(
        rotator,
        observer,
        dropbox,
        prefix.to_owned(),
        config.bucket_duration,
        include_tags,
        wipe_on_error,
    ))
}

/// Counter fields are assigned individually in the same order as the original try block;
/// a later creation failure leaves the earlier fields set on the service instance.
#[derive(Default)]
pub struct MigrationCounters {
    /// First constructor result: import.attempts.
    pub attempts: Option<crate::persistent_int::PersistentInt>,
    /// Second constructor result: import.successes.
    pub successes: Option<crate::persistent_int::PersistentInt>,
    /// Third constructor result: import.fallbacks.
    pub fallbacks: Option<crate::persistent_int::PersistentInt>,
}

/// The original migration prefix can finish without opening legacy files. A non-early branch
/// is reported to the caller so it cannot publish readiness before its importer is connected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MigrationGate {
    /// DeviceConfig keeps stats in the legacy system directory.
    SkippedStoreOutsideApex,
    /// An I/O error while creating the counters was caught by the original migration guard.
    SkippedCounterCreation,
    /// An I/O error while reading the counters was caught by the original migration guard.
    SkippedCounterRead,
    /// The configured attempt target has already been reached.
    SkippedTargetReached,
    /// Legacy import must run with the observed counters and comparison setting.
    ImportRequired {
        /// The configured number of import attempts.
        target_attempts: i32,
        /// Attempts already persisted before this invocation.
        attempts: i32,
        /// Fallbacks already persisted before this invocation.
        fallbacks: i32,
        /// Whether the original comparison resource enables a dry-run comparison.
        run_comparison: bool,
        /// Whether this invocation must avoid replacing the current stats files.
        dry_run_only: bool,
    },
}

/// A migration-prefix failure that the original I/O catch does not consume.
pub enum MigrationPrefixError {
    /// DeviceConfig lookup failed.
    Config(binder::Status),
    /// A counter failed outside the original I/O catch class.
    Counter(crate::persistent_int::CounterError),
    /// The selected comparison resource or fallback failed.
    Comparison(ComparisonError),
    /// Logging a caught I/O failure failed.
    Log(native_log_wtf::LogPrintFailure),
}
impl fmt::Display for MigrationPrefixError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(error) => error.fmt(out),
            Self::Counter(error) => error.fmt(out),
            Self::Comparison(error) => error.fmt(out),
            Self::Log(error) => error.fmt(out),
        }
    }
}
impl fmt::Debug for MigrationPrefixError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, out) }
}
impl StdError for MigrationPrefixError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Config(error) => Some(error),
            Self::Counter(error) => Some(error),
            Self::Comparison(error) => Some(error),
            Self::Log(error) => Some(error),
        }
    }
}
impl MigrationCounters {
    /// Executes only the original three constructor assignments. The caller handles the
    /// original `catch (IOException)` around this entire block, preserving partial fields.
    pub fn create(
        &mut self,
        dependencies: &Dependencies,
        stats_dir: &FilePath,
    ) -> Result<(), crate::persistent_int::CounterError> {
        self.attempts = Some(dependencies.create_persistent_counter(stats_dir, Counter::Attempts)?);
        self.successes =
            Some(dependencies.create_persistent_counter(stats_dir, Counter::Successes)?);
        self.fallbacks =
            Some(dependencies.create_persistent_counter(stats_dir, Counter::Fallbacks)?);
        Ok(())
    }

    /// `maybeUpgradeLegacyStatsLocked` through its exact early-return decision. The three
    /// fields are assigned one by one; caught I/O failures retain any earlier assignments.
    pub fn decide(
        &mut self, dependencies: &Dependencies, stats_dir: &FilePath,
        context: &NativeApplicationContext,
    ) -> Result<MigrationGate, MigrationPrefixError> {
        if !dependencies.store_files_in_apex_data().map_err(MigrationPrefixError::Config)? {
            return Ok(MigrationGate::SkippedStoreOutsideApex);
        }
        if let Err(error) = self.create(dependencies, stats_dir) {
            if !error.is_io() { return Err(MigrationPrefixError::Counter(error)); }
            unsafe { native_log_wtf::wtf_exception(native_log_wtf::MAIN,
                "NetworkStats", "Failed to create persistent counters, skip.",
                error.into_cause()) }.map_err(MigrationPrefixError::Log)?;
            return Ok(MigrationGate::SkippedCounterCreation);
        }
        let target_attempts = dependencies.import_legacy_target_attempts()
            .map_err(MigrationPrefixError::Config)?;
        let attempts = match self.attempts.as_ref().expect("assigned before target read").get() {
            Ok(value) => value,
            Err(error) if error.is_io() => {
                unsafe { native_log_wtf::wtf_exception(native_log_wtf::MAIN,
                    "NetworkStats", "Failed to read counters, skip.",
                    error.into_cause()) }.map_err(MigrationPrefixError::Log)?;
                return Ok(MigrationGate::SkippedCounterRead);
            }
            Err(error) => return Err(MigrationPrefixError::Counter(error)),
        };
        let fallbacks = match self.fallbacks.as_ref().expect("assigned before target read").get() {
            Ok(value) => value,
            Err(error) if error.is_io() => {
                unsafe { native_log_wtf::wtf_exception(native_log_wtf::MAIN,
                    "NetworkStats", "Failed to read counters, skip.",
                    error.into_cause()) }.map_err(MigrationPrefixError::Log)?;
                return Ok(MigrationGate::SkippedCounterRead);
            }
            Err(error) => return Err(MigrationPrefixError::Counter(error)),
        };
        let run_comparison = should_run_comparison(context)
            .map_err(MigrationPrefixError::Comparison)?;
        let dry_run_only = fallbacks != 0 && run_comparison && attempts >= target_attempts;
        if attempts >= target_attempts && !dry_run_only {
            return Ok(MigrationGate::SkippedTargetReached);
        }
        Ok(MigrationGate::ImportRequired { target_attempts, attempts, fallbacks,
            run_comparison, dry_run_only })
    }
}

const TAG: &str = "NetworkStats";
// NetworkStatsService's LOGD/LOGV fields are evaluated once at class initialization,
// before create() evaluates its first Context lookup. Keep the same shared liblog result.
static LOG_LEVELS: Lazy<(bool, bool)> = Lazy::new(|| (
    native_log_output::is_loggable(TAG, 3),
    native_log_output::is_loggable(TAG, 2),
));
const MSG_NOTIFY_NETWORK_STATUS: i32 = 3;
const MSG_PERFORM_POLL: i32 = 1;
const MSG_PERFORM_POLL_REGISTER_ALERT: i32 = 2;
const MSG_BROADCAST_NETWORK_STATS_UPDATED: i32 = 4;
const ACTION_NETWORK_STATS_UPDATED: &str = "com.android.server.action.NETWORK_STATS_UPDATED";
const READ_NETWORK_USAGE_HISTORY: &str = "android.permission.READ_NETWORK_USAGE_HISTORY";
const NETWORK_STACK_PERMISSION: &str = "android.permission.NETWORK_STACK";
const MAINLINE_NETWORK_STACK_PERMISSION: &str = "android.permission.MAINLINE_NETWORK_STACK";
const LOG_TAG_NETSTATS_MOBILE_SAMPLE: i32 = 51100;
const LOG_TAG_NETSTATS_WIFI_SAMPLE: i32 = 51101;
const STATS_PER_IFACE: i32 = 0;
const STATS_PER_UID: i32 = 1;
const FLAG_PERSIST_NETWORK: i32 = 0x1;
const FLAG_PERSIST_UID: i32 = 0x2;
const FLAG_PERSIST_FORCE: i32 = 0x100;

/// A constructor requireNonNull failure at the original field assignment position.
pub struct MissingService {
    name: &'static str,
    failure: CallbackFailure,
}
impl MissingService {
    fn new(name: &'static str) -> Self {
        Self { name, failure: native_throwable_sdk::null_pointer_message(
            Some(&name.to_utf16_vec())) }
    }
    /// Borrows the same creation-site null-service Throwable.
    pub fn readout(&self) -> BorrowedException {
        native_throwable_sdk::borrowed_readout(&self.failure).unwrap_or(BorrowedException::UNAVAILABLE)
    }
    fn into_cause(self) -> Cause {
        native_throwable_sdk::retained_cause(&self.failure)
            .expect("specific constructor retains its original Throwable")
    }
}
impl fmt::Display for MissingService {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "java.lang.NullPointerException: {}", self.name)
    }
}
impl fmt::Debug for MissingService {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, out) }
}
impl StdError for MissingService {}

/// `readNetworkStatsUidDetail`/`readNetworkStatsSummaryXt` wrap Factory IOException in
/// IllegalStateException(IOException) at the service boundary before bootstrap/poll catch.
/// Both native leaf and wrapper keep their own captured exception identity for Log.wtf.
fn factory_illegal_state_cause(error: io::Error) -> Result<Cause, CallbackFailure> {
    let message: Vec<u16> = error.to_string().to_utf16_vec();
    let io_failure = native_throwable_sdk::io_message(Some(&message));
    let io_cause = native_throwable_sdk::retained_cause(&io_failure)
        .expect("specific constructor retains its original Throwable");
    let wrapper = native_throwable_sdk::illegal_state_cause(io_cause);
    native_throwable_sdk::retained_cause(&wrapper).ok_or(wrapper)
}

/// Transfer one producer-owned Throwable lease into shared Handler failure transport. This
/// preserves the original class, cause graph and creation-site stack without status inference.
fn cause_callback_failure(cause: Cause) -> CallbackFailure {
    let failure = native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload: cause.context,
            destroy: cause.release, describe: cause.describe },
        thread_death: cause.readout.operations.thread_death,
        print_stack: cause.print_stack,
        readout: cause.readout,
    };
    unsafe { CallbackFailure::from_uncaught(failure) }
}

/// The original factory/constructor operation that failed. No category is coerced to a
/// different constructor error merely to let system_server continue.
pub enum ServiceCreateError {
    /// AlarmManager lookup failed.
    Alarm(native_context_sdk::Error),
    /// PowerManager lookup failed.
    Power(native_context_sdk::Error),
    /// Wake-lock creation failed.
    WakeLock(native_context_sdk::Error),
    /// A Context-backed dependency failed.
    Context(CallbackFailure),
    /// Netd lookup failed.
    Netd(native_netd_client::NetdCallError),
    /// Registering the Netd alert observer failed.
    Alert(native_netd_client::NetdCallError),
    /// PowerManager was null at its original required field assignment.
    NullPower(MissingService),
    /// Netd was null at its original required field assignment.
    NullNetd(MissingService),
    /// AlarmManager was null at its original required field assignment.
    NullAlarm(MissingService),
    /// The shared BPF factory failed to initialize.
    Factory(native_connectivity_bpf_client::BpfInitializationError),
    /// The original stats-directory selection failed.
    StatsDirectory(crate::dependencies::StatsDirectoryError),
    /// The service HandlerThread failed to start.
    Thread(io::Error),
    /// Original Handler constructor failed on its nullable getLooper.
    Handler(CallbackFailure),
    /// The subscription monitor failed to construct.
    Subscriptions(crate::subscriptions_monitor::ConstructionError),
    /// The Context ContentResolver query failed.
    ContentResolver(native_context_sdk::Error),
    /// LocationPermissionChecker construction failed.
    Location(native_context_sdk::Error),
    /// Interface-map updater construction failed.
    Updater(CallbackFailure),
    /// Starting the interface-map updater failed.
    UpdaterStart(HandlerError),
    /// Opening one of the original BPF maps failed.
    Maps(crate::maps::MapOpenError),
    /// The shared BPF map owner failed after map opening.
    Bpf(native_connectivity_bpf_client::BpfInitializationError),
    /// Posting SkDestroy listener initialization failed.
    SkStartPost(HandlerError),
}
impl fmt::Display for ServiceCreateError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Alarm(e) | Self::Power(e) | Self::WakeLock(e) => e.fmt(out),
            Self::Context(e) | Self::Updater(e) => e.fmt(out),
            Self::Netd(e) | Self::Alert(e) => e.fmt(out),
            Self::NullPower(e) | Self::NullNetd(e) | Self::NullAlarm(e) => e.fmt(out),
            Self::Factory(e) | Self::Bpf(e) => e.fmt(out),
            Self::StatsDirectory(e) => e.fmt(out),
            Self::Thread(e) => e.fmt(out),
            Self::Handler(e) => e.fmt(out),
            Self::Subscriptions(e) => e.fmt(out),
            Self::ContentResolver(e) => e.fmt(out),
            Self::Location(e) => e.fmt(out),
            Self::UpdaterStart(e) | Self::SkStartPost(e) => e.fmt(out),
            Self::Maps(e) => e.fmt(out),
        }
    }
}
impl fmt::Debug for ServiceCreateError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, out) }
}
impl StdError for ServiceCreateError {}
impl ServiceCreateError {
    /// Preserve the originating Binder/Context Throwable when phase construction fails.
    /// Unclassified local producer errors retain their typed source, not a fabricated class.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Alarm(error) | Self::Power(error) | Self::WakeLock(error)
                | Self::ContentResolver(error) | Self::Location(error) => error.into_callback_failure(),
            Self::Context(error) | Self::Updater(error) | Self::Handler(error) => error,
            Self::Netd(error) | Self::Alert(error) =>
                status_callback_failure(error.into_status()),
            Self::NullPower(error) | Self::NullNetd(error) | Self::NullAlarm(error) =>
                cause_callback_failure(error.into_cause()),
            Self::StatsDirectory(crate::dependencies::StatsDirectoryError::Config(error)) =>
                status_callback_failure(error),
            Self::StatsDirectory(crate::dependencies::StatsDirectoryError::IllegalState(error)) =>
                cause_callback_failure(error.into_cause()),
            Self::StatsDirectory(crate::dependencies::StatsDirectoryError::File(error)) =>
                match error.into_policy_uncaught() {
                    Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                    Err(error) => CallbackFailure::new(error),
                },
            Self::Subscriptions(crate::subscriptions_monitor::ConstructionError::Listener(
                error)) => error,
            Self::Subscriptions(crate::subscriptions_monitor::ConstructionError::Context(
                error)) => error.into_callback_failure(),
            Self::Thread(error) => native_handler_runtime::callback_failure_from_io(error),
            Self::Maps(crate::maps::MapOpenError::Interface(error)) =>
                cause_callback_failure((*error).into_cause()),
            Self::Maps(crate::maps::MapOpenError::Logging(error)) =>
                CallbackFailure::new(*error),
            other => CallbackFailure::new(other),
        }
    }
}

type ServiceTask = Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>;
struct ServiceTaskDispatch;
impl TypedEventDispatcher<ServiceTask> for ServiceTaskDispatch {
    fn dispatch(&self, task: ServiceTask) {
        if let Err(error) = task() {
            native_log_output::error(native_log_output::MAIN, TAG,
                &format!("NetworkStats Handler callback failed: {error}"));
        }
    }
    fn try_dispatch(&self, task: ServiceTask) -> Result<(), CallbackFailure> { task() }
}
fn post_service_task(handler: &Handler,
    task: impl FnOnce() -> Result<(), CallbackFailure> + Send + 'static)
    -> Result<(), HandlerError> {
    post_service_message(handler, 0, task)
}
fn post_service_message(handler: &Handler, what: i32,
    task: impl FnOnce() -> Result<(), CallbackFailure> + Send + 'static)
    -> Result<(), HandlerError> {
    let typed = handler.typed(Arc::new(ServiceTaskDispatch));
    match typed.send(Box::new(task), MessageOptions { what,
        ..MessageOptions::default() }) {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(error) => Err(error),
    }
}

/// The constructor-created delegate schedules the original Handler message. The snapshot
/// state is owned by NetworkStatsService; a RAT event before the first network-status update
/// still posts, and that message observes the original null snapshot and returns.
struct RatDelegate {
    handler: Handler,
    settings: Arc<DefaultNetworkStatsSettings>,
    has_network_status: Arc<AtomicBool>,
}
impl RatTypeDelegate for RatDelegate {
    fn on_collapsed_rat_type_changed(&self, _subscriber_id: &str, _collapsed_rat_type: i32)
        -> Result<(), CallbackFailure> {
        self.handler.remove_messages(MSG_NOTIFY_NETWORK_STATUS);
        let has_network_status = Arc::clone(&self.has_network_status);
        let typed = self.handler.typed(Arc::new(ServiceTaskDispatch));
        let task: ServiceTask = Box::new(move || {
            if !has_network_status.load(Ordering::SeqCst) { return Ok(()); }
            Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "NetworkStatsService nonempty network-status replay is not connected")))
        });
        match typed.send_delayed(task, self.settings.poll_delay() as u64,
            MessageOptions { what: MSG_NOTIFY_NETWORK_STATUS, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}

/// This is one original NetworkStatsService instance. Recorders, migration counters and the
/// cached XT collection are updated under `stats_lock` in the same object; no second provider
/// or history authority is created for phase 550.
pub struct NetworkStatsService {
    context: NativeApplicationContext,
    netd: native_netd_client::NetdClient,
    alert_observer: native_netd_client::NetdAlertObserver,
    alarm: NativeContextAlarmManager,
    wake_lock: native_context_sdk::PowerWakeLock,
    clock: native_system_clock_client::BestClock,
    settings: Arc<DefaultNetworkStatsSettings>,
    factory: NetworkStatsFactory,
    observers: NetworkStatsObservers,
    non_monotonic_observer: Arc<DropBoxNonMonotonicObserver>,
    dependencies: Dependencies,
    stats_dir: FilePath,
    #[allow(dead_code)] // Retains the service Looper thread for this owner's lifetime.
    handler_thread: HandlerThread,
    handler: Handler,
    tether_listener: Arc<native_tethering_manager_client::UpstreamCallback>,
    receivers: Mutex<Vec<NativeBroadcastReceiverObject>>,
    poll_intent: Mutex<Option<native_context_sdk::NativePendingIntent>>,
    #[allow(dead_code)] // Retains registered subscription listeners until shutdown.
    subscriptions: NetworkStatsSubscriptionsMonitor,
    content_resolver: native_context_sdk::ContentResolver,
    settings_observer: SettingsObserver,
    #[allow(dead_code)] // Constructor-created owner, retained for callback/permission lifetime.
    location_permission_checker: native_framework::LocationPermissionChecker,
    #[allow(dead_code)] // Retains original map-update listener and Handler references.
    interface_map_updater: Arc<InterfaceMapUpdater>,
    #[allow(dead_code)] // Keeps six opened map handles live with the service.
    maps: StatsMaps,
    #[allow(dead_code)] // Handler callback and map lease outlive constructor post.
    sk_destroy_listener: Option<Arc<SkDestroyListener>>,
    #[allow(dead_code)] // Shared with RAT delegate; callbacks read this same atomic state.
    has_network_status: Arc<AtomicBool>,
    stats_lock: native_monitor_client::Monitor,
    ready_history: Mutex<ReadyHistory>,
    providers: Mutex<Vec<Arc<dyn StatsProviderCache>>>,
    binder: Mutex<Option<WpIBinder>>,
}

/// The original service-owned CopyOnWriteArrayList stores callback objects with independently
/// synchronized iface/UID caches. The Binder registration path inserts its real callback here.
pub trait StatsProviderCache: Send + Sync {
    /// Returns this provider's retained interface or UID snapshot for the requested stats kind.
    fn cached_stats(&self, how: i32) -> native_framework::native_network_stats::value::NetworkStats;
}

struct ReadyHistory {
    active_uid_counter_set: std::collections::BTreeMap<i32, i32>,
    system_ready: bool,
    persist_threshold: i64,
    global_alert_bytes: i64,
    xt: Option<NetworkStatsRecorder<DropBoxNonMonotonicObserver>>,
    uid: Option<NetworkStatsRecorder<DropBoxNonMonotonicObserver>>,
    uid_tag: Option<NetworkStatsRecorder<DropBoxNonMonotonicObserver>>,
    xt_cached: Option<native_network_stats_collection_client::Collection>,
    migration: MigrationCounters,
    active_ifaces: std::collections::HashMap<Option<Vec<u16>>,
        native_network_stats_collection_client::IdentitySet>,
    active_uid_ifaces: std::collections::HashMap<Option<Vec<u16>>,
        native_network_stats_collection_client::IdentitySet>,
    uid_operations: native_framework::native_network_stats::value::NetworkStats,
}

#[derive(Clone, Copy)]
enum ServiceReceiverKind { Poll, RemovedUid, RemovedUser, Shutdown }

struct ServiceReceiver {
    owner: std::sync::Weak<NetworkStatsService>,
    kind: ServiceReceiverKind,
}
impl NativeBroadcastReceiver for ServiceReceiver {
    fn on_receive(&self, _receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
        _actual_outer: &native_application_abi::Reference)
        -> Result<(), ReceiverCallbackError> {
        let Some(service) = self.owner.upgrade() else { return Ok(()); };
        match self.kind {
            ServiceReceiverKind::Poll => {
                service.perform_poll(FLAG_PERSIST_NETWORK | FLAG_PERSIST_UID)
                    .map_err(|error| ReceiverCallbackError::Original(
                        error.into_callback_failure()))?;
                service.register_global_alert().map_err(|error|
                    ReceiverCallbackError::Original(error.into_callback_failure()))
            }
            ServiceReceiverKind::RemovedUid => {
                if delivery.intent.extra_uid.unwrap_or(-1) == -1 { return Ok(()); }
                Err(ReceiverCallbackError::Diagnostic(
                    "NetworkStats UID_REMOVED cleanup is not connected".to_owned()))
            }
            ServiceReceiverKind::RemovedUser => {
                if delivery.intent.extra_user_handle.is_none() { return Ok(()); }
                Err(ReceiverCallbackError::Diagnostic(
                    "NetworkStats USER_REMOVED package enumeration is not connected".to_owned()))
            }
            ServiceReceiverKind::Shutdown => service.shutdown_locked().map_err(|error|
                ReceiverCallbackError::Original(error.into_callback_failure())),
        }
    }
}

impl NetworkStatsService {
    fn enforce_network_stack_permission(&self) -> Result<(), CallbackFailure> {
        if self.context.check_calling_or_self_permission(NETWORK_STACK_PERMISSION)
            .map_err(native_context_sdk::Error::into_callback_failure)? == 0 { return Ok(()); }
        if self.context.check_calling_or_self_permission(MAINLINE_NETWORK_STACK_PERMISSION)
            .map_err(native_context_sdk::Error::into_callback_failure)? == 0 { return Ok(()); }
        Err(CallbackFailure::new(binder::Status::new_exception_str(
            binder::ExceptionCode::SECURITY,
            Some("Requires one of the following permissions: android.permission.NETWORK_STACK, android.permission.MAINLINE_NETWORK_STACK."))))
    }

    /// AlertObserver's original Binder callback: enforce current calling-or-self identity,
    /// then only the global alert queues MSG_PERFORM_POLL_REGISTER_ALERT after its delay.
    fn on_quota_limit_reached(self: &Arc<Self>, alert_name: Option<Vec<u16>>,
        _iface_name: Option<Vec<u16>>) -> Result<(), CallbackFailure> {
        self.enforce_network_stack_permission()?;
        if !alert_name.as_deref().map_or(false, |name|
            "globalAlert".encode_utf16().eq(name.iter().copied())) { return Ok(()); }
        if self.handler.has_messages(MSG_PERFORM_POLL_REGISTER_ALERT, None) { return Ok(()); }
        let service = Arc::clone(self);
        let task: ServiceTask = Box::new(move || {
            service.perform_poll(FLAG_PERSIST_NETWORK)
                .map_err(ServicePollError::into_callback_failure)?;
            service.register_global_alert().map_err(ReadyHistoryError::into_callback_failure)
        });
        let typed = self.handler.typed(Arc::new(ServiceTaskDispatch));
        match typed.send_delayed(task, self.settings.poll_delay() as u64,
            MessageOptions { what: MSG_PERFORM_POLL_REGISTER_ALERT,
                ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// Registers four distinct receiver objects on this same Context/LoadedApk dispatcher,
    /// preserving the original registration order and Handler choices. Accepted earlier
    /// registrations remain retained if a later registration fails.
    fn register_receivers(self: &Arc<Self>) -> Result<(), ContextReceiverError> {
        let entries = [
            (ServiceReceiverKind::Poll, "android.net.connectivity.com.android.server.net.NetworkStatsService$3",
                "com.android.server.action.NETWORK_STATS_POLL",
                Some(READ_NETWORK_USAGE_HISTORY), true),
            (ServiceReceiverKind::RemovedUid, "android.net.connectivity.com.android.server.net.NetworkStatsService$4",
                "android.intent.action.UID_REMOVED", None, true),
            (ServiceReceiverKind::RemovedUser, "android.net.connectivity.com.android.server.net.NetworkStatsService$5",
                "android.intent.action.USER_REMOVED", None, true),
            (ServiceReceiverKind::Shutdown, "android.net.connectivity.com.android.server.net.NetworkStatsService$6",
                "android.intent.action.ACTION_SHUTDOWN", None, false),
        ];
        for (kind, class, action, permission, use_handler) in entries {
            let receiver = NativeBroadcastReceiverObject::new(class, Box::new(ServiceReceiver {
                owner: Arc::downgrade(self), kind,
            }));
            let mut filter = native_context_sdk::IntentFilter::default();
            filter.add_action(action);
            let _sticky = self.context.register_receiver(&receiver, ReceiverRegistrationSpec {
                filter, required_permission: permission.map(str::to_owned), flags: 0,
            }, use_handler.then_some(&self.handler))?;
            self.receivers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(receiver);
        }
        Ok(())
    }

    /// The original Context cached fetch and Handler.post Executor. Queue closure maps to
    /// Handler.post(false) and is ignored; all other posting failures retain their producer.
    fn register_tethering_callback(&self) -> Result<(), ServiceReadyError> {
        let manager = self.context.tethering_manager().map_err(|error| ServiceReadyError::Tethering(error.into_callback_failure()))?;
        let handler = self.handler.clone();
        let executor: native_tethering_manager_client::UpstreamExecutor = Arc::new(move |task| {
            post_service_task(&handler, task).map_err(|error| match error {
                HandlerError::CallbackFailed(error) => error,
                error => CallbackFailure::new(error),
            })
        });
        manager.client().register_upstream_callback(executor,
            Arc::clone(&self.tether_listener)).map_err(ServiceReadyError::TetheringCallback)
    }

    /// Original create() evaluation order, including its first unused netd asInterface and
    /// second constructor argument lookup. Nullable Alarm/netd values fail only in the
    /// constructor after Clock, Settings, Factory, Observers and Dependencies are evaluated.
    pub fn create(context: NativeApplicationContext,
        config: native_device_config_system_server::SystemServerDeviceConfig,
        )
        -> Result<Arc<Self>, ServiceCreateError> {
        let (log_debug, _) = *LOG_LEVELS;
        let alarm = context.alarm_manager().map_err(ServiceCreateError::Alarm)?;
        let power = context.power_manager().map_err(ServiceCreateError::Power)?;
        let power = power.ok_or_else(|| ServiceCreateError::NullPower(
            MissingService::new("PowerManager.newWakeLock on null receiver")))?;
        let wake_lock = power.new_wake_lock(1, TAG).map_err(ServiceCreateError::WakeLock)?;
        let _first_netd = context.netd_service().map_err(|error| ServiceCreateError::Context(error.into_callback_failure()))?
            .map(native_netd_client::NetdClient::from_binder).transpose()
            .map_err(ServiceCreateError::Netd)?;
        let netd = context.netd_service().map_err(|error| ServiceCreateError::Context(error.into_callback_failure()))?
            .map(native_netd_client::NetdClient::from_binder).transpose()
            .map_err(ServiceCreateError::Netd)?;
        let clock = native_system_clock_client::BestClock::network_then_system_utc();
        let settings = Arc::new(DefaultNetworkStatsSettings);
        let factory = NetworkStatsFactory::new(context.clone())
            .map_err(ServiceCreateError::Factory)?;
        let observers = NetworkStatsObservers::new();
        let dependencies = Dependencies::new(config.with_context(context.clone()));
        let non_monotonic_observer = Arc::new(DropBoxNonMonotonicObserver::new(context.clone()));
        let alert_owner = Arc::new(Mutex::new(std::sync::Weak::<Self>::new()));
        let alert_owner_for_callback = Arc::clone(&alert_owner);
        let alert_callback: Arc<native_netd_client::QuotaCallback> = Arc::new(
            move |alert_name, iface_name| {
                let service = alert_owner_for_callback.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).upgrade();
                match service {
                    Some(service) => service.on_quota_limit_reached(alert_name, iface_name),
                    None => Ok(()),
                }
            });
        let alert_observer = native_netd_client::NetdAlertObserver::new(alert_callback)
            .map_err(ServiceCreateError::Alert)?;
        let netd = netd.ok_or_else(|| ServiceCreateError::NullNetd(
            MissingService::new("missing Netd")))?;
        let alarm = alarm.ok_or_else(|| ServiceCreateError::NullAlarm(
            MissingService::new("missing AlarmManager")))?;
        let stats_dir = dependencies.get_or_create_stats_dir()
            .map_err(ServiceCreateError::StatsDirectory)?;
        dependencies.verify_stats_dir_exists(&stats_dir)
            .map_err(ServiceCreateError::StatsDirectory)?;
        let handler_thread = HandlerThread::construct(TAG, THREAD_PRIORITY_DEFAULT)
            .map_err(ServiceCreateError::Thread)?;
        handler_thread.start_constructed().map_err(ServiceCreateError::Thread)?;
        let queue = handler_thread.looper_queue();
        let handler = Handler::new_on_queue(queue.as_ref()).map_err(ServiceCreateError::Handler)?;
        let has_network_status = Arc::new(AtomicBool::new(false));
        let delegate: Arc<dyn RatTypeDelegate> = Arc::new(RatDelegate {
            handler: handler.clone(), settings: Arc::clone(&settings),
            has_network_status: Arc::clone(&has_network_status),
        });
        let subscriptions = NetworkStatsSubscriptionsMonitor::new(&context,
            handler.clone(), delegate, log_debug).map_err(ServiceCreateError::Subscriptions)?;
        let content_resolver = context.content_resolver()
            .map_err(ServiceCreateError::ContentResolver)?;
        let observer_settings: Arc<dyn CombineSubtypeSettings> = settings.clone();
        let settings_observer = SettingsObserver::new(handler.clone(), observer_settings,
            subscriptions.clone());
        let location_permission_checker =
            native_framework::LocationPermissionChecker::new(context.clone())
                .map_err(ServiceCreateError::Location)?;
        let interface_map_updater = InterfaceMapUpdater::new(&context, handler.clone())
            .map_err(ServiceCreateError::Updater)?;
        interface_map_updater.start().map_err(ServiceCreateError::UpdaterStart)?;
        let maps = StatsMaps::open().map_err(ServiceCreateError::Maps)?;
        let bpf_net_maps = native_connectivity_bpf_client::BpfNetMaps::new(context.clone(), None)
            .map_err(ServiceCreateError::Bpf)?;
        let sk_destroy_listener = if bpf_net_maps.is_sk_destroy_listener_running() {
            None
        } else {
            let listener = Arc::new(SkDestroyListener::new(maps.cookie_tag_delete(),
                handler.clone(), native_netlink_monitor::SharedLog::new(TAG)));
            let started = Arc::clone(&listener);
            post_service_task(&handler, move || {
                started.start().map(|_| ()).map_err(CallbackFailure::new)
            }).map_err(ServiceCreateError::SkStartPost)?;
            Some(listener)
        };
        let service = Arc::new_cyclic(|weak: &std::sync::Weak<Self>| {
            let owner = weak.clone();
            let tether_listener = Arc::new(native_tethering_manager_client::UpstreamCallback::new(
                move |_upstream| {
                    let Some(service) = owner.upgrade() else { return Ok(()); };
                    service.perform_poll(FLAG_PERSIST_NETWORK)
                        .map_err(ServicePollError::into_callback_failure)
                }));
            Self { context, netd, alert_observer, alarm, wake_lock, clock, settings, factory,
                observers, non_monotonic_observer, dependencies, stats_dir, handler_thread,
                handler, tether_listener, receivers: Mutex::new(Vec::new()),
                poll_intent: Mutex::new(None),
                subscriptions, content_resolver, settings_observer,
                location_permission_checker, interface_map_updater, maps, sk_destroy_listener,
                has_network_status, stats_lock: native_monitor_client::Monitor::new(),
                ready_history: Mutex::new(ReadyHistory {
                    active_uid_counter_set: Default::default(),
                    system_ready: false, persist_threshold: 2 * 1024 * 1024,
                    global_alert_bytes: 0, xt: None, uid: None, uid_tag: None, xt_cached: None,
                    migration: MigrationCounters::default(), active_ifaces: Default::default(),
                    active_uid_ifaces: Default::default(),
                    uid_operations: native_framework::native_network_stats::value::NetworkStats::new(0),
                }), providers: Mutex::new(Vec::new()), binder: Mutex::new(None) }
        });
        *alert_owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Arc::downgrade(&service);
        Ok(service)
    }

    /// Retain one actual provider callback after its Binder death link succeeds; later
    /// bootstrap/polls read the same callback's cached stats, including pre-phase550 ones.
    pub fn retain_provider_cache(&self, callback: Arc<dyn StatsProviderCache>) {
        self.providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(callback);
    }

    fn provider_snapshot(&self, how: i32) -> native_framework::native_network_stats::value::NetworkStats {
        let providers = self.providers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let mut result = native_framework::native_network_stats::value::NetworkStats::new(0);
        for provider in providers {
            result.combine_all_values(&provider.cached_stats(how));
        }
        result
    }
}

/// The Binder endpoint owns this very Service allocation strongly. The Service caches only a
/// weak Binder, so published Binder reachability retains original state without a native cycle.
struct NetworkStatsBinder { #[allow(dead_code)] owner: Arc<NetworkStatsService> }
impl Interface for NetworkStatsBinder {}
impl Remotable for NetworkStatsBinder {
    fn get_descriptor() -> &'static str { SERVICE_DESCRIPTOR }
    fn get_class() -> InterfaceClass {
        static INIT: std::sync::Once = std::sync::Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe { CLASS = Some(InterfaceClass::new::<Binder<Self>>()); });
        unsafe { CLASS.expect("INetworkStatsService Binder class") }
    }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr])
        -> Result<(), StatusCode> { Err(StatusCode::INVALID_OPERATION) }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        if code == 15 { // API-34 INetworkStatsService.noteUidForeground, FIRST + 14.
            let uid = data.read::<i32>().unwrap_or(0);
            let foreground = data.read::<bool>().unwrap_or(false);
            if data.get_data_position() != data.get_data_size() {
                return reply.write(&Status::new_exception_str(
                    binder::ExceptionCode::BAD_PARCELABLE,
                    Some(&format!("Parcel data not fully consumed, unread size: {}",
                        data.get_data_size() - data.get_data_position()))));
            }
            let status = match self.owner.note_uid_foreground(uid, foreground) {
                Ok(()) => Status::ok(),
                Err(error) => native_binder_failure_sdk::callback_failure_to_status(error),
            };
            return reply.write(&status);
        }
        if code == 11 { // API-34 INetworkStatsService.getUidStats(int uid, int type).
            // Original Parcel.readInt has a zero-valued short-read path, not NDK's strict
            // Result failure. A failed scalar read does not consume extra request bytes.
            let uid = data.read::<i32>().unwrap_or(0);
            let kind = data.read::<i32>().unwrap_or(0);
            if data.get_data_position() != data.get_data_size() {
                return reply.write(&Status::new_exception_str(
                    binder::ExceptionCode::BAD_PARCELABLE,
                    Some(&format!("Parcel data not fully consumed, unread size: {}",
                        data.get_data_size() - data.get_data_position()))));
            }
            // This is the actual Binder caller before any clearCallingIdentity. SYSTEM may
            // read any UID; every other caller can only read itself. Denial is -1, not a
            // SecurityException, empty counter or successful foreign-UID query.
            let caller = binder::ThreadState::get_calling_uid() as i32;
            let count = if caller != 1000 && caller != uid { -1 }
                else { crate::uid_stats::get(uid, kind) };
            reply.write(&Status::ok())?;
            return reply.write(&count);
        }
        if (1..=17).contains(&code) {
            // Known but unreached remote transactions must return a real exception. In
            // particular tx9/10 are not represented by this same-process local projection.
            reply.write(&Status::new_exception_str(
                binder::ExceptionCode::UNSUPPORTED_OPERATION,
                Some("Native INetworkStatsService remote transaction is not connected")))
        } else { Err(StatusCode::UNKNOWN_TRANSACTION) }
    }
}

struct ManagerUsageCallback {
    binder: SpIBinder,
    local: LocalInterface,
}
impl UsageCallback for ManagerUsageCallback {
    fn binder(&self) -> &SpIBinder { &self.binder }
    fn on_threshold_reached(&self, request: &DataUsageRequest)
        -> Result<(), CallbackFailure> {
        let table = unsafe { self.local.table::<LocalUsageCallback>() };
        let failure = unsafe { (table.on_threshold_reached)(self.local.context(),
            RequestRef { request_id: request.request_id,
                template: request.template.as_owner_reference(),
                threshold_bytes: request.threshold_bytes }) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    fn on_callback_released(&self, request: &DataUsageRequest)
        -> Result<(), CallbackFailure> {
        let table = unsafe { self.local.table::<LocalUsageCallback>() };
        let failure = unsafe { (table.on_callback_released)(self.local.context(),
            RequestRef { request_id: request.request_id,
                template: request.template.as_owner_reference(),
                threshold_bytes: request.threshold_bytes }) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}

fn status_callback_failure(status: binder::Status) -> CallbackFailure {
    native_binder_failure_sdk::status_to_callback_failure(status)
}

fn observer_registration_failure(error: ObserverRegistrationError) -> CallbackFailure {
    match error {
        ObserverRegistrationError::Permission(status) => status_callback_failure(status),
        ObserverRegistrationError::Limit(uid) => status_callback_failure(
            Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some(&format!("Uid {uid} exceeded its allowed limit")))),
        ObserverRegistrationError::Death(error) =>
            status_callback_failure(error.original_link_exception_status()),
        other => CallbackFailure::new(other),
    }
}

/// C-local table operations report the producer's CallbackFailure owned handle, not a copied
/// Status or an inferred Java exception class. Both functions retain the one Service Arc for
/// their complete call and do not unwind across the ABI.
unsafe extern "C" fn release_service_local(pointer: *mut c_void) {
    drop(Arc::from_raw(pointer.cast::<NetworkStatsService>()));
}
unsafe extern "C" fn register_usage_local(pointer: *mut c_void,
    package: *const u16, package_len: usize, request: *const RequestRef,
    callback_binder: *mut c_void, output: *mut NormalizedRequest) -> *mut c_void {
    Arc::increment_strong_count(pointer.cast::<NetworkStatsService>());
    let service = Arc::from_raw(pointer.cast::<NetworkStatsService>());
    let result = service.register_usage_callback(package, package_len, request, callback_binder);
    match result {
        Ok(request) => {
            *output = NormalizedRequest { request_id: request.request_id,
                threshold_bytes: request.threshold_bytes };
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}
unsafe extern "C" fn unregister_usage_local(pointer: *mut c_void,
    request: *const RequestRef) -> *mut c_void {
    Arc::increment_strong_count(pointer.cast::<NetworkStatsService>());
    let service = Arc::from_raw(pointer.cast::<NetworkStatsService>());
    match service.unregister_usage_request(request) {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}
unsafe fn note_uid_foreground_local(pointer: *mut c_void, uid: i32, foreground: bool)
    -> Result<(), CallbackFailure> {
    // LocalInterface roots the original Service allocation through this synchronous call.
    (*pointer.cast::<NetworkStatsService>()).note_uid_foreground(uid, foreground)
}

unsafe extern "C" fn force_update_local(pointer: *mut c_void) -> *mut c_void {
    Arc::increment_strong_count(pointer.cast::<NetworkStatsService>());
    let service = Arc::from_raw(pointer.cast::<NetworkStatsService>());
    match service.force_update() {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}
unsafe extern "C" fn advise_persist_threshold_local(
    pointer: *mut c_void, threshold_bytes: i64,
) -> *mut c_void {
    Arc::increment_strong_count(pointer.cast::<NetworkStatsService>());
    let service = Arc::from_raw(pointer.cast::<NetworkStatsService>());
    match service.advise_persist_threshold(threshold_bytes) {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}
static USAGE_SERVICE_TABLE: LocalStatsService = LocalStatsService {
    note_uid_foreground: note_uid_foreground_local,
    register_usage_callback: register_usage_local,
    unregister_usage_request: unregister_usage_local,
    force_update: force_update_local,
    advise_persist_threshold: advise_persist_threshold_local,
};

impl NetworkStatsService {
    /// Permission precedes the original mStatsLock. Commit the same active set before
    /// BPF, retaining that commit on caught errno or null-map logging.
    fn note_uid_foreground(&self, uid: i32, foreground: bool) -> Result<(), CallbackFailure> {
        self.enforce_network_stack_permission()?;
        let _monitor = self.stats_lock.enter();
        let set = i32::from(foreground);
        let old = self.ready_history.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .active_uid_counter_set.get(&uid).copied().unwrap_or(0);
        if old == set { return Ok(()); }
        self.ready_history.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .active_uid_counter_set.insert(uid, set);
        let Some(map) = self.maps.uid_counter_set.as_ref() else {
            return native_log_wtf::wtf_message(native_log_wtf::MAIN, TAG,
                "Fail to set UidCounterSet: Null bpf map").map(|_| ())
                .map_err(native_log_wtf::LogPrintFailure::into_callback_failure);
        };
        let result = if set == 0 { map.delete_entry(&uid.to_ne_bytes()).map(|_| ()) }
            else { map.update_entry(&uid.to_ne_bytes(), &[set as u8]) };
        if let Err(error) = result {
            let operation = if set == 0 { format!("deleteEntry({uid})") }
                else { format!("updateEntry({uid}, {set})") };
            native_log_output::warning_record(native_log_output::MAIN, TAG,
                &format!("UidCounterSetMap.{operation} failed with errno: {}", error.into_exception()));
        }
        Ok(())
    }

    /// Returns the service's published Binder identity, retaining the same local interface
    /// for same-process manager usage and subsequent ServiceManager lookups.
    pub fn as_binder(self: &Arc<Self>) -> SpIBinder {
        if let Some(binder) = self.binder.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(WpIBinder::promote) { return binder; }
        let mut created = Binder::new(NetworkStatsBinder { owner: Arc::clone(self) }).as_binder();
        assert!(unsafe { attach_interface(&created, SERVICE_DESCRIPTOR,
            Arc::into_raw(Arc::clone(self)).cast_mut().cast(),
            (&USAGE_SERVICE_TABLE as *const LocalStatsService).cast(), release_service_local) });
        let weak = created.downgrade();
        let mut slot = self.binder.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(existing) = slot.as_ref().and_then(WpIBinder::promote) {
            return existing;
        }
        *slot = Some(weak);
        created
    }

    /// The UID-1000 NPMS path still performs all Context and cleared-identity probes before
    /// its Device shortcut. Later AppOps/profile-owner branches remain explicit until reached.
    fn check_access_level(&self, package: &str, pid: i32, uid: i32)
        -> Result<i32, CallbackFailure> {
        let dpm = self.context.device_policy_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
        let telephony = self.context.telephony_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
        let (carrier_privileged, device_owner) = {
            let _identity = native_binder_process::BinderCallingIdentity::clear();
            let carrier = match telephony.as_ref() {
                Some(manager) => manager.check_carrier_privileges_for_package_any_phone(
                    Some(package)).map_err(|error| error.into_callback_failure())? == 1,
                None => false,
            };
            let owner = match dpm.as_ref() {
                Some(manager) => manager.is_device_owner_app(Some(package))
                    .map_err(native_context_sdk::Error::into_callback_failure)?,
                None => false,
            };
            (carrier, owner)
        };
        let app_id = uid % 100_000;
        let stack_permission = self.context.check_permission(
            Some(NETWORK_STACK_PERMISSION), pid, uid)
            .map_err(native_context_sdk::Error::into_callback_failure)? == 0;
        let is_network_stack = if stack_permission { true } else {
            self.context.check_permission(Some(MAINLINE_NETWORK_STACK_PERMISSION), pid, uid)
                .map_err(native_context_sdk::Error::into_callback_failure)? == 0
        };
        if carrier_privileged || device_owner || app_id == 1000 || is_network_stack {
            return Ok(3);
        }
        Err(CallbackFailure::new(Status::new_exception_str(
            binder::ExceptionCode::UNSUPPORTED_OPERATION,
            Some("NetworkStatsAccess AppOps/profile-owner branch is not connected"))))
    }

    /// Same-process generated Stub path used by NPMS. Validation and Binder identity capture
    /// precede access checks; only Observer registration executes under cleared identity.
    unsafe fn register_usage_callback(self: &Arc<Self>, package: *const u16,
        package_len: usize, request: *const RequestRef, callback_binder: *mut c_void)
        -> Result<DataUsageRequest, CallbackFailure> {
        if package.is_null() {
            return Err(status_callback_failure(Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, Some("calling package is null"))));
        }
        if request.is_null() {
            return Err(status_callback_failure(Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, Some("DataUsageRequest is null"))));
        }
        let request = &*request;
        if request.template.is_null() {
            return Err(status_callback_failure(Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, Some("NetworkTemplate is null"))));
        }
        if callback_binder.is_null() {
            return Err(status_callback_failure(Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, Some("callback is null"))));
        }
        let caller_pid = binder::ThreadState::get_calling_pid();
        let caller_uid = binder::ThreadState::get_calling_uid() as i32;
        let template = native_network_template_client::retain_owner_reference(request.template)
            .expect("nonnull NetworkTemplate owner reference");
        let calling_package = String::from_utf16(std::slice::from_raw_parts(package, package_len))
            .map_err(|_| CallbackFailure::new(Status::new_exception_str(
                binder::ExceptionCode::UNSUPPORTED_OPERATION,
                Some("non-scalar UTF-16 callingPackage requires shared String16 consumer"))))?;
        extern "C" { fn AIBinder_incStrong(binder: *mut binder::unstable_api::AIBinder); }
        let callback_raw = callback_binder.cast::<binder::unstable_api::AIBinder>();
        AIBinder_incStrong(callback_raw);
        let callback_binder = binder::unstable_api::new_spibinder(callback_raw)
            .expect("retained IUsageCallback Binder");
        let local = LocalInterface::query(&callback_binder, CALLBACK_DESCRIPTOR)
            .ok_or_else(|| CallbackFailure::new(Status::new_exception_str(
                binder::ExceptionCode::UNSUPPORTED_OPERATION,
                Some("remote IUsageCallback transactions are not connected"))))?;
        let callback: Arc<dyn UsageCallback> = Arc::new(ManagerUsageCallback {
            binder: callback_binder, local,
        });
        let access_level = self.check_access_level(&calling_package, caller_pid, caller_uid)?;
        let normalized = {
            let _identity = native_binder_process::BinderCallingIdentity::clear();
            self.observers.register(&self.context, DataUsageRequest {
                request_id: request.request_id, template, threshold_bytes: request.threshold_bytes,
            }, callback, caller_pid, caller_uid, calling_package, access_level)
                .map_err(observer_registration_failure)?
        };
        let service = Arc::clone(self);
        post_service_message(&self.handler, MSG_PERFORM_POLL, move || {
            service.perform_poll(FLAG_PERSIST_NETWORK | FLAG_PERSIST_UID)
                .map_err(ServicePollError::into_callback_failure)
        }).map_err(CallbackFailure::new)?;
        Ok(normalized)
    }

    unsafe fn unregister_usage_request(&self, request: *const RequestRef)
        -> Result<(), CallbackFailure> {
        if request.is_null() {
            return Err(status_callback_failure(Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, Some("DataUsageRequest is null"))));
        }
        let caller_uid = binder::ThreadState::get_calling_uid() as i32;
        let _identity = native_binder_process::BinderCallingIdentity::clear();
        self.observers.unregister((*request).request_id, caller_uid)
            .map_err(CallbackFailure::new)
    }

    /// Original forceUpdate: current-caller permission before identity clearance, then the
    /// same mStatsLock/WakeLock/persistence poll used by the Service Handler.
    fn force_update(&self) -> Result<(), CallbackFailure> {
        self.enforce_network_stack_permission()?;
        let _identity = native_binder_process::BinderCallingIdentity::clear();
        self.perform_poll(FLAG_PERSIST_NETWORK | FLAG_PERSIST_UID)
            .map_err(ServicePollError::into_callback_failure)
    }

    /// Original advisePersistThreshold: the calling identity is retained through permission
    /// and all work; the threshold is assigned before clock read and mStatsLock. Recorder
    /// persistence and global-alert registration occur in their original separate lock phases.
    fn advise_persist_threshold(&self, threshold_bytes: i64)
        -> Result<(), CallbackFailure> {
        self.enforce_network_stack_permission()?;
        let clamped = threshold_bytes.clamp(128 * 1024, 2 * 1024 * 1024);
        {
            self.ready_history.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .persist_threshold = clamped;
        }
        if LOG_LEVELS.1 {
            native_log_output::verbose(native_log_output::MAIN, TAG,
                &format!("advisePersistThreshold() given {threshold_bytes}, clamped to {clamped}"));
        }
        let old_alert = self.ready_history.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).global_alert_bytes;
        let current_time = self.clock.millis()
            .map_err(native_system_clock_client::NetworkTimeFailure::into_callback_failure)?;
        let new_alert = {
            let _stats_guard = self.stats_lock.enter();
            let mut history = self.ready_history.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !history.system_ready { return Ok(()); }
            let threshold = history.persist_threshold;
            history.xt.as_mut().expect("xt recorder assigned")
                .set_persist_threshold(self.settings.xt_persist_bytes(threshold));
            history.uid.as_mut().expect("uid recorder assigned")
                .set_persist_threshold(self.settings.uid_persist_bytes(threshold));
            history.uid_tag.as_mut().expect("tag recorder assigned")
                .set_persist_threshold(self.settings.uid_tag_persist_bytes(threshold));
            history.global_alert_bytes = self.settings.global_alert_bytes(threshold);
            let alert = history.global_alert_bytes;
            drop(history);
            self.persist_recorder(0, current_time, false)
                .map_err(ReadyHistoryError::into_callback_failure)?;
            self.persist_recorder(1, current_time, false)
                .map_err(ReadyHistoryError::into_callback_failure)?;
            self.persist_recorder(2, current_time, false)
                .map_err(ReadyHistoryError::into_callback_failure)?;
            alert
        };
        if old_alert != new_alert {
            self.register_global_alert().map_err(ReadyHistoryError::into_callback_failure)?;
        }
        Ok(())
    }
}

/// A failure while constructing or polling the service's original recorder history.
pub enum ReadyHistoryError {
    /// Constructing one of the persistent recorders failed.
    RecorderBuild(RecorderBuildError),
    /// The original migration prefix failed.
    Migration(MigrationPrefixError),
    /// Existing counters require the still-unconnected legacy import branch.
    LegacyImportRequired(MigrationGate),
    /// A recorder operation failed.
    Recorder(crate::recorder::RecorderError<crate::non_monotonic_observer::ObserverError>),
    /// The shared best-clock query failed.
    Clock(native_system_clock_client::NetworkTimeFailure),
    /// The original stats factory read failed.
    Factory(crate::factory::ReadError),
    /// Netd statistics lookup failed.
    Netd(native_netd_client::NetdCallError),
    /// Netd returned null statistics at the original required point.
    NullTetherStats(MissingService),
    /// Dispatching a usage observer failed.
    Observer(crate::observers::ObserverDispatchError),
    /// Posting the original update broadcast failed.
    PostBroadcast(HandlerError),
    /// A reached provider polling callback is not connected yet.
    ProviderPollingNotConnected,
    /// A reached provider alert callback is not connected yet.
    ProviderAlertNotConnected,
    /// Reporting a caught error failed.
    Log(native_log_wtf::LogPrintFailure),
    /// An actual SDK constructor could not expose its original cause readout.
    Original(CallbackFailure),
}
impl fmt::Display for ReadyHistoryError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RecorderBuild(e) => e.fmt(out),
            Self::Migration(e) => e.fmt(out),
            Self::LegacyImportRequired(gate) =>
                write!(out, "legacy network stats import reached: {gate:?}"),
            Self::Recorder(_) => out.write_str("NetworkStatsRecorder operation failed"),
            Self::Clock(e) => e.fmt(out),
            Self::Factory(e) => e.fmt(out),
            Self::Netd(e) => e.fmt(out),
            Self::NullTetherStats(e) => e.fmt(out),
            Self::Observer(e) => e.fmt(out),
            Self::PostBroadcast(e) => e.fmt(out),
            Self::ProviderPollingNotConnected => out.write_str(
                "NetworkStats provider polling/permit callback is not connected"),
            Self::ProviderAlertNotConnected => out.write_str(
                "NetworkStats provider onSetAlert callback is not connected"),
            Self::Log(e) => e.fmt(out),
            Self::Original(e) => e.fmt(out),
        }
    }
}
impl fmt::Debug for ReadyHistoryError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, out) }
}
impl StdError for ReadyHistoryError {}
fn dropbox_callback_failure(error: native_context_sdk::Error) -> CallbackFailure {
    error.into_callback_failure()
}
fn observer_callback_failure(error: crate::non_monotonic_observer::ObserverError)
    -> CallbackFailure {
    use crate::non_monotonic_observer::ObserverError;
    match error {
        ObserverError::Allocation(error) => cause_callback_failure(error.into_cause()),
        ObserverError::Dump(native_framework::native_network_stats::value::DumpError::Allocation(error)) =>
            cause_callback_failure(error.into_cause()),
        ObserverError::Dump(error) => CallbackFailure::new(error),
        ObserverError::Context(error) => error,
        ObserverError::NullManager(error) => cause_callback_failure(error.into_cause()),
        ObserverError::DropBox(error) => dropbox_callback_failure(error),
    }
}
impl ReadyHistoryError {
    fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::RecorderBuild(error) => error.into_callback_failure(),
            Self::Recorder(crate::recorder::RecorderError::Rotator(error)) =>
                cause_callback_failure(error.into_cause()),
            Self::Recorder(crate::recorder::RecorderError::Collection(error)) =>
                cause_callback_failure(error.into_cause()),
            Self::Recorder(crate::recorder::RecorderError::Observer(error)) =>
                observer_callback_failure(error),
            Self::Recorder(crate::recorder::RecorderError::DropBox(error)) =>
                dropbox_callback_failure(error),
            Self::Recorder(crate::recorder::RecorderError::Log(error)) =>
                error.into_callback_failure(),
            Self::Recorder(crate::recorder::RecorderError::ImportAfterLoad) =>
                CallbackFailure::new(io::Error::new(io::ErrorKind::InvalidData,
                    "NetworkStatsRecorder import after complete history load")),
            Self::Clock(error) => error.into_callback_failure(),
            Self::Factory(crate::factory::ReadError::Io(error)) =>
                factory_illegal_state_cause(error).map(cause_callback_failure)
                    .unwrap_or_else(|failure| failure),
            Self::Factory(crate::factory::ReadError::VpnAccountingUnimplemented) =>
                CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                    "NetworkStatsFactory nonempty VPN migrateTun is not connected")),
            Self::NullTetherStats(error) => cause_callback_failure(error.into_cause()),
            Self::Observer(error) => CallbackFailure::new(error),
            Self::PostBroadcast(error) => CallbackFailure::new(error),
            Self::ProviderPollingNotConnected | Self::ProviderAlertNotConnected =>
                CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                    "NetworkStats provider callback is not connected")),
            Self::Log(error) => error.into_callback_failure(),
            Self::Original(error) => error,
            Self::LegacyImportRequired(gate) => CallbackFailure::new(io::Error::new(
                io::ErrorKind::Unsupported, format!("legacy network stats import reached: {gate:?}"))),
            Self::Netd(error) => status_callback_failure(error.into_status()),
            Self::Migration(MigrationPrefixError::Config(error)) =>
                status_callback_failure(error),
            Self::Migration(MigrationPrefixError::Counter(error)) =>
                cause_callback_failure(error.into_cause()),
            Self::Migration(MigrationPrefixError::Comparison(
                crate::dependencies::ComparisonError::Resources(error))) =>
                error.into_callback_failure(),
            Self::Migration(MigrationPrefixError::Comparison(error)) =>
                CallbackFailure::new(error),
            Self::Migration(MigrationPrefixError::Log(error)) =>
                error.into_callback_failure(),
        }
    }
}

/// A failure in the original phase-550 initialization sequence.
pub enum ServiceReadyError {
    /// Recorder history initialization failed.
    History(ReadyHistoryError),
    /// The Context TetheringManager query failed.
    Tethering(CallbackFailure),
    /// Registering the upstream callback failed.
    TetheringCallback(native_tethering_manager_client::TetheringCallbackError),
    /// Broadcast receiver registration failed.
    Receiver(ContextReceiverError),
    /// Netd failed while configuring or reading the initial alert.
    Netd(native_netd_client::NetdCallError),
    /// Logging a caught Netd failure failed.
    NetdLog(native_log_wtf::LogPrintFailure),
    /// Obtaining the poll PendingIntent failed.
    PendingIntent(CallbackFailure),
    /// Scheduling the poll alarm failed.
    Alarm(native_context_sdk::Error),
    /// Registering or priming the Settings observer failed.
    Settings(crate::settings_observer::SettingsObserverError),
    /// Installing the original global alert failed.
    GlobalAlert(ReadyHistoryError),
}
impl fmt::Display for ServiceReadyError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::History(error) | Self::GlobalAlert(error) => error.fmt(out),
            Self::Tethering(error) | Self::PendingIntent(error) => error.fmt(out),
            Self::TetheringCallback(error) => error.fmt(out),
            Self::Receiver(error) => error.fmt(out),
            Self::Netd(error) => error.fmt(out),
            Self::NetdLog(error) => error.fmt(out),
            Self::Alarm(error) => error.fmt(out),
            Self::Settings(error) => error.fmt(out),
        }
    }
}
impl fmt::Debug for ServiceReadyError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, out) }
}
impl StdError for ServiceReadyError {}
fn settings_callback_failure(error: crate::settings_observer::SettingsObserverError)
    -> CallbackFailure {
    use crate::settings_observer::SettingsObserverError;
    match error {
        SettingsObserverError::Service(error) | SettingsObserverError::Context(error)
            | SettingsObserverError::Content(error) => error.into_callback_failure(),
        SettingsObserverError::Monitor(error) => status_callback_failure(error),
        SettingsObserverError::Post(HandlerError::CallbackFailed(error)) => error,
        error @ SettingsObserverError::Post(_) => CallbackFailure::new(error),
    }
}
impl ServiceReadyError {
    /// Preserves the original producer's exception when handing this failure to the caller.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::History(error) | Self::GlobalAlert(error) => error.into_callback_failure(),
            Self::Tethering(error) | Self::PendingIntent(error) => error,
            Self::TetheringCallback(error) => error.into_callback_failure(),
            Self::Receiver(error) => error.into_callback_failure(),
            Self::Netd(error) => status_callback_failure(error.into_status()),
            Self::Alarm(error) => error.into_callback_failure(),
            Self::Settings(error) => settings_callback_failure(error),
            Self::NetdLog(error) => error.into_callback_failure(),
        }
    }
}

/// A failure while handling the service's original shutdown broadcast.
pub enum ShutdownError {
    /// The Context TetheringManager query failed.
    Tethering(CallbackFailure),
    /// Unregistering the upstream callback failed outside its caught class.
    TetheringCallback(native_tethering_manager_client::TetheringCallbackError),
    /// Broadcast receiver unregistration failed.
    Receiver(ContextReceiverError),
    /// Stopping the Settings observer failed.
    Settings(crate::settings_observer::SettingsObserverError),
    /// The original best-clock query failed.
    Clock(native_system_clock_client::NetworkTimeFailure),
    /// Persisting recorder history failed.
    Recorder(ReadyHistoryError),
}
impl fmt::Display for ShutdownError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tethering(error) => error.fmt(out),
            Self::TetheringCallback(error) => error.fmt(out),
            Self::Receiver(error) => error.fmt(out),
            Self::Settings(error) => error.fmt(out),
            Self::Clock(error) => error.fmt(out),
            Self::Recorder(error) => error.fmt(out),
        }
    }
}
impl fmt::Debug for ShutdownError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, out) }
}
impl StdError for ShutdownError {}
impl ShutdownError {
    fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Tethering(error) => error,
            Self::TetheringCallback(error) => error.into_callback_failure(),
            Self::Receiver(error) => error.into_callback_failure(),
            Self::Settings(error) => settings_callback_failure(error),
            Self::Clock(error) => error.into_callback_failure(),
            Self::Recorder(error) => error.into_callback_failure(),
        }
    }
}

/// A failure from the shared service poll under its wake-lock lifetime.
pub enum ServicePollError {
    /// Acquiring the wake lock failed before reading stats.
    WakeAcquire(binder::Status),
    /// Reading or persisting history failed while the wake lock was held.
    History(ReadyHistoryError),
    /// Releasing the wake lock failed after the poll body.
    WakeRelease(binder::Status),
}
impl fmt::Display for ServicePollError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WakeAcquire(error) | Self::WakeRelease(error) => error.fmt(out),
            Self::History(error) => error.fmt(out),
        }
    }
}
impl fmt::Debug for ServicePollError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, out) }
}
impl StdError for ServicePollError {}
impl ServicePollError {
    fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::WakeAcquire(error) | Self::WakeRelease(error) =>
                status_callback_failure(error),
            Self::History(error) => error.into_callback_failure(),
        }
    }
}

impl NetworkStatsService {
    /// SHUTDOWN receiver's synchronized body. Do not hold the extra receiver-list Mutex over
    /// Context.unregisterReceiver Binder work; the original mStatsLock remains held throughout.
    fn shutdown_locked(&self) -> Result<(), ShutdownError> {
        let _stats_guard = self.stats_lock.enter();
        let manager = self.context.tethering_manager().map_err(|error| ShutdownError::Tethering(error.into_callback_failure()))?;
        match manager.client().unregister_upstream_callback(&self.tether_listener) {
            Ok(()) => {}
            Err(error) if error.is_illegal_state() => {
                native_log_output::info(native_log_output::MAIN, TAG,
                    &format!("shutdownLocked: error when unregister tethering, ignored. e={error}"));
            }
            Err(error) => return Err(ShutdownError::TetheringCallback(error)),
        }
        let receivers = self.receivers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        for receiver in receivers {
            self.context.unregister_receiver(&receiver).map_err(ShutdownError::Receiver)?;
        }
        self.settings_observer.shutdown(&self.content_resolver)
            .map_err(ShutdownError::Settings)?;
        let current_time = self.clock.millis().map_err(ShutdownError::Clock)?;
        self.persist_recorder(0, current_time, true).map_err(ShutdownError::Recorder)?;
        self.persist_recorder(1, current_time, true).map_err(ShutdownError::Recorder)?;
        self.persist_recorder(2, current_time, true).map_err(ShutdownError::Recorder)?;
        self.ready_history.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .system_ready = false;
        Ok(())
    }

    /// Original phase-550 sequence. The monitor prefix finishes before any Tethering fetch or
    /// receiver registration. Every successful earlier side effect remains if a later call
    /// fails; no Native rollback is introduced.
    pub fn system_ready(self: &Arc<Self>) -> Result<(), ServiceReadyError> {
        self.prepare_history_for_system_ready().map_err(ServiceReadyError::History)?;
        self.register_tethering_callback()?;
        self.register_receivers().map_err(ServiceReadyError::Receiver)?;
        match self.netd.register_unsolicited_event_listener(self.alert_observer.binder()) {
            Ok(()) => {}
            Err(error) if error.is_remote() || error.is_service_specific() => {
                unsafe { native_log_wtf::wtf_exception(native_log_wtf::MAIN, TAG,
                    "Error registering event listener :", error.into_cause()) }
                    .map_err(ServiceReadyError::NetdLog)?;
            }
            Err(error) => return Err(ServiceReadyError::Netd(error)),
        }
        let poll_intent = native_context_sdk::get_broadcast_immutable_action(
            self.context.as_abi(), 0,
            Some("com.android.server.action.NETWORK_STATS_POLL"))
            .map_err(ServiceReadyError::PendingIntent)?;
        let poll_intent_for_alarm = poll_intent.clone();
        // mPollIntent is assigned before elapsedRealtime and setInexactRepeating. If the alarm
        // call throws, the field still retains the exact newly returned PendingIntent object.
        *self.poll_intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = poll_intent;
        let current_realtime = native_system_clock_client::elapsed_realtime();
        self.alarm.set_inexact_repeating(3, current_realtime,
            self.settings.poll_interval(), poll_intent_for_alarm.as_ref())
            .map_err(ServiceReadyError::Alarm)?;
        self.settings_observer.register_and_post_initial(&self.content_resolver, &self.context)
            .map_err(ServiceReadyError::Settings)?;
        self.register_global_alert().map_err(ServiceReadyError::GlobalAlert)
    }

    /// NetworkStatsService.registerGlobalAlert after the alarm and Settings observer. The
    /// original catches IllegalState/Remote/ServiceSpecific only, then notifies each provider.
    fn register_global_alert(&self) -> Result<(), ReadyHistoryError> {
        let alert_bytes = self.ready_history.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).global_alert_bytes;
        match self.netd.bandwidth_set_global_alert(alert_bytes) {
            Ok(()) => {}
            Err(error) if error.is_illegal_state() => {
                native_log_output::warning(native_log_output::MAIN, TAG,
                    &format!("problem registering for global alert: {error}"));
            }
            Err(error) if error.is_remote() || error.is_service_specific() => {}
            Err(error) => return Err(ReadyHistoryError::Netd(error)),
        }
        if !self.providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty() { return Err(ReadyHistoryError::ProviderAlertNotConnected); }
        Ok(())
    }

    /// Original external performPoll monitor and WakeLock nesting. A release failure from the
    /// finally block overrides any earlier failure, as in Java.
    pub fn perform_poll(&self, flags: i32) -> Result<(), ServicePollError> {
        let _stats_guard = self.stats_lock.enter();
        self.wake_lock.acquire().map_err(ServicePollError::WakeAcquire)?;
        let result = self.perform_poll_locked(flags).map_err(ServicePollError::History);
        self.wake_lock.release().map_err(ServicePollError::WakeRelease)?;
        result
    }

    fn perform_poll_locked(&self, flags: i32) -> Result<(), ReadyHistoryError> {
        if !self.ready_history.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .system_ready { return Ok(()); }
        native_trace_client::trace_begin(native_trace_client::TAG_NETWORK,
            Some("performPollLocked"));
        // Provider requests and their 100 ms semaphore wait precede the clock read. They are
        // an explicit pending branch rather than silently treating a registered provider as
        // absent. The current phase-550 product has no registered provider before Tethering.
        native_trace_client::trace_begin(native_trace_client::TAG_NETWORK,
            Some("provider.requestStatsUpdate"));
        if !self.providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty() { return Err(ReadyHistoryError::ProviderPollingNotConnected); }
        native_trace_client::trace_end(native_trace_client::TAG_NETWORK);
        let current_time = self.clock.millis().map_err(ReadyHistoryError::Clock)?;
        match self.record_snapshot_locked(current_time) {
            Err(ReadyHistoryError::Factory(crate::factory::ReadError::Io(error))) => {
                let cause = factory_illegal_state_cause(error)
                    .map_err(ReadyHistoryError::Original)?;
                unsafe { native_log_wtf::wtf_exception(native_log_wtf::MAIN, TAG,
                    "problem reading network stats", cause) }
                    .map_err(ReadyHistoryError::Log)?;
                return Ok(());
            }
            Err(ReadyHistoryError::Netd(error)) if error.is_remote() => return Ok(()),
            Err(error) => return Err(error),
            Ok(()) => {}
        }
        native_trace_client::trace_begin(native_trace_client::TAG_NETWORK, Some("[persisting]"));
        if flags & FLAG_PERSIST_FORCE != 0 {
            self.persist_recorder(0, current_time, true)?;
            self.persist_recorder(1, current_time, true)?;
            self.persist_recorder(2, current_time, true)?;
        } else {
            if flags & FLAG_PERSIST_NETWORK != 0 {
                self.persist_recorder(0, current_time, false)?;
            }
            if flags & FLAG_PERSIST_UID != 0 {
                self.persist_recorder(1, current_time, false)?;
                self.persist_recorder(2, current_time, false)?;
            }
        }
        native_trace_client::trace_end(native_trace_client::TAG_NETWORK);
        if self.settings.sample_enabled() { self.perform_sample_locked()?; }
        self.post_stats_updated_broadcast().map_err(ReadyHistoryError::PostBroadcast)?;
        native_trace_client::trace_end(native_trace_client::TAG_NETWORK);
        Ok(())
    }

    fn persist_recorder(&self, slot: u8, now: i64, force: bool)
        -> Result<(), ReadyHistoryError> {
        let mut recorder = {
            let mut history = self.ready_history.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match slot { 0 => history.xt.take(), 1 => history.uid.take(),
                2 => history.uid_tag.take(), _ => unreachable!() }
                .expect("recorder assigned before poll")
        };
        let result = if force { recorder.force_persist_locked(now) }
            else { recorder.maybe_persist_locked(now) };
        let mut history = self.ready_history.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match slot { 0 => history.xt = Some(recorder), 1 => history.uid = Some(recorder),
            2 => history.uid_tag = Some(recorder), _ => unreachable!() }
        result.map_err(ReadyHistoryError::Recorder)
    }

    /// phase550's original synchronized prefix. Every field assignment happens after its
    /// corresponding operation succeeds, and the monitor is retained across recorder I/O,
    /// migration, historical load and the first real counter snapshot.
    pub fn prepare_history_for_system_ready(&self) -> Result<(), ReadyHistoryError> {
        let _stats_guard = self.stats_lock.enter();
        self.ready_history.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .system_ready = true;

        let xt = build_recorder(&self.context, Arc::clone(&self.non_monotonic_observer),
            "xt", self.settings.xt_config(), false, &self.stats_dir, true)
            .map_err(ReadyHistoryError::RecorderBuild)?;
        self.ready_history.lock().unwrap_or_else(std::sync::PoisonError::into_inner).xt = Some(xt);
        let uid = build_recorder(&self.context, Arc::clone(&self.non_monotonic_observer),
            "uid", self.settings.uid_config(), false, &self.stats_dir, true)
            .map_err(ReadyHistoryError::RecorderBuild)?;
        self.ready_history.lock().unwrap_or_else(std::sync::PoisonError::into_inner).uid = Some(uid);
        let uid_tag = build_recorder(&self.context, Arc::clone(&self.non_monotonic_observer),
            "uid_tag", self.settings.uid_tag_config(), true, &self.stats_dir, true)
            .map_err(ReadyHistoryError::RecorderBuild)?;
        self.ready_history.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .uid_tag = Some(uid_tag);

        {
            let mut history = self.ready_history.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let threshold = history.persist_threshold;
            history.xt.as_mut().expect("xt recorder assigned")
                .set_persist_threshold(self.settings.xt_persist_bytes(threshold));
            history.uid.as_mut().expect("uid recorder assigned")
                .set_persist_threshold(self.settings.uid_persist_bytes(threshold));
            history.uid_tag.as_mut().expect("tag recorder assigned")
                .set_persist_threshold(self.settings.uid_tag_persist_bytes(threshold));
            history.global_alert_bytes = self.settings.global_alert_bytes(threshold);
        }

        let mut migration = {
            let mut history = self.ready_history.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut history.migration)
        };
        let migrated = migration.decide(&self.dependencies, &self.stats_dir, &self.context)
            .map_err(ReadyHistoryError::Migration)
            .and_then(|gate| self.import_empty_platform_history(&mut migration, gate));
        self.ready_history.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .migration = migration;
        migrated?;

        let mut xt = self.ready_history.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .xt.take().expect("xt recorder assigned");
        let cached = xt.get_or_load_complete_locked();
        {
            let mut history = self.ready_history.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            history.xt = Some(xt);
            if let Ok(collection) = &cached { history.xt_cached = Some(collection.clone()); }
        }
        cached.map_err(ReadyHistoryError::Recorder)?;
        self.bootstrap_stats_locked()
    }

    /// The platform importer builds four empty collections when its input files do
    /// not exist. Still run the recorder, comparison and counter commit steps of
    /// maybeUpgradeLegacyStatsLocked for that original first-boot case.
    fn import_empty_platform_history(&self, counters: &mut MigrationCounters, gate: MigrationGate)
        -> Result<(), ReadyHistoryError> {
        let MigrationGate::ImportRequired { target_attempts, run_comparison, dry_run_only, .. } = gate else {
            return Ok(());
        };
        const DAY: i64 = 24 * 60 * 60 * 1_000;
        let config = Config { bucket_duration: DAY / 24, rotate_age_millis: 15 * DAY,
            delete_age_millis: 90 * DAY };
        let observer = &self.non_monotonic_observer;
        let mut dev = build_recorder(&self.context, Arc::clone(observer), "dev", config,
            false, &self.stats_dir, true).map_err(ReadyHistoryError::RecorderBuild)?;
        let prepare = |error| ReadyHistoryError::Original(CallbackFailure::new(error));
        let legacy = self.dependencies.legacy_stats_dir().map_err(prepare)?;
        let _ = legacy.mkdirs().map_err(|error| ReadyHistoryError::Original(CallbackFailure::new(error)))?;
        let entries = legacy.list_files().map_err(|error| ReadyHistoryError::Original(CallbackFailure::new(error)))?;
        let system = native_framework::native_environment_root::data_system_directory()
            .map_err(|error| ReadyHistoryError::Original(CallbackFailure::new(error)))?;
        let old_uid = system.child(Some(&"netstats_uid.bin".to_utf16_vec()))
            .map_err(|error| ReadyHistoryError::Original(CallbackFailure::new(error)))?;
        let has_uid_file = old_uid.exists().map_err(|error| ReadyHistoryError::Original(CallbackFailure::new(error)))?;
        let prefixes: Vec<Vec<u16>> = ["dev.", "xt.", "uid.", "uid_tag."].iter()
            .map(|prefix| prefix.to_utf16_vec()).collect();
        if has_uid_file || entries.as_ref().is_some_and(|files| files.iter()
            .any(|file| prefixes.iter().any(|prefix| file.name().starts_with(prefix)))) {
            return Err(ReadyHistoryError::LegacyImportRequired(gate));
        }

        if run_comparison {
            for (prefix, config, tags) in [("xt", self.settings.xt_config(), false),
                ("uid", self.settings.uid_config(), false), ("uid_tag", self.settings.uid_tag_config(), true)] {
                let mut recorder = build_recorder(&self.context, Arc::clone(observer), prefix, config,
                    tags, &legacy, false).map_err(ReadyHistoryError::RecorderBuild)?;
                let collection = recorder.get_or_load_complete_locked().map_err(ReadyHistoryError::Recorder)?;
                if !collection.is_empty() { return Err(ReadyHistoryError::LegacyImportRequired(gate)); }
            }
        }
        if dry_run_only { return Ok(()); }

        // Empty collections have Long.MIN_VALUE as their end timestamp. No data is
        // imported, but the original rotator still visits each existing destination.
        dev.remove_data_before(i64::MIN).map_err(ReadyHistoryError::Recorder)?;
        let (mut xt, mut uid, mut tag) = {
            let mut history = self.ready_history.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (history.xt.take().expect("xt recorder assigned"), history.uid.take().expect("uid recorder assigned"),
                history.uid_tag.take().expect("tag recorder assigned"))
        };
        let trimmed = xt.remove_data_before(i64::MIN)
            .and_then(|()| uid.remove_data_before(i64::MIN))
            .and_then(|()| tag.remove_data_before(i64::MIN));
        {
            let mut history = self.ready_history.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            history.xt = Some(xt);
            history.uid = Some(uid);
            history.uid_tag = Some(tag);
        }
        trimmed.map_err(ReadyHistoryError::Recorder)?;
        let commit = (|| {
            counters.attempts.as_mut().expect("attempts assigned").set(target_attempts)?;
            native_log_output::info(native_log_output::MAIN, TAG, "Successfully imported platform collections");
            let successes = counters.successes.as_mut().expect("successes assigned");
            successes.set(successes.get()?.wrapping_add(1))
        })();
        match commit {
            Ok(()) => Ok(()),
            Err(error) if error.is_io() => unsafe { native_log_wtf::wtf_exception(native_log_wtf::MAIN,
                TAG, "Succeed but failed to update counters.", error.into_cause()) }
                .map(|_| ()).map_err(ReadyHistoryError::Log),
            Err(error) => Err(ReadyHistoryError::Migration(MigrationPrefixError::Counter(error))),
        }
    }

    /// The BestClock read is before the original bootstrap try/catch; only an IllegalState
    /// from counter reads and a RemoteException from netd are swallowed by that call site.
    fn bootstrap_stats_locked(&self) -> Result<(), ReadyHistoryError> {
        let current_time = self.clock.millis().map_err(ReadyHistoryError::Clock)?;
        match self.record_snapshot_locked(current_time) {
            Err(ReadyHistoryError::Factory(crate::factory::ReadError::Io(error))) => {
                native_log_output::warning(native_log_output::MAIN, TAG,
                    &format!("problem reading network stats: java.lang.IllegalStateException: {error}"));
                Ok(())
            }
            Err(ReadyHistoryError::Netd(error)) if error.is_remote() => Ok(()),
            result => result,
        }
    }

    /// UID BPF read precedes XT; provider iface cache is folded into XT before any recorder
    /// updates. A later failure retains every earlier recorder mutation under the same monitor.
    fn record_snapshot_locked(&self, now: i64) -> Result<(), ReadyHistoryError> {
        let mut uid = self.factory.read_detail(-1, None, -1)
            .map_err(ReadyHistoryError::Factory)?;
        let mut tether = self.tethering_uid_stats()?;
        tether.filter(-1, None, -1);
        tether.apply_464xlat_adjustments();
        uid.combine_all_values(&tether);
        let mut uid_provider = self.provider_snapshot(STATS_PER_UID);
        uid_provider.filter(-1, None, -1);
        uid_provider.apply_464xlat_adjustments();
        uid.combine_all_values(&uid_provider);
        let (uid_operations, active_ifaces, active_uid_ifaces) = {
            let history = self.ready_history.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (history.uid_operations.clone(), history.active_ifaces.clone(),
                history.active_uid_ifaces.clone())
        };
        uid.combine_all_values(&uid_operations);
        uid.filter(-1, None, -1);
        let mut xt = self.factory.read_summary_xt()
            .map_err(|error| ReadyHistoryError::Factory(crate::factory::ReadError::Io(error)))?;
        xt.combine_all_values(&self.provider_snapshot(STATS_PER_IFACE));

        self.record_one_snapshot(0, &xt, &active_ifaces, now)?;
        self.record_one_snapshot(1, &uid, &active_uid_ifaces, now)?;
        self.record_one_snapshot(2, &uid, &active_uid_ifaces, now)?;
        self.observers.update_stats(crate::observers::StatsContext {
            xt_snapshot: xt, uid_snapshot: uid, active_ifaces,
            active_uid_ifaces, current_time_millis: now,
        }).map_err(ReadyHistoryError::Observer)
    }

    fn record_one_snapshot(&self, slot: u8, snapshot: &native_framework::native_network_stats::value::NetworkStats,
        ifaces: &std::collections::HashMap<Option<Vec<u16>>,
            native_network_stats_collection_client::IdentitySet>, now: i64)
        -> Result<(), ReadyHistoryError> {
        let mut recorder = {
            let mut history = self.ready_history.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match slot {
                0 => history.xt.take(), 1 => history.uid.take(), 2 => history.uid_tag.take(),
                _ => unreachable!("three original recorder slots"),
            }.expect("recorder assigned before bootstrap")
        };
        let result = recorder.record_snapshot_locked(Some(snapshot.clone()), ifaces, now);
        let mut history = self.ready_history.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match slot {
            0 => history.xt = Some(recorder), 1 => history.uid = Some(recorder),
            2 => history.uid_tag = Some(recorder), _ => unreachable!(),
        }
        result.map_err(ReadyHistoryError::Recorder)
    }

    /// Original non-offloaded tether stats conversion. Service-specific/IllegalState errors
    /// report WTF and return the partially accumulated stats; RemoteException escapes to the
    /// bootstrap catch. Null arrays/elements remain unchecked null failures.
    fn tethering_uid_stats(&self) -> Result<native_framework::native_network_stats::value::NetworkStats,
        ReadyHistoryError> {
        use native_framework::native_network_stats::value::Entry;
        let mut stats = native_framework::native_network_stats::value::NetworkStats::new(
            native_system_clock_client::elapsed_realtime());
        let rows = match self.netd.tether_get_stats() {
            Ok(rows) => rows,
            Err(error) if error.is_illegal_state() || error.is_service_specific() => {
                unsafe { native_log_wtf::wtf_exception(native_log_wtf::MAIN, TAG,
                    "problem reading network stats", error.into_cause()) }
                    .map_err(ReadyHistoryError::Log)?;
                return Ok(stats);
            }
            Err(error) => return Err(ReadyHistoryError::Netd(error)),
        }.ok_or_else(|| ReadyHistoryError::NullTetherStats(
            MissingService::new("tetherGetStats returned null array")))?;
        for row in rows {
            let row = row.ok_or_else(|| ReadyHistoryError::NullTetherStats(
                MissingService::new("tetherGetStats returned null element")))?;
            stats.combine_values(&Entry {
                iface: row.iface, uid: -5, set: 0, tag: 0,
                metered: 0, roaming: 0, default_network: 0,
                rx_bytes: row.rx_bytes, rx_packets: row.rx_packets,
                tx_bytes: row.tx_bytes, tx_packets: row.tx_packets,
                operations: 0,
            });
        }
        Ok(stats)
    }

    /// Original post-poll EventLog sampling. Android 14 takes the U branch, with eight
    /// counters and the wall-clock sample time; the event writer's return is ignored.
    fn perform_sample_locked(&self) -> Result<(), ReadyHistoryError> {
        let current_time = self.clock.millis().map_err(ReadyHistoryError::Clock)?;
        let mobile = native_network_template_client::NetworkTemplate::mobile_metered();
        let (xt, uid) = self.sample_template(&mobile)?;
        let _ = write_event_array(LOG_TAG_NETSTATS_MOBILE_SAMPLE, Some(&[
            EventItem::Int64(xt.rx_bytes), EventItem::Int64(xt.tx_bytes),
            EventItem::Int64(xt.rx_packets), EventItem::Int64(xt.tx_packets),
            EventItem::Int64(uid.rx_bytes), EventItem::Int64(uid.tx_bytes),
            EventItem::Int64(uid.rx_packets), EventItem::Int64(uid.tx_packets),
            EventItem::Int64(current_time),
        ]));
        let wifi = native_network_template_client::NetworkTemplate::wifi();
        let (xt, uid) = self.sample_template(&wifi)?;
        let _ = write_event_array(LOG_TAG_NETSTATS_WIFI_SAMPLE, Some(&[
            EventItem::Int64(xt.rx_bytes), EventItem::Int64(xt.tx_bytes),
            EventItem::Int64(xt.rx_packets), EventItem::Int64(xt.tx_packets),
            EventItem::Int64(uid.rx_bytes), EventItem::Int64(uid.tx_bytes),
            EventItem::Int64(uid.rx_packets), EventItem::Int64(uid.tx_packets),
            EventItem::Int64(current_time),
        ]));
        Ok(())
    }

    fn sample_template(&self, template: &native_network_template_client::NetworkTemplate)
        -> Result<(native_network_stats_collection_client::UsageData,
            native_network_stats_collection_client::UsageData), ReadyHistoryError> {
        let history = self.ready_history.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let xt = history.xt.as_ref().expect("xt recorder assigned before poll")
            .get_total_since_boot_locked(template).map_err(ReadyHistoryError::Recorder)?;
        let uid = history.uid.as_ref().expect("uid recorder assigned before poll")
            .get_total_since_boot_locked(template).map_err(ReadyHistoryError::Recorder)?;
        Ok((xt, uid))
    }

    /// The original Handler MSG_BROADCAST_NETWORK_STATS_UPDATED sends from the same Context
    /// on that Handler after the stats monitor is released, using API-34 group/deferral options.
    fn post_stats_updated_broadcast(&self) -> Result<(), HandlerError> {
        let context = self.context.clone();
        post_service_message(&self.handler, MSG_BROADCAST_NETWORK_STATS_UPDATED, move || {
            let mut intent = native_context_sdk::Intent {
                action: Some(ACTION_NETWORK_STATS_UPDATED.to_owned()),
                ..Default::default()
            };
            intent.flags = 0x4000_0000; // Intent.FLAG_RECEIVER_REGISTERED_ONLY
            // ContextImpl.sendBroadcastAsUser evaluates getContentResolver for the action-only
            // Intent's resolved type. It is null, but the cached receiver lookup still occurs.
            context.send_broadcast_as_user(&intent, -1, Some(READ_NETWORK_USAGE_HISTORY), 1, true)
                .map_err(native_context_sdk::Error::into_callback_failure)
        })
    }
}
