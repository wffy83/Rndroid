// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppStandby query slice reached by NetworkPolicy when a verification allowlist expires.
//!
//! The staged owner reads API-34 `app_idle_stats.xml` and closes the current product's headless
//! system verifier case and the live admin-protected package exemption restored by DPMS. Other
//! idle queries remain incomplete until their actual widget/carrier/AppOps policy path is attached.

#![allow(missing_docs)]

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(native_services_image)]
use native_framework::native_count_down_latch::CountDownLatch;
#[cfg(not(native_services_image))]
use native_count_down_latch_client::CountDownLatch;

#[cfg(target_os = "android")]
use native_framework::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
#[cfg(target_os = "android")]
use native_framework::native_content_settings_client;
#[cfg(target_os = "android")]
use native_framework::native_intent;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[cfg(not(native_services_image))]
extern crate self as native_appstandby_networkpolicy;
#[cfg(not(native_services_image))]
extern crate native_device_idle;

use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    ContextReceiverError, NativeApplicationContext, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeContextDisplayManager, NativeContextPackageManager,
    NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use native_display_manager_client::DisplayListener;
use native_content_settings_client::NativeAppStandbySettingsClient;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher,
    TypedHandler};
use native_intent::IntentFilter;
use native_monitor_client::Monitor;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::sync::atomic::{AtomicBool, Ordering};
mod history;
mod phase500;
mod phase1000;
use history::{Durations, UserHistory};

/// Phase-500 failures preserve newly paired owner exceptions alongside legacy diagnostics.
/// Holding table: Original / member original CF / shared property failure / caller catch ends.
#[derive(Debug)]
pub enum SystemServicesReadyFailure {
    /// Existing unclassified phase-500 diagnostic.
    Diagnostic(String),
    /// Original exception from the shared Framework property owner.
    Original(CallbackFailure),
}
impl From<String> for SystemServicesReadyFailure {
    fn from(message: String) -> Self { Self::Diagnostic(message) }
}
impl std::fmt::Display for SystemServicesReadyFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Diagnostic(message) => message.fmt(output),
            Self::Original(failure) => failure.fmt(output),
        }
    }
}

// Preserve the original history producer through the same-platform callback boundary.
// An unavailable original remains opaque, never a class inferred from its diagnostic.
fn history_failure(cause: Box<dyn std::error::Error + Send + Sync>) -> CallbackFailure {
    let cause = match cause.downcast::<CallbackFailure>() {
        Ok(cause) => return *cause, Err(cause) => cause,
    };
    let cause = match cause.downcast::<file_stream::Error>() {
        Ok(cause) => return match cause.into_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(cause) => CallbackFailure::new(cause),
        }, Err(cause) => cause,
    };
    let cause = match cause.downcast::<native_file_path_client::OperationError>() {
        Ok(cause) => return match cause.into_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(cause) => CallbackFailure::new(cause),
        }, Err(cause) => cause,
    };
    let cause = match cause.downcast::<std::io::Error>() {
        Ok(cause) => return match native_atomic_file::into_uncaught(*cause) {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(cause) => match native_xml::into_uncaught(cause) {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(cause) => CallbackFailure::new(cause),
            },
        }, Err(cause) => cause,
    };
    CallbackFailure::from_boxed(cause)
}

const FIRST_APPLICATION_UID: i32 = 10_000;
const IDLE_BUCKET_CUTOFF: i32 = 40;
const ACTION_CHARGING: &str = "android.os.action.CHARGING";
const ACTION_DISCHARGING: &str = "android.os.action.DISCHARGING";
const ACTION_POWER_SAVE_WHITELIST_CHANGED: &str = "android.os.action.POWER_SAVE_WHITELIST_CHANGED";
const ACTION_PACKAGE_ADDED: &str = "android.intent.action.PACKAGE_ADDED";
const ACTION_PACKAGE_CHANGED: &str = "android.intent.action.PACKAGE_CHANGED";
const ACTION_PACKAGE_REMOVED: &str = "android.intent.action.PACKAGE_REMOVED";
const MSG_INFORM_LISTENERS: i32 = 3;
const MSG_CHECK_IDLE_STATES: i32 = 5;
const MSG_REPORT_CONTENT_PROVIDER_USAGE: i32 = 8;
const MSG_CHECK_PACKAGE_IDLE_STATE: i32 = 11;
const MSG_REPORT_SYNC_SCHEDULED: i32 = 12;
const MSG_REPORT_EXEMPTED_SYNC_START: i32 = 13;

/// The original constructor's distinct PackageManager, registration and history failures.
#[derive(Debug)]
pub enum AppStandbyConstructorError {
    AlreadyAttempted,
    PackageManager(binder::Status),
    Receiver(ContextReceiverError),
    History(Box<dyn std::error::Error + Send + Sync>),
}
impl std::fmt::Display for AppStandbyConstructorError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyAttempted => output.write_str("AppStandby constructor was already attempted"),
            Self::PackageManager(error) => write!(output, "AppStandby Context PackageManager: {error:?}"),
            Self::Receiver(error) => write!(output, "AppStandby receiver registration: {error}"),
            Self::History(error) => write!(output, "AppIdleHistory construction: {error}"),
        }
    }
}
impl std::error::Error for AppStandbyConstructorError {}

pub trait AppIdleStateChangeListener: Send + Sync {
    fn on_app_idle_state_changed(&self, package: &str, user: i32, idle: bool,
        bucket: i32, reason: i32) -> Result<(), CallbackFailure>;

    fn trigger_temporary_quota_bump(&self, _package: &str, _user: i32)
        -> Result<(), CallbackFailure> { Ok(()) }

    fn on_user_interaction_started(&self, _package: &str, _user: i32)
        -> Result<(), CallbackFailure> { Ok(()) }

    fn on_parole_state_changed(&self, _paroled: bool) -> Result<(), CallbackFailure> { Ok(()) }

    /// Original object identity, shared by all references to this listener.
    fn listener_identity(&self) -> usize { (self as *const Self).cast::<()>() as usize }
}

#[cfg(not(native_services_image))]
struct ForeignIdleListener(crate::native_appstandby_internal_client::RetainedListener);

#[cfg(not(native_services_image))]
impl AppIdleStateChangeListener for ForeignIdleListener {
    fn listener_identity(&self) -> usize { self.0.identity() as usize }

    fn on_app_idle_state_changed(&self, package: &str, user: i32, idle: bool, bucket: i32,
        reason: i32) -> Result<(), CallbackFailure> {
        self.0.changed(package, user, idle, bucket, reason)
    }

    fn on_parole_state_changed(&self, paroled: bool) -> Result<(), CallbackFailure> {
        self.0.paroled(paroled)
    }

    fn trigger_temporary_quota_bump(&self, package: &str, user: i32) -> Result<(), CallbackFailure> {
        self.0.quota(package, user)
    }

    fn on_user_interaction_started(&self, package: &str, user: i32)
        -> Result<(), CallbackFailure> {
        self.0.user_interaction(package, user)
    }
}

#[derive(Default)]
struct State {
    durations: Option<Durations>,
    users: BTreeMap<i32, UserHistory>,
    system_services_ready: bool,
    pending_initialize_defaults: bool,
    // ConstantsObserver may replace this before initializeDefaultsForSystemApps at phase 500.
    // None denotes the original field initializer's 2-hour non-COMPRESS_TIME default.
    system_update_usage_timeout_ms: Option<i64>,
    #[allow(dead_code)] // Read by later restricted-bucket policy, not the reached phase-500 path.
    auto_restricted_bucket_delay_ms: Option<i64>,
    // The original ArrayList<Integer> appends every SYSTEM_PACKAGE_FLAGS result without
    // deduplication, including shared-UID applications and repeated phase delivery.
    system_package_app_ids: Vec<i32>,
    pending_one_time_check_idle_states: bool,
    headless_system_apps: BTreeSet<String>,
}

#[derive(Default)]
struct ConstructorState {
    attempted: bool,
    context: Option<NativeApplicationContext>,
    package_manager: Option<NativeContextPackageManager>,
}

pub struct NativeAppStandbyNetworkPolicyOwner {
    data_system_directory: PathBuf,
    // API-34 mAppIdleLock is reentrant and remains entered across its Handler posts and
    // history writes. Rust's short State mutex only protects individual borrows.
    app_idle_monitor: Monitor,
    state: Mutex<State>,
    constructor: Mutex<ConstructorState>,
    // Injector.mDisplayManager is the same Context-cached Framework manager; its listener is
    // retained separately after registration, including if a later phase-500 step fails.
    display_manager: Mutex<Option<NativeContextDisplayManager>>,
    display_listener: Mutex<Option<Arc<dyn DisplayListener>>>,
    phase500: Mutex<phase500::Phase500State>,
    phase500_sources: Mutex<Option<(NativeAppStandbySettingsClient, SystemServerDeviceConfig)>>,
    system_exemption_mode: Mutex<BTreeMap<i32, i32>>,
    // mActiveAdminApps is a separate monitor nested inside mAppIdleLock on user removal.
    active_admin_apps: Mutex<BTreeMap<i32, BTreeSet<String>>>,
    // AppStandbyController.mAdminProtectedPackages has its own monitor, independent of idle
    // history and active-admin state. USER_ALL (-1) is a real key, not an expanded user list.
    admin_protected_packages: Mutex<BTreeMap<i32, BTreeSet<String>>>,
    handler: TypedHandler<Event>,
    package_access_listener_monitor: Monitor,
    package_access_listeners: Mutex<Vec<Arc<dyn AppIdleStateChangeListener>>>,
    // SparseLongArray guarded by its own monitor, not by mAppIdleLock.
    pending_idle_state_checks_monitor: Monitor,
    pending_idle_state_checks: Mutex<BTreeMap<i32, i64>>,
    // Original volatile mIsCharging, independently visible from mAppIdleLock.
    is_charging: AtomicBool,
    // AOSP volatile mAppIdleEnabled starts false. Its phase-500 ConstantsObserver must assign
    // the real resource/Settings value before this owner can claim services-ready.
    app_idle_enabled: AtomicBool,
    // Original one-shot CountDownLatch, shared by the actual admin publication and H10.
    admin_data_latch: CountDownLatch,
    power_whitelist_monitor: Monitor,
    power_whitelist: Mutex<BTreeSet<String>>,
    headless_monitor: Monitor,
}

enum Event {
    Boot { owner: Arc<NativeAppStandbyNetworkPolicyOwner>, work: phase1000::Work },
    ParoleStateChanged,
    InformListeners { package: String, user: i32, bucket: i32, reason: i32,
        user_interaction: bool },
    CheckIdleStates,
    OneTimeCheckIdleStates,
    CheckPackageIdleState { user_id: i32, uid: i32, package: Option<String> },
    ContentProviderUsage { authority: String, package: String, user: i32 },
    SyncScheduled { package: String, user: i32, exempted: bool },
    ExemptedSyncStart { package: String, user: i32 },
}

struct Dispatcher {
    owner: std::sync::Weak<NativeAppStandbyNetworkPolicyOwner>,
}

struct StandbyDisplayListener {
    owner: std::sync::Weak<NativeAppStandbyNetworkPolicyOwner>,
}
impl DisplayListener for StandbyDisplayListener {
    fn on_display_added(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_removed(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        if id != 0 { return Ok(()); }
        let owner = self.owner.upgrade().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "AppStandby display callback after owner release")))?;
        owner.update_display(owner.is_default_display_on().map_err(|error|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error)))?,
            native_system_clock_client::elapsed_realtime()).map_err(|error|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error)))
    }
}

impl TypedEventDispatcher<Event> for Dispatcher {
    fn dispatch(&self, event: Event) {
        if let Err(error) = self.try_dispatch(event) {
            log::error!("AppStandby Handler dispatch failed: {error}");
        }
    }

    fn try_dispatch(&self, event: Event) -> Result<(), CallbackFailure> {
        if let Event::Boot { owner, work } = event {
            return owner.dispatch_boot_work(work);
        }
        let Some(owner) = self.owner.upgrade() else {
            return Ok(());
        };
        match event {
            Event::Boot { .. } => unreachable!("boot work dispatched with its owning receiver"),
            Event::ParoleStateChanged => {
                owner.inform_parole_state_changed()?;
            }
            Event::InformListeners { package, user, bucket, reason, user_interaction } => {
                owner.inform_listeners(&package, user, bucket, reason, user_interaction)?;
            }
            Event::SyncScheduled { package, user, exempted } => {
                owner.report_sync_scheduled_on_handler(&package, user, exempted)?;
            }
            Event::ExemptedSyncStart { package, user } => {
                owner.report_exempted_sync_start_on_handler(&package, user)?;
            }
            Event::ContentProviderUsage { authority, package, user } => {
                owner.report_content_provider_usage_on_handler(&authority, &package, user)?;
            }
            Event::CheckIdleStates => {
                owner.check_idle_states_message().map_err(|error|
                    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error)))?;
            }
            Event::OneTimeCheckIdleStates => owner.one_time_idle_check()?,
            Event::CheckPackageIdleState { user_id, uid, package } =>
                owner.boot_check_package(package.as_deref(), user_id, uid,
                    native_system_clock_client::elapsed_realtime())?,
        }
        Ok(())
    }
}

// Java's non-static inner receivers retain the controller through LoadedApk's registered
// dispatcher. Context registration remains live even when a later constructor step throws.
struct DeviceStateReceiver {
    owner: Arc<NativeAppStandbyNetworkPolicyOwner>,
}
impl NativeBroadcastReceiver for DeviceStateReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        match delivery.intent.action.as_deref() {
            Some(ACTION_CHARGING) => self.owner.boot_set_charging_state(true).map_err(Into::into),
            Some(ACTION_DISCHARGING) => self.owner.boot_set_charging_state(false).map_err(Into::into),
            Some(ACTION_POWER_SAVE_WHITELIST_CHANGED) => {
                self.owner.update_power_whitelist_cache().map_err(Into::into)
            }
            _ => Ok(()),
        }
    }
}

struct PackageReceiver {
    owner: Arc<NativeAppStandbyNetworkPolicyOwner>,
}
impl NativeBroadcastReceiver for PackageReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        pending_result: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        // The original callback dereferences Intent.getData() before any action branch.
        if !delivery.intent.data.has_uri {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("AppStandby PackageReceiver Intent.getData() is null")).into());
        }
        match delivery.intent.action.as_deref() {
            Some(ACTION_PACKAGE_CHANGED) => {
                let package = delivery.intent.data.scheme_specific_part.as_deref();
                let user = pending_result.sending_user_id();
                let components = delivery.intent.extra_changed_component_name_list
                    .as_ref().and_then(Option::as_ref);
                if components.is_none_or(|names| names.len() == 1
                    && package.is_some() && names[0].as_deref() == package) {
                    // The existing Native controller never fills the carrier cache.
                    // It is already in the invalidated state at this callback.
                    self.owner.evaluate_system_app_exception(package, user)?;
                }
                self.owner.post_check_package_idle_state(package, user, -1).map_err(Into::into)
            }
            Some(ACTION_PACKAGE_ADDED | ACTION_PACKAGE_REMOVED) =>
                Err("AppStandby PackageReceiver install/removal policy is unfinished".into()),
            _ => Ok(()),
        }
    }
}

impl NativeAppStandbyNetworkPolicyOwner {
    fn evaluate_system_app_exception(&self, package: Option<&str>, user: i32)
        -> Result<(), CallbackFailure> {
        if !lock(&self.state).system_services_ready {
            return Ok(());
        }
        let manager = self.constructor_package_manager()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let eligible = manager.app_standby_headless_system_package(package, user)?;
        let Some(package) = package else { return Ok(()); };
        match eligible {
            Some(false) => {}
            Some(true) => {
                let launchers = manager.app_standby_system_launcher_packages()?;
                let has_front_door = launchers.iter().any(|candidate| candidate == package);
                self.update_headless_system_app_cache(package, !has_front_door);
            }
            None => { self.update_headless_system_app_cache(package, false); }
        }
        Ok(())
    }

    fn update_headless_system_app_cache(&self, package: &str, headless: bool) -> bool {
        let _monitor = self.headless_monitor.enter();
        let mut state = lock(&self.state);
        if headless {
            state.headless_system_apps.insert(package.to_owned())
        } else {
            state.headless_system_apps.remove(package)
        }
    }

    fn post_check_package_idle_state(&self, package: Option<&str>, user_id: i32, uid: i32)
        -> Result<(), CallbackFailure> {
        let event = Event::CheckPackageIdleState {
            user_id, uid, package: package.map(str::to_owned),
        };
        let options = MessageOptions { what: MSG_CHECK_PACKAGE_IDLE_STATE, ..MessageOptions::default() };
        match self.handler.send(event, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// Original postReportContentProviderUsage: always enqueue H8 on this controller's
    /// AppSchedulingModuleThread, even while disabled. The message owns the copied record;
    /// dispatch, rejection and cancellation release it without retaining the publisher.
    pub fn post_report_content_provider_usage(&self, authority: &str, package: &str, user: i32)
        -> Result<(), CallbackFailure> {
        match self.handler.send(Event::ContentProviderUsage {
            authority: authority.to_owned(), package: package.to_owned(), user,
        }, MessageOptions { what: MSG_REPORT_CONTENT_PROVIDER_USAGE,
            ..MessageOptions::default() }) {
            // Java sendToTarget returns void; a quitting queue recycles the unsent record.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn report_content_provider_usage_on_handler(&self, authority: &str, package: &str, user: i32)
        -> Result<(), CallbackFailure> {
        // AOSP reportContentProviderUsage checks this volatile flag before querying
        // ContentResolver, PackageManager or profiles, or touching history/listeners.
        if !self.app_idle_enabled.load(Ordering::SeqCst) { return Ok(()); }
        // The current product's real phase-500 Settings/resource conjunction is disabled.
        // Its unexecuted enabled SyncAdapter promotion/H11 path is still incomplete, not
        // an empty adapter list, empty profiles or an accepted no-effect promotion.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            format!("AppStandby enabled content-provider usage promotion/expiry is unfinished: {authority}/{package}/{user}"))))
    }

    /// AppStandbyInternal.reportContentProviderUsage's sibling Sync delegate: enqueue on H,
    /// including when app-idle is disabled. The original enabled check is on that Handler.
    pub fn report_sync_scheduled(&self, package: &str, user: i32, exempted: bool)
        -> Result<(), CallbackFailure> {
        match self.handler.send(Event::SyncScheduled { package: package.to_owned(), user, exempted },
            MessageOptions { what: MSG_REPORT_SYNC_SCHEDULED,
                ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub fn report_exempted_sync_start(&self, package: &str, user: i32)
        -> Result<(), CallbackFailure> {
        match self.handler.send(Event::ExemptedSyncStart { package: package.to_owned(), user },
            MessageOptions { what: MSG_REPORT_EXEMPTED_SYNC_START,
                ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn report_sync_scheduled_on_handler(&self, package: &str, user: i32, exempted: bool)
        -> Result<(), CallbackFailure> {
        if !self.app_idle_enabled.load(Ordering::SeqCst) { return Ok(()); }
        // Enabled-mode policy needs the original cross-profile/expiry authorities. Never
        // manufacture empty profiles or report an empty effect as a completed promotion.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            format!("AppStandby enabled Sync promotion/expiry is unfinished: {package}/{user}/{exempted}"))))
    }

    fn report_exempted_sync_start_on_handler(&self, package: &str, user: i32)
        -> Result<(), CallbackFailure> {
        if !self.app_idle_enabled.load(Ordering::SeqCst) { return Ok(()); }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            format!("AppStandby enabled exempted Sync promotion/expiry is unfinished: {package}/{user}"))))
    }

    /// `AppStandbyController.getIdleUidsForUser`: the UsageStats local service calls this on
    /// NPMS's Handler thread. The Package query returns its complete original-order list before
    /// AppStandby evaluates any row, and shared UID state is all-apps-idle.
    pub fn get_idle_uids_for_user(&self, user: i32) -> Result<Vec<i32>, CallbackFailure> {
        if !self.app_idle_enabled.load(Ordering::SeqCst) {
            return Ok(Vec::new());
        }
        native_trace_client::trace_begin(native_trace_client::TAG_ACTIVITY_MANAGER,
            Some("getIdleUidsForUser"));
        let elapsed = native_system_clock_client::elapsed_realtime();
        let package_manager = native_package_manager_internal_client::PackageManagerInternal::get()
            .ok_or_else(|| CallbackFailure::new(binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("PackageManagerInternal was null"))))?;
        extern "C" { fn getuid() -> u32; }
        let apps = package_manager.installed_applications(0, user, unsafe { getuid() } as i32)
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        // SparseBooleanArray stores keys in ascending order; reverse list traversal and
        // short-circuiting an already non-idle shared UID are both observable query order.
        let mut uid_idle = BTreeMap::<i32, bool>::new();
        let mut not_idle_count = 0usize;
        for app in apps.iter().rev() {
            let prior = uid_idle.get(&app.uid).copied().unwrap_or(true);
            let idle = prior && !self.is_charging.load(Ordering::SeqCst)
                && self.is_app_idle(&app.package_name, app.uid.rem_euclid(100_000), user)
                    .map_err(|error| CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Other, error)))?;
            if prior && !idle { not_idle_count += 1; }
            uid_idle.insert(app.uid, idle);
        }
        let mut result = Vec::with_capacity(uid_idle.len().saturating_sub(not_idle_count));
        for (uid, idle) in uid_idle {
            if idle { result.push(uid); }
        }
        native_trace_client::trace_end(native_trace_client::TAG_ACTIVITY_MANAGER);
        let _ = elapsed; // Original elapsedRealtime is also passed to isAppIdleFiltered.
        Ok(result)
    }

    /// Completes API-34 AppStandbyController's constructor on this exact instance. The caller
    /// has already created its AppSchedulingModuleThread Handler; Context PM lookup, the main-H
    /// device receiver, disk history and ALL-user package receiver occur in their Java order.
    /// No failure invents rollback of a receiver already accepted by ActivityManager.
    pub fn complete_constructor(self: &Arc<Self>, context: &NativeApplicationContext,
        thread: &NativeSystemActivityThread) -> Result<(), AppStandbyConstructorError> {
        {
            let mut constructor = lock(&self.constructor);
            if constructor.attempted { return Err(AppStandbyConstructorError::AlreadyAttempted); }
            constructor.attempted = true;
            constructor.context = Some(context.clone());
        }
        let package_manager = context.package_manager()
            .map_err(AppStandbyConstructorError::PackageManager)?;
        lock(&self.constructor).package_manager = package_manager;

        let device = NativeBroadcastReceiverObject::new(Box::new(DeviceStateReceiver {
            owner: Arc::clone(self),
        }));
        let registered = thread.broadcast_receiver_in_context(context, &device, None)
            .map_err(AppStandbyConstructorError::Receiver)?;
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION_CHARGING);
        filter.add_action(ACTION_DISCHARGING);
        filter.add_action(ACTION_POWER_SAVE_WHITELIST_CHANGED);
        registered.register_filter(ReceiverRegistrationSpec {
            filter, package_name: context.package_name(), feature_id: None,
            receiver_id: None, required_permission: None,
            user_id: context.registration_user_id(), flags: 0,
        }).map_err(AppStandbyConstructorError::Receiver)?;
        // Java does not retain either receiver facade as a field. LoadedApk holds the accepted
        // dispatcher; dropping this local handle is not Context.unregisterReceiver.
        drop(registered);

        self.initialize_history(native_system_clock_client::elapsed_realtime())
            .map_err(AppStandbyConstructorError::History)?;

        let package = NativeBroadcastReceiverObject::new(Box::new(PackageReceiver {
            owner: Arc::clone(self),
        }));
        let registered = thread.broadcast_receiver_in_context(context, &package,
            Some(self.handler.handler())).map_err(AppStandbyConstructorError::Receiver)?;
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION_PACKAGE_ADDED);
        filter.add_action(ACTION_PACKAGE_CHANGED);
        filter.add_action(ACTION_PACKAGE_REMOVED);
        filter.add_data_scheme("package");
        registered.register_filter(ReceiverRegistrationSpec {
            filter, package_name: context.package_name(), feature_id: None,
            receiver_id: None, required_permission: None, user_id: -1, flags: 0,
        }).map_err(AppStandbyConstructorError::Receiver)?;
        drop(registered);
        Ok(())
    }

    /// The original mContext reference retained by this controller, after construction began.
    pub fn constructor_context(&self) -> Option<NativeApplicationContext> {
        lock(&self.constructor).context.clone()
    }

    /// The Context-cached ApplicationPackageManager object read before receiver registration.
    pub fn constructor_package_manager(&self) -> Option<NativeContextPackageManager> {
        lock(&self.constructor).package_manager.clone()
    }

    #[cfg(native_services_image)]
    pub(crate) fn is_app_idle_enabled(&self) -> bool {
        self.app_idle_enabled.load(Ordering::SeqCst)
    }

    /// The original initial mAppIdleEnabled/mIsCharging branch, read dynamically.
    pub fn is_in_parole(&self) -> bool {
        !self.app_idle_enabled.load(Ordering::SeqCst)
            || self.is_charging.load(Ordering::SeqCst)
    }

    fn inform_parole_state_changed(&self) -> Result<(), CallbackFailure> {
        let paroled = self.is_in_parole();
        // Keep the Java monitor across callbacks. Its reentrancy permits a listener to invoke
        // add/remove from this same thread without a Rust Mutex deadlock; the short Vec lock
        // only protects one indexed read at a time.
        let _monitor = self.package_access_listener_monitor.enter();
        let listeners = lock(&self.package_access_listeners).len();
        for index in 0..listeners {
            let listener = lock(&self.package_access_listeners).get(index).cloned()
                .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                    "AppStandby listener list changed during parole dispatch")))?;
            listener.on_parole_state_changed(paroled)?;
        }
        Ok(())
    }

    fn inform_listeners(&self, package: &str, user: i32, bucket: i32, reason: i32,
        user_interaction: bool) -> Result<(), CallbackFailure> {
        let idle = bucket >= IDLE_BUCKET_CUTOFF;
        // MSG3 keeps the original listener monitor across both callbacks for each listener.
        // A failed bucket callback must prevent its interaction callback and later listeners.
        let _monitor = self.package_access_listener_monitor.enter();
        let listeners = lock(&self.package_access_listeners).len();
        for index in 0..listeners {
            let listener = lock(&self.package_access_listeners).get(index).cloned()
                .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                    "AppStandby listener list changed during MSG_INFORM_LISTENERS")))?;
            listener.on_app_idle_state_changed(package, user, idle, bucket, reason)?;
            if user_interaction { listener.on_user_interaction_started(package, user)?; }
        }
        Ok(())
    }

    /// Queues the original MSG3 payload after AppIdleHistory decides to notify listeners.
    /// This is only the consumer edge: reportEventLocked's bucket/reason producer is not yet
    /// connected, so callers must not synthesize a user interaction to invoke this method.
    pub fn post_inform_listeners(&self, package: String, user: i32, bucket: i32, reason: i32,
        user_interaction: bool) -> Result<(), String> {
        let event = Event::InformListeners { package, user, bucket, reason, user_interaction };
        let options = MessageOptions { what: MSG_INFORM_LISTENERS, ..MessageOptions::default() };
        match self.handler.send(event, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(format!("AppStandby MSG_INFORM_LISTENERS enqueue: {error}")),
        }
    }

    /// Original constructor position after DeviceStateReceiver registration, before PackageReceiver.
    /// This edge alone does not complete the constructor or publish/mark the service ready.
    pub fn initialize_history(&self, elapsed: i64)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let mut state = lock(&self.state);
        if state.durations.is_some() { return Err("AppIdleHistory already constructed".into()); }
        state.durations = Some(Durations::restore(&self.data_system_directory, elapsed)?);
        Ok(())
    }

    /// Same history update used by phase500 and subsequent default-display callbacks.
    pub fn update_display(&self, on: bool, elapsed: i64) -> Result<(), String> {
        let _monitor = self.app_idle_monitor.enter();
        let mut state = lock(&self.state);
        state.durations.as_mut().ok_or("AppIdleHistory constructor is not connected")?
            .update_display(on, elapsed);
        Ok(())
    }

    /// Injector.isDefaultDisplayOn dereferences its cached DisplayManager's default Display
    /// and compares Display.getState() with STATE_ON (2); null is not an OFF fallback.
    fn is_default_display_on(&self) -> Result<bool, String> {
        let manager = lock(&self.display_manager).clone()
            .ok_or("AppStandby Injector.mDisplayManager is null")?;
        let display = manager.get_display(0).map_err(|error| error.to_string())?
            .ok_or("AppStandby default Display is null")?;
        display.state().map(|state| state == 2).map_err(|error| error.to_string())
    }

    /// Injector.registerDisplayListener(mDisplayListener,mHandler) precedes the synchronous
    /// initial display update. The listener remains registered after a later phase failure.
    fn register_phase500_display_listener(self: &Arc<Self>) -> Result<(), String> {
        let manager = lock(&self.display_manager).clone()
            .ok_or("AppStandby Injector.mDisplayManager is null")?;
        let listener: Arc<dyn DisplayListener> = Arc::new(StandbyDisplayListener {
            owner: Arc::downgrade(self),
        });
        *lock(&self.display_listener) = Some(Arc::clone(&listener));
        manager.register_display_listener(listener, self.handler.handler())
            .map_err(|error| error.to_string())?;
        let on = self.is_default_display_on()?;
        self.update_display(on, native_system_clock_client::elapsed_realtime())
    }

    /// AppIdleHistory.userFileExists(USER_SYSTEM) reads the base `app_idle_stats.xml` path;
    /// it does not use AtomicFile.openRead or substitute the backup file at this decision point.
    pub fn system_user_file_exists(&self) -> Result<bool, String> {
        let _monitor = self.app_idle_monitor.enter();
        let state = lock(&self.state);
        if state.durations.is_none() {
            return Err("AppIdleHistory constructor is not connected".to_owned());
        }
        let path = self.data_system_directory.join("users/0/app_idle_stats.xml");
        native_file_path_client::FilePath::from_native_path(&path)
            .map_err(|error| error.to_string())?.exists()
            .map_err(|error| error.to_string())
    }

    /// Phase-500 `initializeDefaultsForSystemApps(0)` after the PackageManager query and
    /// before the final SYSTEM_PACKAGE_FLAGS query. The ordered PackageInfo rows are not
    /// deduplicated. All history mutations and the immediate XML write stay under the one
    /// AppStandby history lock; a write failure does not roll back in-memory rows.
    pub fn initialize_defaults_for_system_apps(&self,
        packages: Vec<(String, bool)>, elapsed: i64) -> Result<(), CallbackFailure> {
        let _monitor = self.app_idle_monitor.enter();
        let mut state = lock(&self.state);
        let durations = state.durations.as_ref()
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, "AppIdleHistory constructor is not connected")))?;
        let timeout = state.system_update_usage_timeout_ms.unwrap_or(2 * 60 * 60 * 1_000);
        let expiry_elapsed = elapsed.wrapping_add(timeout);
        let expiry_history = durations.elapsed_time(expiry_elapsed);
        let elapsed_zero = durations.elapsed_time(0);
        let history_time = durations.elapsed_time(elapsed);
        if let std::collections::btree_map::Entry::Vacant(entry) = state.users.entry(0) {
            let path = self.data_system_directory.join("users/0/app_idle_stats.xml");
            let history = entry.insert(UserHistory::default());
            history.read(&path, 0).map_err(history_failure)?;
        }
        let history = state.users.get_mut(&0).expect("system user history inserted");
        for (package, is_system_app) in packages {
            if is_system_app {
                history.report_system_update(&package, expiry_elapsed,
                    expiry_history, elapsed_zero);
            }
        }
        let path = self.data_system_directory.join("users/0/app_idle_stats.xml");
        history.write(&path, 0, history_time).map_err(history_failure)
    }

    /// Uses the `mPackageManager` retained by the original constructor, not a new Package
    /// authority lookup. The Package query occurs before entering mAppIdleLock, as in Java.
    pub fn initialize_defaults_from_context_package_manager(&self) -> Result<(), CallbackFailure> {
        {
            let mut state = lock(&self.state);
            if !state.system_services_ready {
                state.pending_initialize_defaults = true;
                return Ok(());
            }
        }
        let elapsed = native_system_clock_client::elapsed_realtime();
        let package_manager = self.constructor_package_manager()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let packages = package_manager.app_standby_installed_packages_for_system_user()
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        self.initialize_defaults_for_system_apps(packages.into_iter()
            .map(|row| (row.packageName, row.isSystemApp)).collect(),
            elapsed)
    }

    /// Phase-500 final `getInstalledApplications(SYSTEM_PACKAGE_FLAGS)` loop. AppId projection
    /// is performed per row, preserving PackageManager order and duplicate shared UIDs.
    pub fn populate_system_package_app_ids(&self) -> Result<(), String> {
        let package_manager = self.constructor_package_manager()
            .ok_or("AppStandby mPackageManager is null")?;
        let applications = package_manager.app_standby_installed_system_applications()
            .map_err(|error| format!("getInstalledApplications(SYSTEM_PACKAGE_FLAGS): {error:?}"))?;
        let mut state = lock(&self.state);
        for application in applications {
            state.system_package_app_ids.push(application.uid % 100_000);
        }
        Ok(())
    }

    /// Original AppStandbyController.getEstimatedLaunchTime under mAppIdleLock.
    pub fn get_estimated_launch_time(&self, package: &str, user: i32)
        -> Result<i64, CallbackFailure> {
        let _elapsed = native_system_clock_client::elapsed_realtime();
        let _monitor = self.app_idle_monitor.enter();
        let mut state = lock(&self.state);
        if let std::collections::btree_map::Entry::Vacant(entry) = state.users.entry(user) {
            let history = entry.insert(UserHistory::default());
            let path = self.data_system_directory.join("users").join(user.to_string())
                .join("app_idle_stats.xml");
            history.read(&path, user).map_err(history_failure)?;
        }
        Ok(state.users.get(&user).expect("user history published before read")
            .estimated_launch_time(package))
    }

    /// Original setter changes the same history field, with no flush or listener callback.
    pub fn set_estimated_launch_time(&self, package: &str, user: i32, when: i64)
        -> Result<(), CallbackFailure> {
        let _elapsed = native_system_clock_client::elapsed_realtime();
        let _monitor = self.app_idle_monitor.enter();
        let mut state = lock(&self.state);
        if let std::collections::btree_map::Entry::Vacant(entry) = state.users.entry(user) {
            let history = entry.insert(UserHistory::default());
            let path = self.data_system_directory.join("users").join(user.to_string())
                .join("app_idle_stats.xml");
            history.read(&path, user).map_err(history_failure)?;
        }
        state.users.get_mut(&user).expect("user history published before read")
            .set_estimated_launch_time(package, when);
        Ok(())
    }

    /// Original AppStandbyController.setLastJobRunTime under mAppIdleLock.
    pub fn set_last_job_run_time(&self, package: &str, user: i32, elapsed: i64)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let _monitor = self.app_idle_monitor.enter();
        let mut state = lock(&self.state);
        if let std::collections::btree_map::Entry::Vacant(entry) = state.users.entry(user) {
            // getUserHistory publishes the map before reading; preserve an accepted prefix
            // even when an uncaught read failure escapes. No per-job duplicate history.
            let history = entry.insert(UserHistory::default());
            let path = self.data_system_directory.join("users").join(user.to_string())
                .join("app_idle_stats.xml");
            history.read(&path, user)?;
        }
        let history_time = state.durations.as_ref()
            .ok_or("AppIdleHistory constructor is not connected")?.elapsed_time(elapsed);
        state.users.get_mut(&user).expect("original user history inserted")
            .set_last_job_run_time(package, history_time);
        Ok(()) // Original setter has no flush, Handler post, bucket change or listener callback.
    }

    /// Original flushToDisk: user XML first, then the duration snapshot under the same lock.
    /// UsageStats calls this only after releasing its own mLock.
    pub fn flush_to_disk(&self) -> Result<(), String> {
        let mut state = lock(&self.state);
        let elapsed = native_system_clock_client::elapsed_realtime();
        let history_time = state.durations.as_ref()
            .ok_or("AppIdleHistory constructor is not connected")?.elapsed_time(elapsed);
        for (&user, history) in &state.users {
            let path = self.data_system_directory.join("users").join(user.to_string()).join("app_idle_stats.xml");
            history.write(&path, user, history_time).map_err(|e| e.to_string())?;
        }
        state.durations.as_mut().expect("checked duration owner")
            .persist(&self.data_system_directory, native_system_clock_client::elapsed_realtime())
            .map_err(|e| e.to_string())
    }
    pub fn new(
        data_system_directory: impl Into<PathBuf>,
        app_scheduling_handler: Handler,
    ) -> Arc<Self> {
        Arc::new_cyclic(|weak| Self {
            data_system_directory: data_system_directory.into(),
            app_idle_monitor: Monitor::new(),
            state: Mutex::new(State::default()),
            constructor: Mutex::new(ConstructorState::default()),
            display_manager: Mutex::new(None),
            display_listener: Mutex::new(None),
            phase500: Mutex::new(phase500::Phase500State::default()),
            phase500_sources: Mutex::new(None),
            system_exemption_mode: Mutex::new(BTreeMap::new()),
            active_admin_apps: Mutex::new(BTreeMap::new()),
            admin_protected_packages: Mutex::new(BTreeMap::new()),
            package_access_listener_monitor: Monitor::new(),
            package_access_listeners: Mutex::new(Vec::new()),
            pending_idle_state_checks_monitor: Monitor::new(),
            pending_idle_state_checks: Mutex::new(BTreeMap::new()),
            is_charging: AtomicBool::new(false),
            app_idle_enabled: AtomicBool::new(false),
            admin_data_latch: CountDownLatch::one(),
            power_whitelist_monitor: Monitor::new(),
            power_whitelist: Mutex::new(BTreeSet::new()),
            headless_monitor: Monitor::new(),
            handler: app_scheduling_handler.typed(Arc::new(Dispatcher {
                owner: weak.clone(),
            })),
        })
    }

    /// AppStandbyInternal.postCheckIdleStates for the USER_STARTED receiver's concrete user.
    /// The pending timestamp is elapsed realtime; the Handler delay is computed later in its
    /// uptime clock, as in API-34 AppStandbyController. A dead queue's false send is ignored.
    pub fn post_check_idle_states(&self, user_id: i32) -> Result<(), String> {
        if user_id == -1 {
            return self.post_one_time_check_idle_states().map_err(|error| error.to_string());
        }
        {
            let _monitor = self.pending_idle_state_checks_monitor.enter();
            lock(&self.pending_idle_state_checks).insert(user_id,
                native_system_clock_client::elapsed_realtime());
        }
        self.send_check_idle_states(0)
    }

    /// Original postOneTimeCheckIdleStates, including pending flag's normal-only clear.
    /// UsageStats invokes this same method synchronously while retaining its own mLock.
    pub fn post_one_time_check_idle_states(&self) -> Result<(), CallbackFailure> {
        if lock(&self.phase500).boot_phase < phase500::PHASE_SYSTEM_SERVICES_READY {
            lock(&self.state).pending_one_time_check_idle_states = true;
            return Ok(());
        }
        match self.handler.send(Event::OneTimeCheckIdleStates,
            MessageOptions { what: phase500::MSG_ONE_TIME_CHECK_IDLE_STATES, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => {
                lock(&self.state).pending_one_time_check_idle_states = false;
                Ok(())
            },
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn send_check_idle_states(&self, delay_ms: u64) -> Result<(), String> {
        let options = MessageOptions { what: MSG_CHECK_IDLE_STATES, ..MessageOptions::default() };
        match self.handler.send_delayed(Event::CheckIdleStates, delay_ms, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(format!("AppStandby MSG_CHECK_IDLE_STATES enqueue: {error}")),
        }
    }

    fn check_idle_states_message(&self) -> Result<(), String> {
        // MyHandler first removes duplicate MSG_CHECK_IDLE_STATES. The original pending monitor
        // remains entered while individual entries are considered and any next check is posted.
        self.handler.handler().remove_messages(MSG_CHECK_IDLE_STATES);
        let now = native_system_clock_client::elapsed_realtime();
        let _monitor = self.pending_idle_state_checks_monitor.enter();
        let pending: Vec<(i32, i64)> = lock(&self.pending_idle_state_checks).iter().rev()
            .map(|(&user, &expiration)| (user, expiration)).collect();
        let mut earliest = i64::MAX;
        for (user, expiration) in pending {
            if expiration <= now {
                // checkIdleStates returns false before its UserManager/PM queries while disabled.
                // Once enabled, its live running-user and package traversal must be attached;
                // leaving the entry pending exposes that unfinished normal branch.
                if self.app_idle_enabled.load(Ordering::SeqCst) {
                    return Err(format!("AppStandby checkIdleStates({user}) running users / installed packages unfinished"));
                }
                lock(&self.pending_idle_state_checks).remove(&user);
                continue;
            }
            earliest = earliest.min(expiration);
        }
        if earliest != i64::MAX {
            self.send_check_idle_states((earliest - now) as u64)?;
        }
        Ok(())
    }

    /// AppStandbyInternal.onUserRemoved runs under mAppIdleLock, then removes that user's
    /// active-admin and protected-package entries under their nested monitors. USER_ALL remains
    /// a distinct protected-packages key and is not removed by an ordinary user removal.
    pub fn on_user_removed(&self, user_id: i32) {
        let mut state = lock(&self.state);
        state.users.remove(&user_id);
        lock(&self.active_admin_apps).remove(&user_id);
        lock(&self.admin_protected_packages).remove(&user_id);
    }

    /// Original addListener: identity deduplication, no initial replay.
    pub fn add_listener(&self, listener: Arc<dyn AppIdleStateChangeListener>) {
        let _monitor = self.package_access_listener_monitor.enter();
        let mut listeners = lock(&self.package_access_listeners);
        if !listeners.iter().any(|entry| entry.listener_identity()
            == listener.listener_identity()) { listeners.push(listener); }
    }

    pub fn remove_listener(&self, listener: &Arc<dyn AppIdleStateChangeListener>) {
        let _monitor = self.package_access_listener_monitor.enter();
        let mut listeners = lock(&self.package_access_listeners);
        if let Some(index) = listeners.iter().position(|entry| entry.listener_identity()
            == listener.listener_identity()) {
            listeners.remove(index);
        }
    }

    #[cfg(native_services_image)]
    const LOCAL_SERVICE_NAME: &str = "com.android.server.usage.AppStandbyInternal";

    #[cfg(native_services_image)]
    pub(crate) fn get() -> Option<Arc<Self>> {
        native_framework::native_local_services::get_typed_service(Self::LOCAL_SERVICE_NAME)
            .map(|owner| owner.downcast().expect("AppStandbyInternal provider type"))
    }

    /// The original LocalServices publication retains this same AppStandby object.
    #[cfg(native_services_image)]
    pub(crate) fn publish_internal(self: &Arc<Self>) -> Result<(), String> {
        use native_framework::native_local_services::{add_typed_service, DuplicateService};
        match add_typed_service(Self::LOCAL_SERVICE_NAME, self.clone()) {
            0 => Ok(()),
            _ => Err(DuplicateService.to_string()),
        }
    }

    #[cfg(not(native_services_image))]
    pub fn publish_internal(self: &Arc<Self>) -> Result<(), String> {
        use std::ffi::c_void;
        use crate::native_appstandby_internal_client::{Table, ListenerRegistration, RetainedListener, NAME};
        unsafe extern "C" fn release(context: *mut c_void) {
            drop(Arc::from_raw(context.cast::<NativeAppStandbyNetworkPolicyOwner>()));
        }
        unsafe extern "C" fn is_in_parole(context: *mut c_void) -> bool {
            (*context.cast::<NativeAppStandbyNetworkPolicyOwner>()).is_in_parole()
        }
        unsafe extern "C" fn add_listener(context: *mut c_void, registration: ListenerRegistration) {
            let listener = Arc::new(ForeignIdleListener(RetainedListener::from_owned(registration)));
            (*context.cast::<NativeAppStandbyNetworkPolicyOwner>()).add_listener(listener);
        }
        static TABLE: Table = Table { is_in_parole, add_listener };
        unsafe { native_framework::native_local_services::add_service(NAME,
            Arc::into_raw(self.clone()).cast_mut().cast(), (&TABLE as *const Table).cast(), release) }
            .map_err(|e| e.to_string())
    }

    /// API-34 PHASE_BOOT_COMPLETED first re-enters Injector.onBootPhase, which reads the same
    /// Context PackageManager's wellbeing package before querying BatteryManager.isCharging
    /// or posting the power-whitelist/headless-cache work. None of those later effects may be
    /// reported as successful while this first Framework PM getter is missing.
    pub fn on_boot_completed(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.phase1000_boot_completed()
    }

    /// The old file-existence-only readiness was not AOSP's phase500. Do not enable queries
    /// until UsageStats forwards the real observer/listener/initial-display sequence.
    pub fn on_system_services_ready(self: &Arc<Self>,
        settings: NativeAppStandbySettingsClient,
        device_config: SystemServerDeviceConfig)
        -> Result<(), SystemServicesReadyFailure> {
        *lock(&self.phase500_sources) = Some((settings.clone(), device_config.clone()));
        self.phase500_injector()?;
        self.phase500_constants(&settings, &device_config)?;
        self.phase500_register_app_ops()?;
        self.phase500_finish().map_err(Into::into)
    }

    /// AppStandbyController.getAppStandbyBucket(..., shouldObfuscateInstantApps=false), as
    /// called by UsageStatsManagerInternal. The disabled branch is the original initial value,
    /// not a fallback for an unimplemented phase-500 settings update.
    pub fn get_app_standby_bucket(&self, package: &str, user: i32, elapsed: i64)
        -> Result<i32, String> {
        self.get_app_standby_bucket_classified(Some(package), user, elapsed)
            .map_err(|error| error.to_string())
    }

    /// Same shouldObfuscateInstantApps=false query used by AMS.noteWakeupAlarm. Preserve
    /// ArrayMap's null package key and the original failure, rather than a String round trip.
    pub fn get_app_standby_bucket_classified(&self, package: Option<&str>, user: i32, elapsed: i64)
        -> Result<i32, CallbackFailure> {
        if !self.app_idle_enabled.load(Ordering::SeqCst) { return Ok(5); }
        let _ = elapsed; // AppIdleHistory.getPackageHistory ignores this API-34 argument.
        let _monitor = self.app_idle_monitor.enter();
        let mut state = lock(&self.state);
        if state.durations.is_none() {
            return Err(CallbackFailure::from_boxed(
                "AppIdleHistory constructor is not connected".into()));
        }
        if let std::collections::btree_map::Entry::Vacant(entry) = state.users.entry(user) {
            let path = self.data_system_directory.join("users").join(user.to_string())
                .join("app_idle_stats.xml");
            entry.insert(UserHistory::default()).read(&path, user)
                .map_err(history_failure)?;
        }
        Ok(state.users.get(&user).expect("user history inserted before read")
            .existing_bucket(package))
    }

    /// API-34 `AppStandbyController.setActiveAdminApps`.  `None` removes the user entry; an
    /// explicitly empty set remains an entry, matching `SparseArray.put(userId, adminPkgs)`.
    pub fn set_active_admin_apps(
        &self,
        admin_packages: Option<BTreeSet<String>>,
        user_id: i32,
    ) -> Result<(), String> {
        if user_id < 0 {
            return Err(format!(
                "AppStandby received negative admin user ID {user_id}"
            ));
        }
        if admin_packages.as_ref().map_or(false, |packages| {
            packages.iter().any(|package| package.is_empty())
        }) {
            return Err("AppStandby received an empty active-admin package name".to_owned());
        }
        let mut active_admin_apps = lock(&self.active_admin_apps);
        match admin_packages {
            Some(packages) => {
                active_admin_apps.insert(user_id, packages);
            }
            None => {
                active_admin_apps.remove(&user_id);
            }
        }
        Ok(())
    }

    /// UsageStatsManagerInternal delegates this original synchronous setter to AppStandby.
    /// Null/empty removes the entry; it neither changes buckets nor posts an idle callback.
    pub fn set_admin_protected_packages(&self, packages: Option<BTreeSet<String>>, user_id: i32) {
        let mut protected = lock(&self.admin_protected_packages);
        match packages.filter(|packages| !packages.is_empty()) {
            Some(packages) => { protected.insert(user_id, packages); }
            None => { protected.remove(&user_id); }
        }
    }

    fn is_admin_protected_package(&self, package: &str, user_id: i32) -> bool {
        let protected = lock(&self.admin_protected_packages);
        protected.get(&-1).map_or(false, |packages| packages.contains(package))
            || protected.get(&user_id).map_or(false, |packages| packages.contains(package))
    }

    /// API-34's one-shot admin-data latch. Repeated `countDown()` calls are harmless.
    pub fn on_admin_data_available(&self) {
        self.admin_data_latch.count_down();
    }

    /// Exact result for the current Package/Domain verifier path. Other idle packages remain an
    /// explicit scope edge until they become a real consumer of this staged owner.
    pub fn is_app_idle(
        &self,
        package_name: &str,
        uid_for_app_id: i32,
        user_id: i32,
    ) -> Result<bool, String> {
        // Original isAppIdleFiltered returns before validation, readiness, or history I/O.
        if !self.app_idle_enabled.load(Ordering::SeqCst)
            || self.is_charging.load(Ordering::SeqCst) {
            return Ok(false);
        }
        if package_name.is_empty() || uid_for_app_id < 0 || user_id < 0 {
            return Err("AppStandby received invalid package/UID/user facts".to_owned());
        }
        if !lock(&self.state).system_services_ready {
            return Err("AppStandby query arrived before system-services-ready".to_owned());
        }
        // Only after the enabled/not-charging gate, isAppIdleUnfiltered precedes
        // getAppMinBucket even for core packages; history lookup/creation is observable.
        let bucket = self.bucket(package_name, user_id)?;
        if bucket < IDLE_BUCKET_CUTOFF {
            return Ok(false);
        }
        // getAppMinBucket has its own live disabled check after the history operation.
        if !self.app_idle_enabled.load(Ordering::SeqCst) { return Ok(false); }
        let app_id = uid_for_app_id.rem_euclid(100_000);
        if app_id < FIRST_APPLICATION_UID || package_name == "android" {
            return Ok(false);
        }
        {
            let _monitor = self.power_whitelist_monitor.enter();
            if lock(&self.power_whitelist).contains(package_name) { return Ok(false); }
        }
        if self.is_admin_protected_package(package_name, user_id) {
            return Ok(false);
        }
        let _headless = self.headless_monitor.enter();
        let state = lock(&self.state);
        if state.headless_system_apps.contains(package_name) {
            return Ok(false);
        }
        Err(format!(
            "AppStandby non-headless idle policy for {package_name:?} is outside the current verification runtime path"
        ))
    }

    fn bucket(&self, package_name: &str, user_id: i32) -> Result<i32, String> {
        let mut state = lock(&self.state);
        if let std::collections::btree_map::Entry::Vacant(entry) = state.users.entry(user_id) {
            let path = self
                .data_system_directory
                .join("users")
                .join(user_id.to_string())
                .join("app_idle_stats.xml");
            // The user map exists before I/O; accepted prefix records survive later failures.
            entry.insert(UserHistory::default()).read(&path, user_id).map_err(|e| e.to_string())?;
        }
        Ok(state.users.get_mut(&user_id).expect("history inserted before read").bucket(package_name))
    }
}


fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}


#[cfg(native_services_image)]
use native_framework::{native_atomic_file, native_binder_death, native_display_manager_client, native_trace_client, native_xml};
