// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SyncManager construction and its independently published, possibly partial singleton.
//! Missing cross-owner adapters are required capabilities, not successful default callbacks.
//! ContentService/Host adapts this API; this owner has no dependency on ContentService.

use crate::sync_storage::{accounts::AccountRestoreSources, owner::SyncStorageOwner, EndPoint, StorageError};
use crate::native_account_state::{Account, AppPermissionChangeListener};
use crate::native_account_service::NativeAccountLocalService;
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeApplicationContext, NativeBroadcastReceiver, NativeRegisteredReceiver,
    NativeSystemActivityThread, ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_bundle::Bundle;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor, HandlerThread};
use native_framework::native_intent::IntentFilter;
use native_monitor_client::Monitor;
use native_framework::native_sync_adapters_cache::{SyncAdapterCacheListener, SyncAdapterType, SyncAdaptersCache};
use once_cell::sync::{Lazy, OnceCell};
use std::{collections::BTreeMap, path::PathBuf, sync::{Arc, Mutex}};

/// Original owner failure, retained through construction, Handler dispatch and Host adaptation.
pub type SyncResult<T> = Result<T, CallbackFailure>;

// Selected core-diagnostic endpoints only. These are process-local whole-owner
// identities, not a cross-process token or a new message/sequence identifier.
pub(in crate::sync_storage) fn sync_window_diag(phase: &str, manager: Option<usize>, owner: Option<usize>,
    detail: std::fmt::Arguments<'_>, failure: Option<&CallbackFailure>) {
    if failure.is_none() && !native_framework::native_log_output::is_debug_loggable(c"NativeWindowDiag") {
        return;
    }
    let ready = native_framework::native_system_properties::get_boolean(
        "ro.boot.native_core_diagnostic_ams_ready", false).unwrap_or(false);
    let core = native_framework::native_system_properties::get_boolean(
        "ro.boot.native_core_diagnostic", false).unwrap_or(false);
    if !(ready || core) { return; }
    let status = match failure {
        None => "failure=none".to_owned(),
        Some(failure) => {
            let readout = native_framework::native_throwable_sdk::borrowed_readout(failure);
            format!("failure={} readout_available={} unknown_host={:?} runtime_exception={:?} java_error={:?} thread_death={:?} membership={:?} class=UNKNOWN",
                if readout.is_some() { "producer_readout" } else { "opaque" },
                readout.as_ref().map_or(false, |view| !view.context.is_null()),
                readout.as_ref().map(|view| view.operations.unknown_host),
                readout.as_ref().map(|view| view.operations.runtime_exception),
                readout.as_ref().map(|view| view.operations.java_error),
                readout.as_ref().map(|view| view.operations.thread_death),
                native_framework::native_throwable_sdk::catch_membership(failure))
        }
    };
    native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM,
        "NativeWindowDiag", &format!("DIAG sync phase={phase} manager_local={manager:?} owner_local={owner:?} {detail} {status} payload=REDACTED"));
}

/// Actual direct Package Binder failure and its original checked-Remote classification.
pub struct SyncPackageFailure {
    /// Same owned producer failure, never a new diagnostic exception.
    pub original: CallbackFailure,
    /// Declared by the original Framework Binder producer, not inferred from transport codes.
    pub remote: bool,
}

pub(in crate::sync_storage) fn binder_failure(status: binder::Status) -> CallbackFailure {
    match native_framework::native_binder_death::proxy::into_uncaught_exception(status) {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(status) => CallbackFailure::new(status),
    }
}
pub(in crate::sync_storage) fn storage_failure(error: StorageError) -> CallbackFailure {
    let error = match error.downcast::<CallbackFailure>() { Ok(original) => return *original, Err(error) => error };
    match error.downcast::<binder::Status>() { Ok(original) => binder_failure(*original),
        Err(error) => CallbackFailure::from_boxed(error) }
}

/// SyncLogger singleton capability. Its implementation must own the original rotating writer
/// and IoThread path; construction cannot substitute logcat or a disabled logger.
pub trait SyncLogger: Send + Sync {
    /// Original enabled(), after getInstance selected the actual property/build branch.
    fn enabled(&self) -> bool;
    /// Original Object[] log message, evaluated by the selected logger.
    fn log(&self, message: String) -> SyncResult<()>;
    /// SyncJobService.onStartJob's FileUtils.deleteOlderFiles pass.
    fn purge_old_logs(&self) -> SyncResult<()>;
}

/// SyncManagerConstants' original object, including its BackgroundThread observer.
pub trait SyncConstants: Send + Sync {
    /// PHASE_ACTIVITY_MANAGER_READY's original asynchronous start operation.
    fn start(&self) -> SyncResult<()>;
    /// Initial retry delay in the original seconds unit.
    fn initial_retry_seconds(&self) -> i32;
    /// Multiplier used by the original retry-backoff calculation.
    fn retry_increase_factor(&self) -> f32;
    /// Maximum retry delay in seconds.
    fn max_retry_seconds(&self) -> i32;
    /// Retry limit before the operation loses its standby exemption.
    fn max_retries_with_standby_exemption(&self) -> i32;
    /// Original temporary-exemption whitelist duration in seconds.
    fn exemption_whitelist_seconds(&self) -> i32;
}

/// Original volatile provisioned field and constructor-local observer lifecycle.
pub trait SyncProvisioned: Send + Sync {
    /// First Settings read, registration, reread and possible unregister, in original order.
    fn initialize(&self, handler_monitor: &Monitor) -> SyncResult<()>;
    /// Current field, not a second Settings read.
    fn is_provisioned(&self) -> bool;
}

/// Strong reference to an existing LocalServices or AppCloning owner. This transports object
/// lifetime only; it never replaces that owner's operations with a local state projection.
pub type RetainedOwner = Arc<dyn std::any::Any + Send + Sync>;

/// AccountManagerService's same-process, system-only projections consumed by
/// SyncManager. The adapter must retain the published Account authority; a
/// Binder-visible account query has different visibility semantics.
pub trait SyncAccountAuthority: Send + Sync {
    /// Validates AccountManager state for the unlocking user before adapter cache refresh.
    fn validate_accounts(&self, user: u32) -> SyncResult<()>;
    /// Returns accounts belonging to AMS-started users for running-account reconciliation.
    fn running_accounts(&self) -> SyncResult<Vec<(Account, u32)>>;
    /// Returns accounts belonging to alive users for stale JobStore cleanup.
    fn all_accounts(&self) -> SyncResult<Vec<(Account, u32)>>;
    /// Returns the UserManager alive-user projection used by AccountManager.
    fn alive_users(&self) -> SyncResult<Vec<u32>>;
    /// Queries one user's accounts with the supplied Context operation package.
    fn accounts_for_user(&self, user: u32, op_package: &str) -> SyncResult<Vec<Account>>;
}

/// JobSchedulerInternal LocalService, distinct from the public Context manager.
pub trait SyncJobSchedulerInternal: Send + Sync {
    /// Returns system-owned jobs in the SyncManager namespace after source filtering.
    fn system_scheduled_own_jobs(&self, namespace: &str)
        -> SyncResult<Vec<native_framework::native_job_info::JobInfo>>;
    /// Returns JobScheduler's persisted-job diagnostics.
    fn persist_stats(&self) -> SyncResult<String>;
}

/// Cross-owner constructor calls which still need production adapters. Every operation is
/// mandatory and is invoked at its AOSP assignment point, not eagerly by the Host.
pub trait SyncConstructorSources: Send + Sync {
    /// Same original ActivityThread retained by this Context, never a second component host.
    fn activity_thread(&self) -> Arc<NativeSystemActivityThread>;
    /// Queries the retained ActivityManager's start-mode policy for this UID and package.
    fn app_start_mode_disabled(&self, activity: &RetainedOwner, uid: i32,
        package: &str) -> SyncResult<bool>;
    /// Queries the retained PackageManagerInternal's original per-user launch fact.
    fn was_package_ever_launched(&self, package_internal: &RetainedOwner,
        package: &str, user: i32) -> SyncResult<bool>;
    /// Requests account access and retains the original asynchronous grant callback.
    fn request_account_access(&self, account: &Account, package: &str, user: i32,
        callback: Arc<dyn Fn(bool) -> SyncResult<()> + Send + Sync>) -> SyncResult<()>;
    /// Reports scheduling to the original AppStandby owner with its exemption value.
    fn report_sync_scheduled(&self, package: &str, user: i32, exempted: bool) -> SyncResult<()>;
    /// Reports the original exempted-sync start to AppStandby.
    fn report_exempted_sync_start(&self, package: &str, user: i32) -> SyncResult<()>;
    /// Records the sync start using the retained BatteryStats client and original UID.
    fn battery_sync_start(&self, client: &Arc<crate::native_battery_stats_device_idle::BatteryStatsServiceClient>, name: &str, uid: i32) -> SyncResult<()>;
    /// Records the matching sync finish using the same BatteryStats client.
    fn battery_sync_finish(&self, client: &Arc<crate::native_battery_stats_device_idle::BatteryStatsServiceClient>, name: &str, uid: i32) -> SyncResult<()>;
    /// Requests the original DeviceIdle temporary whitelist duration in milliseconds.
    fn device_idle_temp_whitelist(&self, package: &str, user: i32, duration_millis: i64) -> SyncResult<()>;
    /// Reads the original TrafficStats received-byte value for this UID.
    fn uid_rx_bytes(&self, uid: i32) -> SyncResult<i64>;
    /// Reads the original TrafficStats transmitted-byte value for this UID.
    fn uid_tx_bytes(&self, uid: i32) -> SyncResult<i64>;
    /// Original PackageManagerInternal.filterAppAccess(package, callingUid, user).
    fn filter_adapter_package_access(&self, _internal: &RetainedOwner, _package: &str, _calling_uid: u32,
        _user: i32) -> SyncResult<bool> {
        Err(missing("PackageManagerInternal.filterAppAccess"))
    }
    /// Same AccountManagerService singleton used by the constructor's LocalService.
    fn sync_account_authority(&self) -> SyncResult<Arc<dyn SyncAccountAuthority>> {
        Err(missing("AccountManagerService Sync local authority"))
    }
    /// Context/SystemServiceRegistry's one cached default JobScheduler instance.
    fn context_job_scheduler(&self, _context: &NativeApplicationContext)
        -> SyncResult<native_framework::native_job_scheduler_client::JobScheduler> {
        Err(missing("Context cached JobScheduler"))
    }
    /// JobInfo.Builder.build's two same-process Compatibility calls, in source order.
    fn job_builder_compatibility(&self) -> (bool, bool);
    /// Retrieves JobSchedulerInternal from LocalServices; absence is a distinct result.
    fn job_scheduler_internal(&self) -> SyncResult<Option<Arc<dyn SyncJobSchedulerInternal>>> {
        Ok(None)
    }
    /// AccountSyncSettingsBackupHelper.accountAdded, only if the running set grows.
    fn account_added_backup(&self, _context: &NativeApplicationContext, _user: i32)
        -> SyncResult<()> {
        Err(missing("AccountSyncSettingsBackupHelper.accountAdded"))
    }
    /// SyncLogger.getInstance, shared by manager and storage.
    fn logger(&self) -> SyncResult<Arc<dyn SyncLogger>>;
    /// new SyncManagerConstants(context), without calling start yet.
    fn constants(&self, context: &NativeApplicationContext, background: &Handler)
        -> SyncResult<Arc<dyn SyncConstants>>;
    /// AppCloningDeviceConfigHelper.getInstance, including its main-executor listener.
    fn app_cloning(&self, context: &NativeApplicationContext) -> SyncResult<RetainedOwner>;
    /// Original resource read at the left-hand side of the clone-policy short circuit.
    fn app_cloning_resource_enabled(&self, context: &NativeApplicationContext) -> SyncResult<bool>;
    /// Reads the already-captured helper, without a new DeviceConfig query or lookup.
    fn app_cloning_enabled(&self, helper: &RetainedOwner) -> SyncResult<bool>;
    /// AppGlobals.getPackageManager().getPackageInfo(package, 0, user): absent package,
    /// absent restrictedAccountType and an explicit empty type remain distinct.
    fn restricted_account_type(&self, package: &str, user: i32)
        -> Result<Option<Option<String>>, SyncPackageFailure>;
    /// Original LocalServices AccountManagerInternal lookup; null is retained until the later
    /// addOnAppPermissionChangeListener dereference, after PackageInternal/AMI lookups.
    fn account_internal(&self) -> SyncResult<Option<NativeAccountLocalService>>;
    /// Original LocalServices PackageManagerInternal lookup; null remains nullable.
    fn package_internal(&self) -> SyncResult<Option<RetainedOwner>>;
    /// Storage's already-captured PackageManagerInternal; no second lookup or readiness check.
    fn sync_status_access(&self, package: Option<&RetainedOwner>)
        -> SyncResult<Arc<dyn crate::sync_storage::owner::SyncStatusAccess>>;
    /// Original LocalServices ActivityManagerInternal lookup; null remains nullable.
    fn activity_internal(&self) -> SyncResult<Option<RetainedOwner>>;
    /// IBatteryStats.Stub.asInterface(ServiceManager.getService("batterystats")).
    fn battery_stats(&self) -> SyncResult<Option<Arc<crate::native_battery_stats_device_idle::BatteryStatsServiceClient>>>;
    /// Allocate the actual provisioned field/observer object, before its first Settings read.
    fn provisioned(&self, context: &NativeApplicationContext) -> SyncResult<Arc<dyn SyncProvisioned>>;
    /// Build.FINGERPRINT at the original final log argument evaluation.
    fn build_fingerprint(&self) -> SyncResult<String>;
    /// Original canAccessAccount, including AccountManager and system-application fallback.
    /// The final integer is deliberately the source call's userId, despite the callee's UID
    /// interpretation; do not silently correct the API-34 allowlist call site.
    fn can_access_account(&self, context: &NativeApplicationContext, account: &Account,
        package: &str, uid: i32) -> SyncResult<bool>;
}

/// Original scheduleSync argument carrier. Nullable account/authority/extras are not empty
/// account lists, empty authority names or a replacement Bundle.
#[derive(Clone)]
pub struct SyncRequest {
    /// Optional requested account.
    pub account: Option<Account>,
    /// UserHandle identifier, including USER_ALL.
    pub user_id: i32,
    /// SyncOperation reason.
    pub reason: i32,
    /// Optional requested authority.
    pub authority: Option<String>,
    /// Original extras reference.
    pub extras: Option<Bundle>,
    /// Requested syncable state.
    pub target_sync_state: i32,
    /// Exemption passed by the original caller.
    pub sync_exemption: i32,
    /// Original calling UID.
    pub calling_uid: i32,
    /// Original calling PID.
    pub calling_pid: i32,
    /// Original calling package, nullable for constructor listeners.
    pub calling_package: Option<String>,
}

/// Original EndPoint.matchesSpec inputs; null means all, never an empty Account/provider.
#[derive(Clone)]
pub struct SyncTarget {
    /// Original account filter; absent matches every account.
    pub account: Option<Account>,
    /// Original authority filter; absent matches every provider.
    pub authority: Option<String>,
    /// Original user filter; -1 matches every user.
    pub user: i32,
}
impl SyncTarget {
    pub(in crate::sync_storage) fn matches(&self, endpoint: &EndPoint) -> bool {
        (self.user == -1 || self.user == endpoint.user_id)
            && self.account.as_ref().map_or(true, |account| account == &endpoint.account)
            && self.authority.as_ref().map_or(true, |authority| Some(authority) == endpoint.provider.as_ref())
    }
}

/// ContentService.scheduleLocalSync arguments without importing the Content owner.
pub struct LocalSyncRequest {
    /// Original caller's user.
    pub user_id: i32,
    /// Original caller's UID.
    pub uid: u32,
    /// Original caller's PID.
    pub pid: i32,
    /// Original caller's package.
    pub package: String,
    /// Changed provider authority.
    pub authority: String,
    /// Original sync exemption.
    pub exemption: i32,
}

/// Same-owner execution half. Construction installs callbacks to these methods; the current
/// execution owner retains explicit errors for scheduling/receiver dependencies not yet paired.
pub trait SyncExecution: Send + Sync {
    /// Clears the target's pending schedules and original stored retry state.
    fn clear_scheduled(&self, manager: &SyncManager, target: SyncTarget) -> SyncResult<()>;
    /// Cancels scheduled operations matching the original target and extras.
    fn cancel_scheduled(&self, manager: &SyncManager, target: SyncTarget, extras: Bundle) -> SyncResult<()>;
    /// Cancels active operations with the original nullable extras filter and reason.
    fn cancel_active(&self, target: SyncTarget, extras: Option<Bundle>, why: &str) -> SyncResult<()>;
    /// Posts the original periodic-sync update with its period, flex and nullable extras.
    fn update_periodic(&self, target: SyncTarget, period: i64, flex: i64, extras: Option<Bundle>) -> SyncResult<()>;
    /// Removes periodic operations matching the original target and nullable extras.
    fn remove_periodic(&self, target: SyncTarget, extras: Option<Bundle>, why: &str) -> SyncResult<()>;
    /// Returns the original target's periodic requests from its scheduled jobs.
    fn periodic_syncs(&self, manager: &SyncManager, target: SyncTarget)
        -> SyncResult<Vec<native_framework::native_content_runtime::sync_types::SyncRequest>>;
    /// SyncJobService MESSAGE_START_SYNC, after its class-static maps are assigned.
    fn post_start_sync(&self, operation: crate::sync_storage::PersistedSyncOperation) -> SyncResult<()>;
    /// Original stop message and reschedule/backoff arguments.
    fn post_stop_sync(&self, operation: crate::sync_storage::PersistedSyncOperation,
        reschedule: bool, backoff: bool) -> SyncResult<()>;
    /// Binds typed messages to the original Handler immediately after its assignment.
    fn attach_handler(self: Arc<Self>, manager: Arc<SyncManager>, handler: &Handler);
    /// Original scheduleSync, on the invoking callback's thread and identity.
    fn schedule_sync(&self, manager: &SyncManager, request: SyncRequest) -> SyncResult<()>;
    /// Schedules with the original delay and explicit readiness-check decision.
    fn schedule_sync_with_ready(&self, manager: &SyncManager, request: SyncRequest,
        delay: i64, check_ready: bool) -> SyncResult<()>;
    /// Original scheduleLocalSync.
    fn schedule_local_sync(&self, manager: &SyncManager, request: LocalSyncRequest) -> SyncResult<()>;
    /// Original updateOrAddPeriodicSync, including its SyncHandler message.
    fn add_periodic(&self, manager: &SyncManager, target: &EndPoint, extras: Bundle,
        period: i64, flex: i64) -> SyncResult<()>;
    /// Original removeSyncsForAuthority.
    fn remove_authority(&self, manager: &SyncManager, target: &EndPoint, why: &str) -> SyncResult<()>;
    /// Connectivity receiver's real query, field update, backoff clear and rescheduling.
    fn connectivity_changed(&self, manager: &SyncManager) -> SyncResult<()>;
    /// Original user receiver branch; nullable/missing-user filtering remains in this owner.
    fn user_broadcast(&self, manager: &SyncManager, action: &str, user: i32) -> SyncResult<()>;
    /// Original MESSAGE_ACCOUNTS_UPDATED posting using getSendingUserId().
    fn accounts_updated(&self, manager: &SyncManager, user: i32) -> SyncResult<()>;
    /// Original shutdown getJobStats, including nullable JobSchedulerInternal.
    fn job_stats(&self) -> SyncResult<String>;
}

/// Constructor inputs, retaining the original Context and existing shared BackgroundThread.
/// No field causes an owner lookup or callback registration before construct() reaches it.
pub struct SyncManagerConstructor {
    /// Original system Context.
    pub context: NativeApplicationContext,
    /// Existing system ActivityThread used by Context's receiver dispatcher.
    pub activity_thread: Arc<NativeSystemActivityThread>,
    /// Original BackgroundThread Handler/Looper, not a newly created worker.
    pub background: Handler,
    /// Environment.getDataDirectory value.
    pub data_directory: PathBuf,
    /// Original factory-test argument.
    pub factory_test: bool,
    /// Real Account/Package/Bundle/XML restore dependencies.
    pub restore_sources: Arc<dyn AccountRestoreSources>,
    /// Required cross-owner constructor adapters.
    pub sources: Arc<dyn SyncConstructorSources>,
    /// Required real Sync execution consumer.
    pub execution: Arc<dyn SyncExecution>,
}

/// Original manager identity. Fields assigned after sInstance remain absent after a thrown
/// constructor. Existing listeners/receivers retain that exact instance; there is no rollback.
pub struct SyncManager {
    // Native reference to Java's original `this`, not a second manager/state or strong cycle.
    self_reference: std::sync::Weak<SyncManager>,
    sources: Arc<dyn SyncConstructorSources>,
    context: OnceCell<NativeApplicationContext>,
    logger: OnceCell<Arc<dyn SyncLogger>>,
    storage: OnceCell<Arc<SyncStorageOwner>>,
    adapters: OnceCell<Arc<SyncAdaptersCache>>,
    thread: OnceCell<HandlerThread>,
    handler: OnceCell<Handler>,
    handler_monitor: Monitor,
    constants: OnceCell<Arc<dyn SyncConstants>>,
    cloning: OnceCell<RetainedOwner>,
    notification: OnceCell<Option<native_framework::native_activity_thread_runtime::NativeContextNotificationManager>>,
    power: OnceCell<Option<native_framework::native_activity_thread_runtime::NativeContextPowerManager>>,
    users: OnceCell<Option<native_framework::native_activity_thread_runtime::NativeContextUserManager>>,
    accounts: OnceCell<Option<native_framework::native_activity_thread_runtime::NativeContextAccountManager>>,
    account_internal: OnceCell<Option<NativeAccountLocalService>>,
    package_internal: OnceCell<Option<RetainedOwner>>,
    activity_internal: OnceCell<Option<RetainedOwner>>,
    battery_stats: OnceCell<Option<Arc<crate::native_battery_stats_device_idle::BatteryStatsServiceClient>>>,
    wake_lock: OnceCell<Arc<native_framework::native_power_manager_client::PowerWakeLock>>,
    provisioned: OnceCell<Arc<dyn SyncProvisioned>>,
    receivers: Mutex<Vec<NativeRegisteredReceiver>>,
    unlocked: Mutex<BTreeMap<i32, bool>>,
    execution: Arc<dyn SyncExecution>,
}

static INSTANCE: Mutex<Option<Arc<SyncManager>>> = Mutex::new(None);
static CLASS_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);

fn missing(field: &str) -> CallbackFailure {
    CallbackFailure::new(binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
        Some(field)))
}

impl SyncManagerConstructor {
    /// Runs API-34's actual assignment/registration order. It cannot be used by the Host until
    /// every required dependency has a production implementation; there are no fallback ones.
    pub fn construct(&self) -> SyncResult<Arc<SyncManager>> {
        // Original SyncManager static property is read once before constructor execution.
        crate::sync_storage::execution::local_sync_delay()?;
        let manager = Arc::new_cyclic(|self_reference| SyncManager {
            self_reference: self_reference.clone(),
            sources: self.sources.clone(),
            context: OnceCell::new(), logger: OnceCell::new(), storage: OnceCell::new(),
            adapters: OnceCell::new(), thread: OnceCell::new(), handler: OnceCell::new(),
            handler_monitor: Monitor::new(), constants: OnceCell::new(), cloning: OnceCell::new(),
            notification: OnceCell::new(), power: OnceCell::new(), users: OnceCell::new(),
            accounts: OnceCell::new(), account_internal: OnceCell::new(),
            package_internal: OnceCell::new(), activity_internal: OnceCell::new(),
            battery_stats: OnceCell::new(), wake_lock: OnceCell::new(), provisioned: OnceCell::new(),
            receivers: Mutex::new(Vec::new()), unlocked: Mutex::new(BTreeMap::new()),
            execution: self.execution.clone(),
        });
        {
            let _monitor = CLASS_MONITOR.enter();
            let first = {
                let mut current = INSTANCE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if current.is_none() { *current = Some(manager.clone()); true } else { false }
            };
            if !first {
                native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM, "SyncManager",
                    "SyncManager instantiated multiple times")
                    .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            }
        }
        let _ = manager.context.set(self.context.clone());
        let _ = manager.logger.set(self.sources.logger()?);
        SyncStorageOwner::init(&self.background, &self.data_directory,
            self.restore_sources.clone(), || {
                SyncStorageOwner::get_singleton()
                    .expect("Storage publishes itself before its constructor prelude")
                    .initialize_context_fields(&self.context, self.activity_thread.clone(), self.sources.logger()?,
                        || self.sources.package_internal(), |package| self.sources.sync_status_access(package))
            }).map_err(storage_failure)?;
        let storage = SyncStorageOwner::get_singleton().expect("completed Storage.init");
        let _ = manager.storage.set(storage.clone());
        let owner = manager.clone();
        storage.set_on_sync_request_listener(Arc::new(move |target, reason, extras, exemption, uid, pid| {
            owner.execution.schedule_sync(&owner, SyncRequest {
                account: Some(target.account.clone()), user_id: target.user_id, reason,
                authority: target.provider.clone(), extras: Some(extras), target_sync_state: -2,
                sync_exemption: exemption, calling_uid: uid, calling_pid: pid, calling_package: None,
            }).map_err(|error| Box::new(error) as StorageError)
        }));
        let owner = manager.clone();
        storage.set_periodic_sync_added_listener(Arc::new(move |target, extras, period, flex| {
            owner.execution.add_periodic(&owner, target, extras, period, flex)
                .map_err(|error| Box::new(error) as StorageError)
        }));
        let owner = manager.clone();
        storage.set_on_authority_removed_listener(Arc::new(move |target| {
            owner.execution.remove_authority(&owner, target, "onAuthorityRemoved")
                .map_err(|error| Box::new(error) as StorageError)
        }));
        let adapters = SyncAdaptersCache::new(self.context.clone(), self.activity_thread.clone(),
            self.background.clone()).map_err(|error| error.into_callback_failure())?;
        let _ = manager.adapters.set(adapters.clone());
        let thread = HandlerThread::construct("SyncManager", 10).map_err(native_framework::native_handler_runtime::callback_failure_from_io)?;
        let _ = manager.thread.set(thread);
        manager.thread.get().unwrap().start_constructed().map_err(native_framework::native_handler_runtime::callback_failure_from_io)?;
        let handler = manager.thread.get().unwrap().queue().create_handler(false, false);
        let _ = manager.handler.set(handler.clone());
        manager.execution.clone().attach_handler(manager.clone(), &handler);
        adapters.set_listener(Arc::new(AdapterListener(manager.clone())), handler);
        let _ = manager.constants.set(self.sources.constants(&self.context, &self.background)?);
        let _ = manager.cloning.set(self.sources.app_cloning(&self.context)?);
        manager.register(self, ReceiverKind::Connectivity,
            &["android.net.conn.CONNECTIVITY_CHANGE"], 0, self.context.user_id() as i32)?;
        manager.register(self, ReceiverKind::Shutdown,
            &["android.intent.action.ACTION_SHUTDOWN"], 1000, self.context.user_id() as i32)?;
        manager.register(self, ReceiverKind::User,
            &["android.intent.action.USER_REMOVED", "android.intent.action.USER_UNLOCKED",
                "android.intent.action.USER_STOPPED"], 0, -1)?;
        manager.register(self, ReceiverKind::Time,
            &["android.intent.action.TIME_SET"], 0, self.context.user_id() as i32)?;
        let _ = manager.notification.set(if self.factory_test { None } else {
            self.context.notification_manager().map_err(binder_failure)?
        });
        let _ = manager.power.set(self.context.power_manager().map_err(binder_failure)?);
        let _ = manager.users.set(self.context.user_manager().map_err(binder_failure)?);
        let _ = manager.accounts.set(self.context.account_manager().map_err(binder_failure)?);
        let _ = manager.account_internal.set(self.sources.account_internal()?);
        let _ = manager.package_internal.set(self.sources.package_internal()?);
        let _ = manager.activity_internal.set(self.sources.activity_internal()?);
        manager.account_internal.get().and_then(Option::as_ref)
            .ok_or_else(|| missing("mAccountManagerInternal"))?.add_app_permission_change_listener(
            Arc::new(PermissionListener(manager.clone())));
        let _ = manager.battery_stats.set(self.sources.battery_stats()?);
        let wake_lock = manager.power.get().and_then(Option::as_ref)
            .ok_or_else(|| missing("mPowerManager"))?.new_wake_lock(1, "SyncLoopWakeLock")
            .map_err(binder_failure)?;
        let _ = manager.wake_lock.set(Arc::new(wake_lock));
        manager.wake_lock.get().unwrap().set_reference_counted(false);
        let _ = manager.provisioned.set(self.sources.provisioned(&self.context)?);
        manager.provisioned.get().unwrap().initialize(&manager.handler_monitor)?;
        if !self.factory_test {
            manager.register(self, ReceiverKind::Accounts,
                &["android.accounts.LOGIN_ACCOUNTS_CHANGED"], 0, -1)?;
        }
        manager.allowlist_adapters(self.sources.as_ref())?;
        manager.logger()?.log(format!("Sync manager initialized: {}", self.sources.build_fingerprint()?))?;
        Ok(manager)
    }
}

impl SyncManager {
    pub(in crate::sync_storage) fn retained_self(&self) -> Arc<Self> {
        self.self_reference.upgrade().expect("original live SyncManager caller")
    }
    /// Schedules the request through the existing execution path.
    pub fn schedule_sync(&self, request: SyncRequest) -> SyncResult<()> {
        self.execution.schedule_sync(self, request)
    }
    pub(in crate::sync_storage) fn execution_schedule_ready(&self, request: SyncRequest, delay: i64, check_ready: bool) -> SyncResult<()> {
        self.execution.schedule_sync_with_ready(self, request, delay, check_ready)
    }
    /// Clears scheduled operations for the target.
    pub fn clear_scheduled_sync_operations(&self, target: SyncTarget) -> SyncResult<()> {
        self.execution.clear_scheduled(self, target)
    }
    /// Cancels scheduled operations matching the target and extras.
    pub fn cancel_scheduled_sync_operation(&self, target: SyncTarget, extras: Bundle) -> SyncResult<()> {
        self.execution.cancel_scheduled(self, target, extras)
    }
    /// Cancels active syncs using the nullable extras filter and reason.
    pub fn cancel_active_sync(&self, target: SyncTarget, extras: Option<Bundle>, why: &str) -> SyncResult<()> {
        self.execution.cancel_active(target, extras, why)
    }
    /// Updates the periodic sync using seconds and nullable extras.
    pub fn update_or_add_periodic_sync(&self, target: SyncTarget, period_seconds: i64,
        flex_seconds: i64, extras: Option<Bundle>) -> SyncResult<()> {
        self.execution.update_periodic(target, period_seconds, flex_seconds, extras)
    }
    /// Removes periodic syncs matching the target and nullable extras.
    pub fn remove_periodic_sync(&self, target: SyncTarget, extras: Option<Bundle>, why: &str) -> SyncResult<()> {
        self.execution.remove_periodic(target, extras, why)
    }
    /// Returns the periodic requests matching the target.
    pub fn periodic_syncs(&self, target: SyncTarget)
        -> SyncResult<Vec<native_framework::native_content_runtime::sync_types::SyncRequest>> {
        self.execution.periodic_syncs(self, target)
    }
    /// Returns adapter packages in their original order after caller visibility filtering.
    pub fn sync_adapter_packages_for_authority(&self, authority: &str, uid: u32, user: i32)
        -> SyncResult<Vec<String>> {
        let packages = self.adapters().ok_or_else(|| missing("mSyncAdapters"))?
            .get_sync_adapter_packages_for_authority(authority, user).map_err(|error| error.into_callback_failure())?;
        let mut visible = Vec::new();
        for package in packages {
            if !self.sources.filter_adapter_package_access(self.package_internal()?, &package, uid, user)? { visible.push(package); }
        }
        Ok(visible)
    }
    /// Reads the target's automatic-sync setting from storage.
    pub fn get_sync_automatically(&self, target: SyncTarget) -> SyncResult<bool> {
        self.storage().ok_or_else(|| missing("mSyncStorageEngine"))?
            .get_sync_automatically(&target).map_err(storage_failure)
    }
    /// Writes automatic-sync state with the original exemption and caller identity.
    pub fn set_sync_automatically(&self, target: SyncTarget, enabled: bool, exemption: i32,
        uid: i32, pid: i32) -> SyncResult<()> {
        self.storage().ok_or_else(|| missing("mSyncStorageEngine"))?
            .set_sync_automatically(target, enabled, exemption, uid, pid).map_err(storage_failure)
    }
    /// Reads the target's syncability through the existing execution policy.
    pub fn get_is_syncable(&self, target: SyncTarget) -> SyncResult<i32> {
        self.compute_syncable(target.account.as_ref(), target.authority.as_deref(), target.user, false)
    }
    /// Writes syncability with the original caller UID and PID.
    pub fn set_is_syncable(&self, target: SyncTarget, syncable: i32, uid: i32, pid: i32) -> SyncResult<()> {
        self.storage().ok_or_else(|| missing("mSyncStorageEngine"))?
            .set_is_syncable(target, syncable, uid, pid).map_err(storage_failure)
    }
    pub(in crate::sync_storage) fn compute_syncable(&self, account: Option<&Account>, authority: Option<&str>, user: i32,
        check_access: bool) -> SyncResult<i32> {
        let state = self.is_syncable_with_user_policy(account, authority, user)?;
        if state == 0 { return Ok(0); }
        let account = account.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let service = self.adapters().ok_or_else(|| missing("mSyncAdapters"))?
            .get_service_info(crate::sync_storage::paired_string_argument(authority, "SyncAdaptersCache.getServiceInfo")?,
                &account.account_type, user).map_err(|error| error.into_callback_failure())?;
        let Some(service) = service else { return Ok(0); };
        let package = service.package_name.clone();
        let activity = self.activity_internal.get().and_then(Option::as_ref)
            .ok_or_else(|| missing("mAmi"))?;
        if self.sources.app_start_mode_disabled(activity, service.uid, &package)? {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "SyncManager", &format!("Not scheduling job {}:{}/{} -- package not allowed to start",
                    service.uid, package, service.class_name));
            return Ok(0);
        }
        if check_access && !self.sources.can_access_account(self.context()?, account, &package, service.uid)? {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
                "SyncManager", &format!("Access to Account {{name=***, type={}}} denied for package {package}", account.account_type));
            return Ok(3);
        }
        Ok(state)
    }
    fn is_syncable_with_user_policy(&self, account: Option<&Account>, authority: Option<&str>, user: i32)
        -> SyncResult<i32> {
        let state = self.storage().ok_or_else(|| missing("mSyncStorageEngine"))?
            .get_is_syncable(account, authority, user).map_err(storage_failure)?;
        // Storage is first, but even state==0 must not bypass the original UserManager query.
        let context = self.context()?;
        let users = context.user_manager().map_err(binder_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let info = users.get_user_info(user).map_err(binder_failure)?;
        if info.is_some() && authority.is_some() && self.sources.app_cloning_resource_enabled(context)?
            && self.sources.app_cloning_enabled(self.cloning.get().ok_or_else(|| missing("mAppCloningDeviceConfigHelper"))?)?
            && authority == Some("com.android.contacts") {
            // areContactWritesEnabledForUser performs its own same-Context UserManager get.
            let users = context.user_manager().map_err(binder_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let writes = match users.get_user_properties(user).and_then(|properties|
                properties.use_parents_contacts().map(|parents| !parents)) {
                Ok(writes) => writes,
                Err(error) if native_framework::native_binder_death::failure::parcel_catch_membership(&error)
                    == Some(native_framework::native_binder_death::failure::CatchMembership::IllegalArgument) => {
                    native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
                        "SyncManager", &format!("Trying to fetch user properties for non-existing/partial user UserHandle{{{user}}}"));
                    false
                },
                Err(error) => return Err(binder_failure(error)),
            };
            if !writes {
                let account = account.map_or_else(|| "null".to_owned(), |account|
                    format!("Account {{name={}, type={}}}", account.name, account.account_type));
                native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
                    "SyncManager", &format!("Account sync is disabled for account: {account} userId: {user} provider: com.android.contacts"));
                return Ok(0);
            }
        }
        let Some(info) = info else { return Ok(state); };
        if info.flags & 0x8 == 0 { return Ok(state); }
        let account = account.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let service = self.adapters().ok_or_else(|| missing("mSyncAdapters"))?
            .get_service_info(crate::sync_storage::paired_string_argument(authority, "SyncAdaptersCache.getServiceInfo")?,
                &account.account_type, user).map_err(|error| error.into_callback_failure())?;
        let Some(service) = service else { return Ok(0); };
        match self.sources.restricted_account_type(&service.package_name, user) {
            Ok(Some(Some(kind))) if kind == account.account_type => Ok(state),
            Ok(_) => Ok(0),
            Err(error) if error.remote => Ok(0),
            Err(error) => Err(error.original),
        }
    }
    /// SyncJobService's static sendMessage/readyToSync call point. Construction never reads
    /// this singleton, and a reconstructed manager does not strand a Service on an old one.
    pub(in crate::sync_storage) fn job_instance() -> SyncResult<Option<Arc<Self>>> {
        let _guard = CLASS_MONITOR.enter();
        let instance = INSTANCE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if instance.is_none() {
            native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                "SyncManager", "sInstance == null")
                .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
        }
        Ok(instance)
    }
    pub(in crate::sync_storage) fn post_start_sync_job(&self, operation: crate::sync_storage::PersistedSyncOperation) -> SyncResult<()> {
        self.execution.post_start_sync(operation)
    }
    pub(in crate::sync_storage) fn post_stop_sync_job(&self, operation: crate::sync_storage::PersistedSyncOperation,
        reschedule: bool, backoff: bool) -> SyncResult<()> {
        self.execution.post_stop_sync(operation, reschedule, backoff)
    }
    pub(in crate::sync_storage) fn sources(&self) -> &dyn SyncConstructorSources { self.sources.as_ref() }
    pub(in crate::sync_storage) fn constants(&self) -> SyncResult<&dyn SyncConstants> {
        self.constants.get().map(|value| value.as_ref()).ok_or_else(|| missing("mConstants"))
    }
    pub(in crate::sync_storage) fn package_internal(&self) -> SyncResult<&RetainedOwner> {
        self.package_internal.get().and_then(Option::as_ref).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::sync_storage) fn battery(&self) -> SyncResult<&Arc<crate::native_battery_stats_device_idle::BatteryStatsServiceClient>> {
        self.battery_stats.get().and_then(Option::as_ref).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::sync_storage) fn power(&self) -> SyncResult<&native_framework::native_activity_thread_runtime::NativeContextPowerManager> {
        self.power.get().and_then(Option::as_ref).ok_or_else(|| missing("mPowerManager"))
    }
    pub(in crate::sync_storage) fn notification(&self) -> SyncResult<&native_framework::native_activity_thread_runtime::NativeContextNotificationManager> {
        self.notification.get().and_then(Option::as_ref).ok_or_else(|| missing("mNotificationMgr"))
    }
    /// SyncManager.getSyncAdapterPackageAsUser after ContentService has captured
    /// callingUid and cleared Binder identity. Selection stays in mSyncAdapters.
    pub fn sync_adapter_package_as_user(&self, account_type: &str, authority: &str,
        calling_uid: u32, user: i32) -> SyncResult<Option<String>> {
        let service = self.adapters().ok_or_else(|| missing("mSyncAdapters"))?
            .get_service_info(authority, account_type, user)
            .map_err(|error| error.into_callback_failure())?;
        let Some(service) = service else { return Ok(None); };
        let package = service.adapter.package_name.as_deref().unwrap_or("");
        if package.is_empty()
            || self.sources().filter_adapter_package_access(self.package_internal()?, package, calling_uid, user)? {
            Ok(None)
        } else {
            Ok(Some(package.to_owned()))
        }
    }
    /// SyncManager.readyToSync's manager-owned terms; SyncJobService supplies its
    /// own isReady instance term at the caller.
    pub fn ready_for_sync_job(&self, user: i32) -> bool {
        self.provisioned.get().map_or(false, |value| value.is_provisioned())
            && self.is_user_unlocked(user)
    }
    /// Same original static field, including a constructor-failed first instance.
    pub fn instance() -> Option<Arc<Self>> {
        let _monitor = CLASS_MONITOR.enter();
        INSTANCE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    /// Exact SyncHandler, absent if construction failed before its assignment.
    pub fn handler(&self) -> Option<Handler> { self.handler.get().cloned() }
    /// Exact storage owner, never reconstructed from files by the caller.
    pub fn storage(&self) -> Option<Arc<SyncStorageOwner>> { self.storage.get().cloned() }
    /// Exact adapter cache, never a second Package selection cache.
    pub fn adapters(&self) -> Option<Arc<SyncAdaptersCache>> { self.adapters.get().cloned() }
    /// Exact original SyncLoopWakeLock, for the execution half's try/finally dispatch.
    pub fn wake_lock(&self) -> Option<Arc<native_framework::native_power_manager_client::PowerWakeLock>> {
        self.wake_lock.get().cloned()
    }
    pub(in crate::sync_storage) fn logger(&self) -> SyncResult<&Arc<dyn SyncLogger>> {
        self.logger.get().ok_or_else(|| missing("mLogger"))
    }
    pub(in crate::sync_storage) fn context(&self) -> SyncResult<&NativeApplicationContext> {
        self.context.get().ok_or_else(|| missing("mContext"))
    }
    pub(in crate::sync_storage) fn user_manager(&self)
        -> SyncResult<&native_framework::native_activity_thread_runtime::NativeContextUserManager> {
        self.users.get().ok_or_else(|| missing("mUserManager"))?
            .as_ref().ok_or_else(|| missing("mUserManager"))
    }
    /// ContentService's phase forwarding; only phase 550 starts the constants observer.
    pub fn on_boot_phase(&self, phase: i32) -> SyncResult<()> {
        if phase == 550 { self.constants.get().ok_or_else(|| missing("mConstants"))?.start()?; }
        Ok(())
    }
    fn post_user_log(&self, event: &str, user: i32) -> SyncResult<()> {
        let logger = self.logger()?.clone();
        let message = format!("{event}: user={user}");
        let handler = self.handler.get().ok_or_else(|| missing("mSyncHandler"))?;
        match HandlerExecutor::new(handler).execute_fallible(move || logger.log(message)) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    /// Original onStartUser logs on SyncHandler; it does not perform the user broadcast branch.
    pub fn on_start_user(&self, user: i32) -> SyncResult<()> { self.post_user_log("onStartUser", user) }
    /// Original lifecycle field update precedes posting its log.
    pub fn on_unlock_user(&self, user: i32) -> SyncResult<()> {
        self.unlocked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(user, true);
        self.post_user_log("onUnlockUser", user)
    }
    /// Original lifecycle false entry is retained rather than removed.
    pub fn on_stop_user(&self, user: i32) -> SyncResult<()> {
        self.unlocked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(user, false);
        self.post_user_log("onStopUser", user)
    }
    /// Original sparse-boolean lookup for readyToSync's execution consumer.
    pub fn is_user_unlocked(&self, user: i32) -> bool {
        *self.unlocked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&user).unwrap_or(&false)
    }
    /// Original provisioned field, false before its assignment.
    pub fn is_provisioned(&self) -> bool {
        self.provisioned.get().map_or(false, |state| state.is_provisioned())
    }
    /// Content's real local-sync consumer. No empty-account shortcut lives at this boundary.
    pub fn schedule_local_sync(&self, request: LocalSyncRequest) -> SyncResult<()> {
        self.execution.schedule_local_sync(self, request)
    }
    fn register(self: &Arc<Self>, constructor: &SyncManagerConstructor, kind: ReceiverKind,
        actions: &[&str], priority: i32, user_id: i32) -> SyncResult<()> {
        let mut filter = IntentFilter { priority, ..Default::default() };
        for action in actions { filter.add_action(*action); }
        let handler = constructor.context.main_thread_handler().map_err(binder_failure)?;
        let (receiver, _) = constructor.activity_thread.register_receiver_on_handler(
            Box::new(ManagerReceiver { manager: self.clone(), kind }), ReceiverRegistrationSpec {
                filter, package_name: constructor.context.package_name(), feature_id: None,
                receiver_id: None, required_permission: None, user_id, flags: 0,
            }, &handler).map_err(CallbackFailure::new)?;
        self.receivers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(receiver);
        Ok(())
    }
    fn allowlist_adapters(&self, sources: &dyn SyncConstructorSources) -> SyncResult<()> {
        if !self.storage.get().unwrap().should_grant_sync_adapters_account_access() { return Ok(()); }
        let users = self.users.get().and_then(Option::as_ref).ok_or_else(|| missing("mUserManager"))?
            .alive_user_ids().map_err(binder_failure)?;
        for user in users {
            for service in self.adapters.get().unwrap().get_all_services(user).map_err(|error| error.into_callback_failure())? {
                let accounts = self.accounts.get().and_then(Option::as_ref).ok_or_else(|| missing("mAccountManager"))?;
                for account in accounts.get_accounts_by_type_as_user(Some(&service.adapter.key.account_type),
                    user as u32).map_err(binder_failure)? {
                    if !sources.can_access_account(self.context.get().unwrap(), &account, &service.package_name, user)? {
                        accounts.update_app_permission(&account, crate::native_account_state::ACCOUNT_ACCESS_TOKEN_TYPE,
                            service.uid as u32, true).map_err(binder_failure)?;
                    }
                }
            }
        }
        Ok(())
    }
}

struct AdapterListener(Arc<SyncManager>);
impl SyncAdapterCacheListener for AdapterListener {
    fn on_service_changed(&self, adapter: SyncAdapterType, _user: i32, removed: bool) -> SyncResult<()> {
        if removed { return Ok(()); }
        self.0.execution.schedule_sync(&self.0, SyncRequest {
            account: None, user_id: -1, reason: -3, authority: Some(adapter.key.authority),
            extras: None, target_sync_state: -2, sync_exemption: 0,
            calling_uid: native_framework::native_process_uid::my_uid(), calling_pid: -1, calling_package: None,
        })
    }
}
struct PermissionListener(Arc<SyncManager>);
impl AppPermissionChangeListener for PermissionListener {
    fn on_app_permission_changed(&self, account: &Account, uid: u32) -> SyncResult<()> {
        if self.0.account_internal.get().and_then(Option::as_ref)
            .ok_or_else(|| missing("mAccountManagerInternal"))?
            .has_account_access(account, uid).map_err(CallbackFailure::new)? {
            self.0.execution.schedule_sync(&self.0, SyncRequest {
                account: Some(account.clone()), user_id: native_framework::native_user_handle::get_user_id(uid as i32),
                reason: -2, authority: None, extras: None, target_sync_state: 3, sync_exemption: 0,
                calling_uid: native_framework::native_process_uid::my_uid(), calling_pid: -2, calling_package: None,
            })?;
        }
        Ok(())
    }
}
#[derive(Clone, Copy)]
enum ReceiverKind { Connectivity, Shutdown, User, Time, Accounts }
struct ManagerReceiver { manager: Arc<SyncManager>, kind: ReceiverKind }
impl NativeBroadcastReceiver for ManagerReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _pending: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> {
        let manager = &self.manager;
        match self.kind {
            ReceiverKind::Connectivity => manager.execution.connectivity_changed(manager)?,
            ReceiverKind::Shutdown => {
                native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN, "SyncManager", "Writing sync state before shutdown...");
                manager.storage.get().ok_or_else(|| missing("mSyncStorageEngine"))?.write_all_state()
                    .map_err(storage_failure)?;
                manager.logger()?.log(manager.execution.job_stats()?)?;
                manager.logger()?.log("Shutting down.".into())?;
            }
            ReceiverKind::Time => {
                if delivery.intent.action.as_deref() == Some("android.intent.action.TIME_SET") {
                    manager.storage.get().ok_or_else(|| missing("mSyncStorageEngine"))?.set_clock_valid();
                }
            }
            ReceiverKind::User => {
                // Intent's shared typed-extra decoder produced this original int projection.
                let user = delivery.intent.extra_user_handle.unwrap_or(-10000);
                let selected = delivery.intent.action.as_deref() == Some("android.intent.action.USER_UNLOCKED");
                if selected { sync_window_diag("receiver.enter", Some(Arc::as_ptr(manager) as usize), None,
                    format_args!("action=USER_UNLOCKED user={user} user_extra_valid={}", user != -10000), None); }
                if user != -10000 {
                    if let Some(action @ ("android.intent.action.USER_REMOVED"
                        | "android.intent.action.USER_UNLOCKED" | "android.intent.action.USER_STOPPED"))
                        = delivery.intent.action.as_deref() {
                        let result = manager.execution.user_broadcast(manager, action, user);
                        if selected { sync_window_diag("receiver.return", Some(Arc::as_ptr(manager) as usize), None,
                            format_args!("action=USER_UNLOCKED user={user} skipped=false"), result.as_ref().err()); }
                        result?;
                    }
                } else if selected {
                    sync_window_diag("receiver.return", Some(Arc::as_ptr(manager) as usize), None,
                        format_args!("action=USER_UNLOCKED user={user} skipped=true reason=missing_user_extra"), None);
                }
            }
            ReceiverKind::Accounts => {
                sync_window_diag("receiver.enter", Some(Arc::as_ptr(manager) as usize), None,
                    format_args!("action=LOGIN_ACCOUNTS_CHANGED user={}", delivery.sending_user_id), None);
                let result = manager.execution.accounts_updated(manager, delivery.sending_user_id);
                sync_window_diag("receiver.return", Some(Arc::as_ptr(manager) as usize), None,
                    format_args!("action=LOGIN_ACCOUNTS_CHANGED user={}", delivery.sending_user_id), result.as_ref().err());
                result?;
            },
        }
        Ok(())
    }
}
