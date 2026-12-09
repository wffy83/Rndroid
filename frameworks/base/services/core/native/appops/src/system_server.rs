// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Sole production composition path for the API-34 AppOps owner in system_server.
//!
//! Construction attaches AppOps to the ActivityManager main Handler, the process-shared
//! `android.bg` Handler and shared AsyncTask executor. FgThread is queried at systemReady.
//! Construction creates no execution context; publish is a separate AMS.start operation.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(target_os = "android")]
use native_framework::framework_permission_aidl;
use native_utf16::EncodeUtf16 as _;
use super::{
    legacy_bridge, AidlTarget, AppOpsCheckOpsDelegate, NativeAppOpsManagementDependencies,
    NativeAppOpsManagementEnvironment, NativeAppOpsPackageBootInventory,
    NativeActivityManagerAppOpsSource, NativeAppOpsPolicyDependencies,
    NativeAppOpsProductionEnvironment, NativeAppOpsRuntimeSamplingEnvironment,
    NativeAppOpsService, NativeAppOpsServiceInner,
};
use super::app_ops_policy::{AppOpsPolicyConstructionError, NativeAppOpsPolicy};
use super::sampling_history::AppOpsHistoricalRarelyUsedPackagesInitializer;
use binder::binder_impl::Binder as RawBinder;
use binder::{ExceptionCode, Interface, SpIBinder, Strong};
use native_framework::native_handler_runtime::CallbackFailure as CheckerFailure;
use native_appops_permission_controller_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsPermissionController::INativeAppOpsPermissionController;
use super::controller_service::NativeAppOpsPermissionControllerService;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOps::INativeAppOps;
use crate::native_appops_runtime::{
    AppOpsActivityManagerQueue, AppOpsActivityManagerQueueHandle, AppOpsAsyncNotedOps,
    AppOpsAudioRestrictions, AppOpsBackgroundThreadQueue, AppOpsBackgroundThreadQueueHandle,
    AppOpsBinderAuthority, AppOpsBinderCaller, AppOpsBinderError, AppOpsBinderTarget, AppOpsHistoricalQueryDispatcher,
    AppOpsHistoricalRegistryAuthority,
    AppOpsHistoricalRegistryConfig, AppOpsHistoricalRegistryDiagnostic, AppOpsModeAuthority,
    AppOpsModeOwner, AppOpsModeWatcherCallback, AppOpsModeWatcherCallbackFailure,
    AppOpsModeWatchers, AppOpsOperationClock,
    AppOpsOperationOwner,
    AppOpsOperationWatchers, AppOpsRestrictionAuthority, AppOpsRuntimeMessageCollector,
    AppOpsRuntimeSampling, AppOpsUidStateDiagnostic, AppOpsUidStateSettleTimes,
    AppOpsUidStateTracker, RoleServiceAppOpsSource, SystemAppOpsOperationClock,
    HISTORICAL_MODE_DISABLED, HISTORICAL_MODE_ENABLED_ACTIVE, HISTORICAL_MODE_ENABLED_PASSIVE,
};
use crate::native_appops_state::{
    AppOpCatalog, AppOpsDiscreteHistoryConfig, AppOpsFiles, AppOpsRecentAccessFiles,
};
use crate::native_activity_manager_service::package_removal::ActivityManagerAppOpsUidLifecycle;
use crate::native_activity_manager_service::boot_finalization::ActivityManagerAppOpsSystemReadyEndpoint;
use crate::native_activity_manager_service::owner::ActivityManagerAppOpsPolicyInstall;
use crate::native_activity_manager_runtime::process::ProcessUidAppOpsEffects;
use native_framework::native_async_task_executor::AsyncTaskExecutor;
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use crate::native_permission_manager::checker_service::{
    PermissionCheckerAppOpRequest, PermissionCheckerAppOps, PermissionCheckerFinishRequest,
};
use crate::native_permission_manager::owner::{
    PermissionAutoRevokeAppOps, OP_AUTO_REVOKE_PERMISSIONS_IF_UNUSED,
};
use crate::native_permission_manager::permission_policy::PermissionPolicyAppOpsObserver;
use crate::native_permission_manager::system_server::PermissionLegacyAppOps;
use crate::native_package_installer::PackageInstallerAppOpsEnvironmentSource;
use crate::native_package_service::PackageSnapshotAuthority;
use crate::native_user_client::UserAppOpsEffects;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

const MODE_ALLOWED: i32 = 0;
const MODE_ERRORED: i32 = 2;
const SYSTEM_UID: u32 = 1_000;
const OP_CAMERA: i32 = 26;
const OP_GET_ACCOUNTS: i32 = 62;
const OP_RUN_ANY_IN_BACKGROUND: i32 = 70;
const OP_SCHEDULE_EXACT_ALARM: i32 = 107;
const OP_WRITE_SETTINGS: i32 = 23;
const OP_INTERACT_ACROSS_PROFILES: i32 = 93;
const OP_NONE: i32 = -1;
const MAX_DISCRETE_HISTORY_CUTOFF_MILLIS: i64 = 30 * 24 * 60 * 60 * 1_000;

/// Opaque RAII registration returned by AppOps' Settings adapter.
/// Dropping the object must unregister exactly that ContentObserver/DeviceConfig listener.
pub trait AppOpsLiveSettingsRegistration: Send {}

/// Value callback for one Settings.Global observer. Integration performs the authority read on
/// the supplied executor and delivers either the nullable UTF-8 value or the visible read error.
pub trait AppOpsGlobalSettingListener: Send + Sync {
    /// Applies the current nullable Global value, or records its authority/conversion failure.
    fn on_setting_changed(&self, value: Result<Option<String>, String>);
}

impl<F> AppOpsGlobalSettingListener for F
where
    F: Fn(Result<Option<String>, String>) + Send + Sync,
{
    fn on_setting_changed(&self, value: Result<Option<String>, String>) {
        self(value)
    }
}

/// Raw key-presence projection of DeviceConfig privacy `Properties`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AppOpsDiscreteHistoryProperties {
    /// Raw cutoff value when the changed `Properties` contains its key; absent otherwise.
    pub cutoff_millis: Option<String>,
    /// Raw quantization value when the changed `Properties` contains its key; absent otherwise.
    pub quantization_millis: Option<String>,
    /// Raw signed operation-flags value when its key is present; absent otherwise.
    pub op_flags: Option<String>,
    /// Raw comma-separated operation list when its key is present; absent otherwise.
    pub ops_cslist: Option<String>,
}

/// Value callback for DeviceConfig privacy changes, dispatched by Integration on the supplied
/// process-shared AsyncTask executor.
pub trait AppOpsDiscreteHistoryListener: Send + Sync {
    /// Applies one changed privacy `Properties` key set, or records its authority read failure.
    fn on_properties_changed(&self, value: Result<AppOpsDiscreteHistoryProperties, String>);
}

impl<F> AppOpsDiscreteHistoryListener for F
where
    F: Fn(Result<AppOpsDiscreteHistoryProperties, String>) + Send + Sync,
{
    fn on_properties_changed(&self, value: Result<AppOpsDiscreteHistoryProperties, String>) {
        self(value)
    }
}

/// Successful observer registration followed by its independently fallible initial read.
pub struct AppOpsLiveSettingsRead<T> {
    /// Already installed registration; retained even when the initial read failed.
    pub registration: Box<dyn AppOpsLiveSettingsRegistration>,
    /// Initial query result, without rolling back the preceding registration.
    pub initial: Result<T, String>,
}

/// Narrow live Settings authority needed only during AppOps `systemReady`.
///
/// AppOps borrows this adapter for registration and initial reads; it retains only the opaque
/// registrations, never the external SettingsProvider/DeviceConfig authority. Each method is one
/// same-authority register-before-read operation. Once registered, the reference is returned
/// even if the initial read fails; only registration failure uses the outer error.
pub trait AppOpsLiveSettingsSource: Send + Sync {
    /// Registers before reading from the same Global Settings authority operation.
    fn observe_app_ops_constants_then_read(
        &self,
        executor: HandlerExecutor,
        listener: Arc<dyn AppOpsGlobalSettingListener>,
    ) -> Result<AppOpsLiveSettingsRead<Option<String>>, String>;

    /// Registers before reading from the same Global Settings authority operation.
    fn observe_appop_history_parameters_then_read(
        &self,
        executor: HandlerExecutor,
        listener: Arc<dyn AppOpsGlobalSettingListener>,
    ) -> Result<AppOpsLiveSettingsRead<Option<String>>, String>;

    /// Registers before `getProperties` on the same privacy DeviceConfig authority operation.
    fn observe_discrete_history_then_read(
        &self,
        executor: Arc<AsyncTaskExecutor>,
        listener: Arc<dyn AppOpsDiscreteHistoryListener>,
    ) -> Result<AppOpsLiveSettingsRead<AppOpsDiscreteHistoryProperties>, String>;
}

#[derive(Default)]
struct AppOpsLiveSettingsRegistrations {
    _app_ops_constants: Option<Box<dyn AppOpsLiveSettingsRegistration>>,
    _appop_history_parameters: Option<Box<dyn AppOpsLiveSettingsRegistration>>,
    _discrete_history: Option<Box<dyn AppOpsLiveSettingsRegistration>>,
}

/// AppOps' one-way system_server lifecycle gate.
///
/// This is intentionally local to the AppOps composition, rather than a host-wide phase
/// framework. Management attachment is tracked independently of AppOps systemReady; the boot
/// UID inventory is initialized by that original entry rather than by a host precondition.
#[derive(Default)]
struct AppOpsSystemServerLifecycle {
    published: bool,
    management_dependencies_attached: bool,
    system_ready_completed: bool,
    check_ops_policy_attachment: AppOpsPolicyAttachmentState,
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum AppOpsPolicyAttachmentState {
    #[default]
    NotAttached,
    Attaching,
    Attached,
}

fn lock_lifecycle(
    lifecycle: &Arc<Mutex<AppOpsSystemServerLifecycle>>,
) -> Result<MutexGuard<'_, AppOpsSystemServerLifecycle>, String> {
    lifecycle
        .lock()
        .map_err(|_| "AppOps system_server lifecycle gate is poisoned".to_owned())
}

fn lock_permission_policy_watcher(
    state: &Mutex<PermissionPolicyCanonicalWatcherState>,
) -> MutexGuard<'_, PermissionPolicyCanonicalWatcherState> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn lock_account_mode_watcher(
    state: &Mutex<AccountModeWatcherState>,
) -> MutexGuard<'_, AccountModeWatcherState> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn lock_app_state_tracker_mode_watcher(
    state: &Mutex<AppStateTrackerModeWatcherState>,
) -> MutexGuard<'_, AppStateTrackerModeWatcherState> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn apply_app_ops_constants(tracker: &AppOpsUidStateTracker, value: Option<String>) {
    let value = value.unwrap_or_default();
    let values = match parse_comma_key_value_list(&value) {
        Ok(values) => values,
        Err(()) => {
            tracker.record_bad_settings(value);
            BTreeMap::new()
        }
    };
    tracker.set_settle_times(AppOpsUidStateSettleTimes {
        top_millis: duration_setting(&values, "top_state_settle_time", 5_000),
        foreground_service_millis: duration_setting(&values, "fg_service_state_settle_time", 5_000),
        background_millis: duration_setting(&values, "bg_state_settle_time", 1_000),
    });
}

fn parse_comma_key_value_list(value: &str) -> Result<BTreeMap<String, String>, ()> {
    let mut values = BTreeMap::new();
    if value.is_empty() {
        return Ok(values);
    }
    for pair in value.split_terminator(',') {
        let Some(separator) = pair.find('=') else {
            return Err(());
        };
        values.insert(
            pair[..separator].trim().to_owned(),
            pair[separator + 1..].trim().to_owned(),
        );
    }
    Ok(values)
}

fn duration_setting(values: &BTreeMap<String, String>, key: &str, default: i64) -> i64 {
    values
        .get(key)
        .and_then(|value| parse_duration_millis(value))
        .unwrap_or(default)
}

// `KeyValueListParser.getDurationMillis`: decimal Java long or case-insensitive ISO-8601
// `java.time.Duration` beginning with P. Nanoseconds are truncated toward zero to milliseconds.
fn parse_duration_millis(value: &str) -> Option<i64> {
    if !value.starts_with('P') && !value.starts_with('p') {
        return value.parse().ok();
    }
    let value = value.to_ascii_uppercase();
    let body = value.strip_prefix('P')?;
    let (date, time) = match body.split_once('T') {
        Some((date, time)) => (date, Some(time)),
        None => (body, None),
    };
    let mut total = 0i64;
    let mut any = false;
    if !date.is_empty() {
        let days = date.strip_suffix('D')?.parse::<i64>().ok()?;
        total = total.checked_add(days.checked_mul(86_400_000)?)?;
        any = true;
    }
    if let Some(mut time) = time {
        if let Some(end) = time.find('H') {
            let hours = time[..end].parse::<i64>().ok()?;
            total = total.checked_add(hours.checked_mul(3_600_000)?)?;
            time = &time[end + 1..];
            any = true;
        }
        if let Some(end) = time.find('M') {
            let minutes = time[..end].parse::<i64>().ok()?;
            total = total.checked_add(minutes.checked_mul(60_000)?)?;
            time = &time[end + 1..];
            any = true;
        }
        if let Some(seconds) = time.strip_suffix('S') {
            total = total.checked_add(parse_duration_seconds_millis(seconds)?)?;
            time = "";
            any = true;
        }
        if !time.is_empty() {
            return None;
        }
    }
    any.then_some(total)
}

fn parse_duration_seconds_millis(value: &str) -> Option<i64> {
    let fraction_separator = value.find('.').or_else(|| value.find(','));
    let (whole, fraction) = fraction_separator
        .map(|index| (&value[..index], Some(&value[index + 1..])))
        .unwrap_or((value, None));
    let seconds = whole.parse::<i64>().ok()?;
    let mut millis = seconds.checked_mul(1_000)?;
    if let Some(fraction) = fraction {
        if fraction.len() > 9 || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let first_three = &fraction[..fraction.len().min(3)];
        let mut fractional_millis = if first_three.is_empty() {
            0
        } else {
            first_three.parse::<i64>().ok()?
        };
        for _ in first_three.len()..3 {
            fractional_millis *= 10;
        }
        if whole.starts_with('-') {
            fractional_millis = -fractional_millis;
        }
        millis = millis.checked_add(fractional_millis)?;
    }
    Some(millis)
}

fn apply_history_parameters(
    historical: &AppOpsHistoricalRegistryAuthority,
    setting: Option<String>,
) {
    let Some(setting) = setting else {
        return;
    };
    let mut mode = None;
    let mut base_interval = None;
    let mut interval_multiplier = None;
    for parameter in setting.split_terminator(',') {
        let parts = parameter.split_terminator('=').collect::<Vec<_>>();
        if parts.len() != 2 {
            continue;
        }
        let key = parts[0].trim();
        let value = parts[1].trim();
        match key {
            "mode" => mode = Some(value),
            "baseIntervalMillis" => base_interval = Some(value),
            "intervalMultiplier" => interval_multiplier = Some(value),
            _ => historical.record_unknown_history_parameter(parameter),
        }
    }
    let parsed = mode.zip(base_interval).zip(interval_multiplier).and_then(
        |((mode, base_interval), interval_multiplier)| {
            let mode = match mode {
                "HISTORICAL_MODE_ENABLED_ACTIVE" => HISTORICAL_MODE_ENABLED_ACTIVE,
                "HISTORICAL_MODE_ENABLED_PASSIVE" => HISTORICAL_MODE_ENABLED_PASSIVE,
                _ => HISTORICAL_MODE_DISABLED,
            };
            Some((
                mode,
                base_interval.parse::<i64>().ok()?,
                i64::from(interval_multiplier.parse::<i32>().ok()?),
            ))
        },
    );
    if let Some((mode, base_interval, interval_multiplier)) = parsed {
        historical.set_history_parameters(mode, base_interval, interval_multiplier);
    } else {
        historical.record_bad_history_parameters(setting);
    }
}

fn apply_discrete_history_properties(
    historical: &AppOpsHistoricalRegistryAuthority,
    properties: AppOpsDiscreteHistoryProperties,
    debuggable: bool,
) {
    let defaults = AppOpsDiscreteHistoryConfig::default();
    let mut cutoff = parse_discrete_i64(
        historical,
        "discrete_history_cutoff_millis",
        properties.cutoff_millis.as_deref(),
        defaults.cutoff_millis,
    );
    let mut quantization = parse_discrete_i64(
        historical,
        "discrete_history_quantization_millis",
        properties.quantization_millis.as_deref(),
        defaults.quantization_millis,
    );
    if !debuggable && !historical.discrete_debug_mode() {
        cutoff = cutoff.min(MAX_DISCRETE_HISTORY_CUTOFF_MILLIS);
        quantization = quantization.max(defaults.quantization_millis);
    }
    let flags = match properties.op_flags.as_deref() {
        None => defaults.flags,
        Some(value) => match value.parse::<i32>() {
            Ok(value) => value as u32,
            Err(_) => {
                historical.record_live_configuration_failure(format!(
                    "invalid discrete_history_op_flags={value}"
                ));
                defaults.flags
            }
        },
    };
    let op_codes = match properties.ops_cslist {
        None => defaults.op_codes,
        Some(value) => match parse_discrete_ops(&value) {
            Some(op_codes) => op_codes,
            None => {
                historical.record_bad_discrete_ops_list(value);
                AppOpsDiscreteHistoryConfig::default().op_codes
            }
        },
    };
    historical.set_discrete_history_config(AppOpsDiscreteHistoryConfig {
        cutoff_millis: cutoff,
        quantization_millis: quantization,
        op_codes,
        flags,
    });
}

fn parse_discrete_i64(
    historical: &AppOpsHistoricalRegistryAuthority,
    key: &str,
    value: Option<&str>,
    default: i64,
) -> i64 {
    let Some(value) = value else {
        return default;
    };
    match value.parse() {
        Ok(value) => value,
        Err(_) => {
            historical.record_live_configuration_failure(format!("invalid {key}={value}"));
            default
        }
    }
}

fn parse_discrete_ops(value: &str) -> Option<BTreeSet<u32>> {
    if value.is_empty() {
        return Some(BTreeSet::new());
    }
    value
        .split(',')
        .map(|value| value.parse::<i32>().ok().map(|op| op as u32))
        .collect()
}

/// Exact external owners and shared execution contexts required to construct AppOps.
///
/// Every pre-`systemReady` construction dependency is mandatory. Late AMS/Package/Permission/
/// DevicePolicy management projections and the independently nullable Storage observer are
/// attached through [`NativeAppOpsManagementAdapter`] because their AOSP owners do not all exist
/// when AMS constructs AppOps. `AppOpsPolicy` is deliberately absent here: API 34 installs it
/// only after ActivityManager's ready callback through [`NativeAppOpsPolicyAttachment`].
pub struct NativeAppOpsSystemServerDependencies {
    /// Root corresponding to Android's `/data`; AppOps appends its API-34 relative paths.
    pub data_root: PathBuf,
    /// Default captured at the original AppOpsManager initialization point. Zygote-preloaded
    /// system_server inherits MODE_DEFAULT; do not recompute it against later Package state.
    pub system_alert_window_default: i32,
    /// ActivityManagerService's already-created foreground-priority MainHandler.
    pub activity_manager_handler: Handler,
    /// The already-created process-shared `android.bg` Handler.
    pub background_handler: Handler,
    /// Original FgThread.getHandler query, evaluated by HistoricalRegistry.systemReady
    /// when constructing its ContentObserver, not during AppOps construction.
    pub foreground_handler: fn() -> std::io::Result<Handler>,
    /// The already-created process-shared `AsyncTask.THREAD_POOL_EXECUTOR` equivalent.
    pub async_task_executor: Arc<AsyncTaskExecutor>,
    /// Product's immutable `Build.IS_DEBUGGABLE` value used by DiscreteRegistry clamping.
    pub debuggable: bool,
    /// Concrete Package/AMS/User/Permission production projections assembled from existing
    /// owners. It contains no copied external state and no test fallback.
    pub production_environment: NativeAppOpsProductionEnvironment,
}

/// Unpublished Binder objects produced by the one AppOps authority.
pub struct NativeAppOpsUnpublishedBinders {
    /// Register only this legacy facade as [`super::APP_OPS_SERVICE_NAME`].
    ///
    /// The native coarse interface is already retained as this Binder's extension by
    /// `legacy_bridge::create_publication_binder`; it is intentionally not exposed as a second
    /// publishable Binder.
    pub appops: SpIBinder,
}

/// Complete unpublished AppOps service set and its process-local owner adapters.
///
/// The host's required API-34 sequence is: compose; register `binders.appops` as the sole
/// `appops` service and retain the direct `internal`/`local` projections at the same publication
/// edge via [`Self::publication`]; let User call `user.ensure_ready`;
/// synchronously call `owner.system_ready` (checking-service upgrade, then UID inventory);
/// attach management projections for their actual consumers independently; then attach
/// `check_ops_policy`. Package observer callbacks are rejected until that synchronous
/// AppOps-ready edge completes. On AMS shutdown, call `owner.shutdown` directly before process
/// teardown.
pub struct NativeAppOpsSystemServerComposition {
    // Retain the same mode authority for the later PermissionController capability handoff.
    // Its private Binder and Package identity are not prerequisites of AppOpsService's ctor.
    permission_controller_modes: Option<AppOpsModeOwner>,
    /// Retain for the synchronous AMS `systemReady` and `shutdown` entry points.
    owner: Option<NativeAppOpsOwner>,
    /// Thread-affine adapters retained by the system_server composition that owns both Loopers.
    /// AMS receives only their cloneable Handler-backed handles through `owner`.
    _queue_attachments: NativeAppOpsQueueAttachments,
    /// Binder publication remains a system_server phase action.
    pub binders: NativeAppOpsUnpublishedBinders,
    /// Exact-once API-34 AppOpsPolicy attachment after ActivityManager's `systemReady` callback.
    pub check_ops_policy: NativeAppOpsPolicyAttachment,
    /// Narrow AMS hooks and local consumers.
    pub activity_manager: NativeAppOpsActivityManagerAdapter,
    /// Process-local AppOpsManagerInternal restriction consumer surface.
    pub internal: NativeAppOpsInternalAdapter,
    /// AppOps-owned public/local/internal projection consumed by PermissionPolicy.
    pub permission_policy: NativeAppOpsPermissionPolicyProjection,
    /// Existing ModeWatchers/checkOperation path consumed by AccountManagerService.
    pub account: NativeAppOpsAccountProjection,
    /// Existing `OP_RUN_ANY_IN_BACKGROUND` path consumed by AppStateTracker.
    pub app_state_tracker: NativeAppOpsAppStateTrackerProjection,
    /// AlarmManager's phase-500 exact-alarm AppOps watcher and live mode/default queries.
    pub alarm: NativeAppOpsAlarmProjection,
    /// API-34 `AppOpsManagerLocal` foreground-state projection published with the Binder.
    pub local: NativeAppOpsLocalAdapter,
    /// Late attachment for management projections and the optional Storage observer.
    pub management: NativeAppOpsManagementAdapter,
    /// Narrow Package lifecycle hooks.
    pub package: NativeAppOpsPackageAdapter,
    /// Narrow User restriction/removal effects.
    pub user: NativeAppOpsUserAdapter,
    /// Narrow PermissionChecker and auto-revoke effects.
    pub permission: Arc<NativeAppOpsPermissionAdapter>,
    /// Narrow RoleService caller-package ownership check.
    pub role: Arc<RoleServiceAppOpsSource>,
    /// Live AppOps projection consumed by CrossProfileApps through an Integration-owned thin
    /// adapter. It retains no package or mode state.
    pub cross_profile_apps: Arc<NativeCrossProfileAppsAppOpsSource>,
    /// Live AppOps caller-package ownership projection consumed by PackageInstaller.
    pub package_installer: Arc<NativePackageInstallerAppOpsSource>,
    /// Live `OP_CAMERA isOperationActive` projection consumed by Storage allocation policy.
    pub storage_allocate: NativeStorageAllocateAppOpsSource,
    /// Live synchronous `OP_GET_USAGE_STATS` note consumed by StorageStats cache-byte queries.
    pub storage_stats: NativeStorageStatsAppOpsSource,
    /// Live raw AppOps projection consumed by the SettingsProvider V2 host table.
    pub settings_provider: NativeAppOpsSettingsProviderProjection,
}

impl NativeAppOpsSystemServerComposition {
    /// Creates the private facade only when assembling the real PermissionController bind
    /// capability. Package resolves its identity here, not during AMS/AppOps construction.
    /// This does not publish another service or create another mode authority.
    pub fn take_permission_controller_binder(
        &mut self,
        packages: PackageSnapshotAuthority,
    ) -> Result<Strong<dyn INativeAppOpsPermissionController>, String> {
        let modes = self.permission_controller_modes.as_ref().ok_or_else(|| {
            "AppOps PermissionController Binder was already handed off".to_owned()
        })?;
        let app_id = packages.permission_controller_app_id()?;
        let service = NativeAppOpsPermissionControllerService::new(
            modes.clone(),
            Arc::new(packages),
            self.management.environment.clone(),
            app_id,
        )?;
        let binder = service.into_binder();
        self.permission_controller_modes = None;
        Ok(binder)
    }

    /// Records successful publication of the one legacy `appops` Binder and both direct AppOps
    /// manager projections.
    ///
    /// Retains the original publication receiver for AMS.start, without publishing early.
    pub fn publication(&self) -> NativeAppOpsPublication {
        NativeAppOpsPublication { binder: self.binders.appops.clone(),
            internal: self.internal.clone(), local: self.local.clone() }
    }

    /// Moves the one AppOps lifecycle owner behind AMS's exact process-local ready edge.
    pub fn take_activity_manager_system_ready_endpoint(
        &mut self,
        settings: Arc<dyn AppOpsLiveSettingsSource>,
        register_package_receiver: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
        register_suspend_receiver: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
    ) -> Result<Arc<dyn ActivityManagerAppOpsSystemReadyEndpoint>, String> {
        let owner = self
            .owner
            .take()
            .ok_or_else(|| "AppOps lifecycle owner was handed off more than once".to_owned())?;
        Ok(Arc::new(NativeAppOpsActivityManagerSystemReadyEndpoint {
            owner: Mutex::new(owner),
            settings,
            register_package_receiver,
            register_suspend_receiver,
        }))
    }
}

struct NativeAppOpsActivityManagerSystemReadyEndpoint {
    owner: Mutex<NativeAppOpsOwner>,
    settings: Arc<dyn AppOpsLiveSettingsSource>,
    register_package_receiver: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
    register_suspend_receiver: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
}

impl ActivityManagerAppOpsSystemReadyEndpoint for NativeAppOpsActivityManagerSystemReadyEndpoint {
    fn system_ready(&self) -> Result<(), String> {
        self.owner
            .lock()
            .map_err(|_| "AppOps lifecycle owner lock is poisoned".to_owned())?
            .system_ready(&*self.settings, &*self.register_package_receiver, &*self.register_suspend_receiver)
    }
}

struct NativeAppOpsQueueAttachments {
    _activity_manager: AppOpsActivityManagerQueue,
    _background: AppOpsBackgroundThreadQueue,
}

/// Retained AppOps lifecycle owner. It owns neither injected Looper nor executor; its queue
/// handles address the two adapters retained by `NativeAppOpsSystemServerComposition`.
pub struct NativeAppOpsOwner {
    service: NativeAppOpsService,
    // API 34 assigns this nullable reference at the end of systemReady; no later read in
    // AppOpsService. Keep its lifetime without inventing another AMI query or readiness gate.
    _activity_manager_internal: Option<ActivityManagerInternal>,
    runtime_sampling_environment: Arc<NativeAppOpsRuntimeSamplingEnvironment>,
    activity_manager_queue: AppOpsActivityManagerQueueHandle,
    background_queue: AppOpsBackgroundThreadQueueHandle,
    lifecycle: Arc<Mutex<AppOpsSystemServerLifecycle>>,
    boot_inventory: NativeAppOpsPackageBootInventory,
    uid_state_tracker: Arc<AppOpsUidStateTracker>,
    historical_registry: Arc<AppOpsHistoricalRegistryAuthority>,
    activity_manager_settings_executor: HandlerExecutor,
    foreground_handler: fn() -> std::io::Result<Handler>,
    async_task_executor: Arc<AsyncTaskExecutor>,
    debuggable: bool,
    live_settings_registrations: Option<AppOpsLiveSettingsRegistrations>,
    system_ready: bool,
    shutdown: Arc<AtomicBool>,
}

impl NativeAppOpsOwner {
    /// The only production AppOps composition API.
    ///
    /// The returned `appops` Binder is complete but unpublished, matching construction inside
    /// ActivityManagerService. The host publishes it during AMS.start, calls
    /// [`Self::system_ready`] synchronously at the AMS ready phase, then attaches
    /// [`NativeAppOpsPolicyAttachment`] from the same post-ready callback, and calls
    /// [`Self::shutdown`] synchronously from AMS' shutdown entry before process teardown.
    pub fn compose_for_system_server(
        dependencies: NativeAppOpsSystemServerDependencies,
    ) -> Result<NativeAppOpsSystemServerComposition, String> {
        let NativeAppOpsSystemServerDependencies {
            data_root,
            system_alert_window_default,
            activity_manager_handler,
            background_handler,
            foreground_handler,
            async_task_executor,
            debuggable,
            production_environment,
        } = dependencies;
        let catalog = AppOpCatalog::api34(system_alert_window_default)?;
        let permission_environment = production_environment.permission_environment();
        let management_environment =
            Arc::new(NativeAppOpsManagementEnvironment::new(catalog.clone()));
        let runtime_sampling_environment = Arc::new(NativeAppOpsRuntimeSamplingEnvironment::new(
            catalog.clone(),
            production_environment.users_context(),
            permission_environment,
        ));

        // API 34 reads recent accesses first so legacy appops.xml access data is still available
        // for migration, then loads the independent mode authority from that same legacy path.
        let recent_access_files = AppOpsRecentAccessFiles::for_data_root(&data_root);
        let recent_access_load = recent_access_files.load()
            .map_err(|error| format!("AppOps recent-access open/policy failure: {error}"))?;
        let mode_files = AppOpsFiles::for_data_root(&data_root);
        let mode_state = mode_files
            .read(&catalog)
            .map_err(|error| format!("AppOps mode-state load failed: {error}"))?;
        let mode_authority = AppOpsModeAuthority::new(mode_state, mode_files, catalog.clone());
        let mode_write_submitter =
            mode_authority.async_task_write_submitter(async_task_executor.clone());
        let activity_manager_settings_executor = HandlerExecutor::new(&activity_manager_handler);
        let activity_manager_queue = AppOpsActivityManagerQueue::attach_handler(
            activity_manager_handler,
            mode_write_submitter,
        );
        let activity_manager_handle = activity_manager_queue.handle();
        let activity_manager_shutdown_handle = activity_manager_handle.clone();
        let background_queue = AppOpsBackgroundThreadQueue::attach_handler(background_handler);
        let background_handle = background_queue.handle();

        let mode_watchers = AppOpsModeWatchers::attach(
            activity_manager_handle.clone(),
            catalog.clone(),
            production_environment.mode_watcher_environment(),
        )
        .map_err(|error| format!("AppOps mode-watcher composition failed: {error}"))?;
        let operation_watchers = AppOpsOperationWatchers::attach(
            activity_manager_handle.clone(),
            catalog.clone(),
            production_environment.operation_watcher_environment(),
        )
        .map_err(|error| format!("AppOps operation-watcher composition failed: {error}"))?;
        let uid_state_tracker = AppOpsUidStateTracker::attach(
            activity_manager_handle.clone(),
            production_environment.uid_state_environment(),
            AppOpsUidStateSettleTimes::default(),
        )
        .map_err(|error| format!("AppOps UID-state composition failed: {error}"))?;
        let restrictions = Arc::new(AppOpsRestrictionAuthority::new_with_mode_watchers(
            catalog,
            mode_watchers.clone(),
        ));
        let mode_owner = AppOpsModeOwner::new_with_mode_watchers(
            mode_authority,
            activity_manager_handle.clone(),
            mode_watchers.clone(),
        );

        let clock: Arc<dyn AppOpsOperationClock> = Arc::new(SystemAppOpsOperationClock::new());
        let historical_registry = AppOpsHistoricalRegistryAuthority::attach(
            &data_root,
            background_queue.handle(),
            clock.clone(),
            AppOpsHistoricalRegistryConfig::default(),
        )
        .map_err(|error| format!("AppOps HistoricalRegistry composition failed: {error}"))?;
        let historical_queries = AppOpsHistoricalQueryDispatcher::attach(
            historical_registry.clone(),
            activity_manager_handle.clone(),
        )
        .map_err(|error| format!("AppOps historical-query composition failed: {error}"))?;
        let rarely_used_initializer = Arc::new(AppOpsHistoricalRarelyUsedPackagesInitializer::new(
            production_environment.system_services(),
            async_task_executor.clone(),
        ));
        let runtime_sampling = AppOpsRuntimeSampling::attach(
            &mode_owner,
            activity_manager_handle.clone(),
            runtime_sampling_environment.clone(),
            rarely_used_initializer,
        )
        .map_err(|error| format!("AppOps runtime-sampling composition failed: {error}"))?;
        let runtime_messages: Arc<dyn AppOpsRuntimeMessageCollector> = runtime_sampling.clone();
        let async_noted = Arc::new(AppOpsAsyncNotedOps::new(runtime_messages));
        let operation_owner = AppOpsOperationOwner::attach_with_preloaded_recent_accesses(
            activity_manager_handle,
            mode_owner.clone(),
            restrictions.clone(),
            uid_state_tracker.clone(),
            operation_watchers,
            async_noted,
            clock,
            recent_access_files,
            recent_access_load,
        )
        .map_err(|error| format!("AppOps operation-owner composition failed: {error}"))?;
        operation_owner
            .bind_async_task_recent_access_writer(async_task_executor.clone())
            .map_err(|error| format!("AppOps recent-access writer composition failed: {error}"))?;
        let audio_restrictions = Arc::new(AppOpsAudioRestrictions::new(mode_watchers));
        let authority = Arc::new(
            AppOpsBinderAuthority::new(
                mode_owner.clone(),
                operation_owner,
                restrictions,
                uid_state_tracker.clone(),
                audio_restrictions,
                production_environment.binder_environment(),
            )
            .with_management_components(
                management_environment.clone(),
                historical_registry.clone(),
                runtime_sampling,
            )
            .map_err(|error| format!("AppOps management composition failed: {error}"))?,
        );
        authority
            .ensure_publication_ready()
            .map_err(|error| format!("AppOps publication readiness failed: {error}"))?;

        let service = NativeAppOpsService::new_internal(
            authority.clone(),
            production_environment.attribution_trust(),
            None,
            Some(historical_queries),
        )?;
        let typed_extension = service.typed_binder();
        // The legacy facade promotes and retains this typed Binder as its extension. Do not
        // return a separately publishable handle: API 34 has one `appops` authority.
        let appops = legacy_bridge::create_publication_binder(service.clone(), typed_extension)?;
        super::binder_local::attach(&appops, &service);

        let activity_manager = NativeAppOpsActivityManagerAdapter {
            service: service.clone(),
            active_services: Arc::new(NativeActivityManagerAppOpsSource::new(service.clone())),
            usage_stats: Arc::new(super::ActivityManagerUsageStatsAppOpsSource::new(
                service.clone(),
            )),
        };
        let shutdown = Arc::new(AtomicBool::new(false));
        let lifecycle = Arc::new(Mutex::new(AppOpsSystemServerLifecycle::default()));
        let internal = NativeAppOpsInternalAdapter {
            service: service.clone(),
            lifecycle: lifecycle.clone(),
            shutdown: shutdown.clone(),
        };
        let permission_policy = NativeAppOpsPermissionPolicyProjection {
            service: service.clone(),
            internal: internal.clone(),
            lifecycle: lifecycle.clone(),
            shutdown: shutdown.clone(),
            canonical_watcher: Arc::new(PermissionPolicyCanonicalWatcher {
                authority: service.inner.authority.clone(),
                authority_identity: Arc::new(PermissionPolicyAuthorityIdentity),
                watcher_id: super::OWNER_LOCAL_WATCHER_ID_START,
                state: Mutex::new(PermissionPolicyCanonicalWatcherState::default()),
            }),
        };
        let account = NativeAppOpsAccountProjection {
            service: service.clone(),
            lifecycle: lifecycle.clone(),
            shutdown: shutdown.clone(),
            watcher: Arc::new(AccountModeWatcher {
                authority: service.inner.authority.clone(),
                watcher_id: super::OWNER_LOCAL_WATCHER_ID_START + 1,
                state: Mutex::new(AccountModeWatcherState::default()),
            }),
        };
        let app_state_tracker = NativeAppOpsAppStateTrackerProjection {
            service: service.clone(),
            lifecycle: lifecycle.clone(),
            shutdown: shutdown.clone(),
            watcher: Arc::new(AppStateTrackerModeWatcher {
                authority: service.inner.authority.clone(),
                watcher_id: super::OWNER_LOCAL_WATCHER_ID_START + 2,
                state: Mutex::new(AppStateTrackerModeWatcherState::default()),
            }),
        };
        let alarm = NativeAppOpsAlarmProjection {
            service: service.clone(),
            lifecycle: lifecycle.clone(),
            shutdown: shutdown.clone(),
            watcher: Arc::new(AlarmModeWatcher {
                authority: service.inner.authority.clone(),
                watcher_id: super::OWNER_LOCAL_WATCHER_ID_START + 3,
                state: Mutex::new(AlarmModeWatcherState::default()),
            }),
        };
        let local = NativeAppOpsLocalAdapter { service: service.clone() };
        let check_ops_policy = NativeAppOpsPolicyAttachment {
            service: service.clone(),
            lifecycle: lifecycle.clone(),
            shutdown: shutdown.clone(),
        };
        let package = NativeAppOpsPackageAdapter {
            service: service.clone(),
        };
        let user = NativeAppOpsUserAdapter {
            service: service.clone(),
            restriction_token: RawBinder::new(()).as_binder(),
        };
        let management = NativeAppOpsManagementAdapter {
            environment: management_environment,
            lifecycle: lifecycle.clone(),
            shutdown: shutdown.clone(),
        };
        let role = Arc::new(RoleServiceAppOpsSource::new(authority.clone()));
        let cross_profile_apps = Arc::new(NativeCrossProfileAppsAppOpsSource {
            service: service.clone(),
            authority: authority.clone(),
            lifecycle: lifecycle.clone(),
            shutdown: shutdown.clone(),
        });
        let package_installer = Arc::new(NativePackageInstallerAppOpsSource {
            authority: authority.clone(),
            lifecycle: lifecycle.clone(),
            shutdown: shutdown.clone(),
        });
        let storage_allocate = NativeStorageAllocateAppOpsSource {
            service: service.clone(),
            lifecycle: lifecycle.clone(),
            shutdown: shutdown.clone(),
        };
        let storage_stats = NativeStorageStatsAppOpsSource {
            service: service.clone(),
            lifecycle: lifecycle.clone(),
            shutdown: shutdown.clone(),
        };
        let settings_provider = NativeAppOpsSettingsProviderProjection {
            service: service.clone(),
            lifecycle: lifecycle.clone(),
            shutdown: shutdown.clone(),
        };
        let permission = Arc::new(NativeAppOpsPermissionAdapter(service.clone(), authority,
            production_environment.system_services()));
        let owner = Self {
            service,
            _activity_manager_internal: None,
            runtime_sampling_environment,
            activity_manager_queue: activity_manager_shutdown_handle,
            background_queue: background_handle,
            lifecycle,
            boot_inventory: production_environment.package_boot_inventory(),
            uid_state_tracker,
            historical_registry,
            activity_manager_settings_executor,
            foreground_handler,
            async_task_executor,
            debuggable,
            live_settings_registrations: None,
            system_ready: false,
            shutdown,
        };
        Ok(NativeAppOpsSystemServerComposition {
            permission_controller_modes: Some(mode_owner),
            owner: Some(owner),
            _queue_attachments: NativeAppOpsQueueAttachments {
                _activity_manager: activity_manager_queue,
                _background: background_queue,
            },
            binders: NativeAppOpsUnpublishedBinders { appops },
            check_ops_policy,
            activity_manager,
            internal,
            permission_policy,
            account,
            app_state_tracker,
            alarm,
            local,
            management,
            package,
            user,
            permission,
            role,
            cross_profile_apps,
            package_installer,
            storage_allocate,
            storage_stats,
            settings_provider,
        })
    }


    fn start_live_settings(
        &mut self,
        source: &dyn AppOpsLiveSettingsSource,
    ) -> Result<(), String> {
        // AppOpsService.Constants.startMonitoring: register on AMS' owner Handler first, then
        // synchronously read APP_OPS_CONSTANTS on the systemReady caller.
        let tracker = Arc::clone(&self.uid_state_tracker);
        let constants_listener: Arc<dyn AppOpsGlobalSettingListener> =
            Arc::new(move |value: Result<Option<String>, String>| {
                match value {
                    Ok(value) => apply_app_ops_constants(&tracker, value),
                    Err(error) => tracker.record_settings_update_failure(error),
                }
            });
        let read = source
            .observe_app_ops_constants_then_read(
                self.activity_manager_settings_executor.clone(),
                constants_listener,
            )
            .map_err(|error| format!("observe/read APP_OPS_CONSTANTS failed: {error}"))?;
        self.live_settings_registrations.get_or_insert_with(Default::default)
            ._app_ops_constants = Some(read.registration);
        apply_app_ops_constants(&self.uid_state_tracker, read.initial?);

        // HistoricalRegistry first starts DiscreteRegistry on AsyncTask.THREAD_POOL_EXECUTOR.
        let historical = Arc::clone(&self.historical_registry);
        let debuggable = self.debuggable;
        let discrete_listener: Arc<dyn AppOpsDiscreteHistoryListener> = Arc::new(
            move |value: Result<AppOpsDiscreteHistoryProperties, String>| {
                match value {
                    Ok(value) => apply_discrete_history_properties(&historical, value, debuggable),
                    Err(error) => historical.record_live_configuration_failure(error),
                }
            },
        );
        let read = source
            .observe_discrete_history_then_read(self.async_task_executor.clone(), discrete_listener)
            .map_err(|error| format!("observe/read privacy DeviceConfig failed: {error}"))?;
        self.live_settings_registrations.get_or_insert_with(Default::default)
            ._discrete_history = Some(read.registration);
        apply_discrete_history_properties(&self.historical_registry, read.initial?, self.debuggable);

        // Then HistoricalRegistry registers its ContentObserver on the process-shared FgThread
        // Handler and performs the initial nullable read before aggregate persistence starts.
        let historical = Arc::clone(&self.historical_registry);
        let history_listener: Arc<dyn AppOpsGlobalSettingListener> =
            Arc::new(move |value: Result<Option<String>, String>| {
                match value {
                    Ok(value) => apply_history_parameters(&historical, value),
                    Err(error) => historical.record_live_configuration_failure(error),
                }
            });
        let foreground_handler = (self.foreground_handler)()
            .map_err(|error| format!("HistoricalRegistry FgThread.getHandler failed: {error}"))?;
        let read = source
            .observe_appop_history_parameters_then_read(
                HandlerExecutor::new(&foreground_handler),
                history_listener,
            )
            .map_err(|error| format!("observe/read APPOP_HISTORY_PARAMETERS failed: {error}"))?;
        self.live_settings_registrations.get_or_insert_with(Default::default)
            ._appop_history_parameters = Some(read.registration);
        apply_history_parameters(&self.historical_registry, read.initial?);
        Ok(())
    }

    /// Runs AppOps' original ready sequence. The caller owns boot ordering; there is no
    /// User-to-AppOps readiness handshake or terminal-attempt flag in AppOpsService.
    pub fn system_ready(&mut self, settings: &dyn AppOpsLiveSettingsSource,
        register_package_receiver: &dyn Fn() -> Result<(), String>,
        register_suspend_receiver: &dyn Fn() -> Result<(), String>) -> Result<(), String> {
        self.service.upgrade_checking_state()?;
        let users = self.boot_inventory.user_manager_internal()?;
        self.service.initialize_package_uid_states(|initialize|
            self.boot_inventory.initialize_uid_packages(&users, initialize))?;
        // Monitoring installed by Constants.startMonitoring remains installed if a later
        // ready operation throws; it is not a stack-local rollback registration.
        self.start_live_settings(settings)?;
        self.service.system_ready(register_package_receiver, || {
            // Original getter is evaluated here, after recovery, not reused from the earlier
            // initializeUidStates call. User retains the listener across later ready failures.
            let users = self.boot_inventory.user_manager_internal()?;
            let inventory = self.boot_inventory.clone();
            let service = self.service.clone();
            users.add_user_created_listener(move |user_id| {
                service.initialize_package_uid_states(|initialize|
                    inventory.initialize_user_packages(user_id, initialize)).map(|_| ())
            });
            let manager = self.service.package_manager_internal()?;
            let service = self.service.clone();
            let inventory = self.boot_inventory.clone();
            let sampling = self.runtime_sampling_environment.clone();
            manager.observe_packages(move |event, name, app_id| {
                // The original anonymous observer does not override onPackageChanged.
                if event == 1 { return Ok(()); }
                let added = event == 0;
                let target = if added {
                    sampling.sampling_target(&service.package_manager_internal()?, name)?.is_some()
                } else { false };
                let users = inventory.user_manager_internal()?.user_ids()
                    .map_err(|error| error.to_string())?;
                service.package_list_changed(added, name, app_id, &users, target)
            }).map_err(|error| error.to_string())?;
            register_suspend_receiver()
        })?;
        self._activity_manager_internal = ActivityManagerInternal::get();
        self.system_ready = true;
        lock_lifecycle(&self.lifecycle)?.system_ready_completed = true;
        Ok(())
    }

    /// Synchronously removes pending AMS callbacks, attempts both AppOps AtomicFile writes, shuts
    /// down history, and detaches from shared handlers without quitting either shared Looper.
    /// API 34 runs this directly on the thread entering `ActivityManagerService.shutdown`; it is
    /// not posted to AMS' MainHandler. A plain `Drop` deliberately cannot substitute for this
    /// persistence boundary.
    pub fn shutdown(&mut self) -> Result<(), String> {
        // Stop lifecycle adapters before taking the pending-write snapshot so their later calls
        // fail closed instead of mutating AppOps after its final write was selected.
        let lifecycle = lock_lifecycle(&self.lifecycle)?;
        if self.shutdown.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        drop(lifecycle);
        // AOSP shutdown flushes AppOps/history but does not unregister Constants,
        // HistoricalRegistry's ContentObserver or DiscreteRegistry's DeviceConfig listener.
        // They retain their original receiver through the system-server lifetime.
        let pending = self
            .activity_manager_queue
            .take_pending_writes_for_shutdown()
            .map_err(|error| format!("AppOps AMS-owner shutdown failed: {error}"));
        let result = match pending {
            Ok(pending) => self.service.flush_pending_writes_for_shutdown(pending),
            Err(error) => Err(error),
        };
        self.background_queue.quit(false);
        result
    }

    /// Whether AppOps' own `systemReady` phase completed.
    pub fn is_system_ready(&self) -> bool {
        self.system_ready && self.service.is_system_ready()
    }

    /// Drains visible live-Settings/queue diagnostics retained by the UID-state tracker.
    pub fn drain_uid_state_diagnostics(&self) -> Vec<AppOpsUidStateDiagnostic> {
        self.uid_state_tracker.drain_diagnostics()
    }

    /// Drains visible live-configuration/persistence diagnostics retained by HistoricalRegistry.
    pub fn drain_historical_diagnostics(&self) -> Vec<AppOpsHistoricalRegistryDiagnostic> {
        self.historical_registry.drain_diagnostics()
    }

    /// DevicePolicy/AMS hook replacing AppOpsManagerInternal's profile-owner UID map.
    pub fn set_device_and_profile_owners(&self, owners: BTreeMap<u32, u32>) {
        self.service
            .inner
            .authority
            .set_device_and_profile_owners(owners);
    }
}

/// StorageManager's live view of API-34 `OP_CAMERA isOperationActive`.
///
/// Storage supplies the UID and package captured before its clean-calling-identity scope and
/// invokes this handle while that scope is active. The shared typed service captures the current
/// Binder caller, preserves WATCH_APPOPS and Package validation, and reads the same attributed
/// running-start registry used by the published AppOps Binder. This handle retains no result,
/// Storage flag, attribution chain, or AppOps state.
#[derive(Clone)]
pub struct NativeStorageAllocateAppOpsSource {
    service: NativeAppOpsService,
    lifecycle: Arc<Mutex<AppOpsSystemServerLifecycle>>,
    shutdown: Arc<AtomicBool>,
}

impl NativeStorageAllocateAppOpsSource {
    fn operation_guard(&self) -> Result<MutexGuard<'_, AppOpsSystemServerLifecycle>, String> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        let lifecycle = lock_lifecycle(&self.lifecycle)?;
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        if !lifecycle.published {
            return Err(
                "Storage allocation AppOps call requires published appops Binder".to_owned(),
            );
        }
        Ok(lifecycle)
    }

    /// Queries whether any attribution for the exact UID/package has a running camera start.
    ///
    /// API 34 has no attribution-tag argument on `isOperationActive`; the owner aggregates its
    /// existing attributed starts. The ambient Binder identity must already be StorageManager's
    /// cleared-identity scope and is captured by the shared typed service without another clear.
    pub fn is_camera_operation_active_after_identity_clear(
        &self,
        uid: u32,
        package_name: &str,
    ) -> Result<bool, String> {
        let _lifecycle = self.operation_guard()?;
        let uid = i32::try_from(uid).map_err(|_| {
            format!("Storage allocation UID {uid} exceeds the signed Android range")
        })?;
        self.service
            .r#isOperationActive(OP_CAMERA, uid, package_name)
            .map_err(|error| format!("Storage allocation camera AppOps query failed: {error:?}"))
    }
}

/// StorageStatsService's live view of API-34 `OP_GET_USAGE_STATS`.
///
/// The StorageStats owner captures the UID, PID, and package from the same inbound
/// `IStorageStatsManager` transaction at its `getCacheBytes` permission boundary and invokes this
/// source synchronously. The AppOps owner retains all package verification, mode state,
/// restriction, note recording, watcher, Handler/Looper, and policy/delegate behavior. This type
/// keeps no StorageStats state, permission fallback, cached mode, or execution context.
#[derive(Clone)]
pub struct NativeStorageStatsAppOpsSource {
    service: NativeAppOpsService,
    lifecycle: Arc<Mutex<AppOpsSystemServerLifecycle>>,
    shutdown: Arc<AtomicBool>,
}

impl NativeStorageStatsAppOpsSource {
    fn operation_guard(&self) -> Result<MutexGuard<'_, AppOpsSystemServerLifecycle>, String> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        let lifecycle = lock_lifecycle(&self.lifecycle)?;
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        if !lifecycle.published {
            return Err("StorageStats AppOps call requires published appops Binder".to_owned());
        }
        Ok(lifecycle)
    }

    /// Performs StorageStatsService's synchronous `AppOpsManager.noteOp(OP_GET_USAGE_STATS, …)`.
    ///
    /// Callers must pass the values captured at the immediate StorageStats permission boundary;
    /// this source neither samples ambient identity nor clears or restores it. It retains the
    /// AppOps lifecycle gate across the note, selects the current immutable policy/delegate
    /// snapshot, and returns the raw AppOps mode. StorageStats retains its own
    /// `AppOpsManager.noteOp` mode-to-security conversion and `PACKAGE_USAGE_STATS` fallback.
    /// AppOps `systemReady` is intentionally not required: StorageStats is published before the
    /// later policy-attachment edge in API 34 and must see the same pre-policy dispatcher state.
    pub fn note_get_usage_stats(
        &self,
        calling_uid: u32,
        calling_pid: i32,
        calling_package: &str,
    ) -> Result<i32, String> {
        let _lifecycle = self.operation_guard()?;
        self.service
            .note_storage_stats_get_usage_stats(calling_uid, calling_pid, calling_package)
    }
}

/// SettingsProvider's raw process-local view of the one AppOps authority.
///
/// This projection implements only the `AppOpsManager.noteOpNoThrow(OP_WRITE_SETTINGS, ...)`
/// primitive consumed by the frozen SettingsProvider image V2 boundary. Settings keeps the
/// permission fallback and allow/deny policy. Every call enters the shared AppOps service and its
/// current CheckOpsPolicy/delegate snapshot; this type retains no mode, Package fact, or result.
#[derive(Clone)]
pub struct NativeAppOpsSettingsProviderProjection {
    service: NativeAppOpsService,
    lifecycle: Arc<Mutex<AppOpsSystemServerLifecycle>>,
    shutdown: Arc<AtomicBool>,
}

impl NativeAppOpsSettingsProviderProjection {
    fn operation_guard(&self) -> Result<MutexGuard<'_, AppOpsSystemServerLifecycle>, String> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        let lifecycle = lock_lifecycle(&self.lifecycle)?;
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        if !lifecycle.published {
            return Err("SettingsProvider AppOps call requires published appops Binder".to_owned());
        }
        Ok(lifecycle)
    }

    /// Fails closed until the one `appops` Binder has been published and after shutdown begins.
    ///
    /// AppOps `systemReady` is deliberately not required: API 34 constructs SettingsProvider
    /// before that edge, and AppOpsPolicy is attached only later during AMS system readiness.
    pub fn ensure_settings_provider_appops_ready(&self) -> Result<(), String> {
        self.operation_guard().map(drop)
    }

    /// Notes one API-34 `OP_WRITE_SETTINGS` access using the ambient Binder transaction caller.
    ///
    /// Integration must invoke this synchronously from V2's `note_write_settings_app_op`
    /// callback without clearing identity or hopping threads. The shared typed service captures
    /// calling UID/PID and ThreadLocalWorkSource at entry, performs live Package/attribution
    /// verification and current mode/restriction evaluation, records the note, and returns its
    /// raw mode. `WRITE_SETTINGS` is not a forced noted-op collection operation in API 34, while
    /// the in-process system-server AppOpsManager permits message collection; its nullable null
    /// message folds to the owner's unused empty-string representation.
    pub fn note_write_settings_app_op(
        &self,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
    ) -> Result<i32, String> {
        let _lifecycle = self.operation_guard()?;
        let uid = i32::try_from(uid)
            .map_err(|_| format!("SettingsProvider UID {uid} exceeds the signed Android range"))?;
        self.service
            .r#noteOperation(
                OP_WRITE_SETTINGS,
                &AidlTarget {
                    uid,
                    r#packageName: Some(package_name.to_owned()),
                    r#attributionTag: attribution_tag.map(str::to_owned),
                },
                false,
                None,
                true,
            )
            .map(|result| result.r#mode)
            .map_err(|error| {
                format!("SettingsProvider WRITE_SETTINGS AppOps note failed: {error:?}")
            })
    }
}

/// CrossProfileApps' narrow process-local view of the one AppOps authority.
///
/// Calls enter the same typed service used by the published legacy Binder extension. Therefore
/// package verification, CheckOpsPolicy dispatch, mode writes, delayed persistence, watcher
/// callbacks and AMS-Handler ordering remain owned by AppOps. This projection creates no thread
/// and retains no mode or Package-owner facts.
pub struct NativeCrossProfileAppsAppOpsSource {
    service: NativeAppOpsService,
    authority: Arc<AppOpsBinderAuthority>,
    lifecycle: Arc<Mutex<AppOpsSystemServerLifecycle>>,
    shutdown: Arc<AtomicBool>,
}

impl NativeCrossProfileAppsAppOpsSource {
    /// Fails closed until the sole `appops` Binder is published and its late management-owner
    /// bundle is attached, and after owner shutdown begins.
    ///
    /// CrossProfileApps starts before AMS invokes `AppOpsService.systemReady` in API 34, so this
    /// gate must not invent a boot-phase dependency. The management attachment is required
    /// because `setUidMode` synchronously updates Permission's REVOKED_COMPAT projection.
    pub fn ensure_ready(&self) -> Result<(), String> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        let lifecycle = lock_lifecycle(&self.lifecycle)?;
        if !lifecycle.published {
            return Err("AppOps Binder has not been published".to_owned());
        }
        if !lifecycle.management_dependencies_attached {
            return Err("AppOps management owner projections are not attached".to_owned());
        }
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        Ok(())
    }

    /// Applies API-34 `AppOpsManager.checkPackage` with the ambient CrossProfileApps Binder
    /// caller, including Package visibility and special-UID rules.
    pub fn package_belongs_to_uid(&self, uid: u32, package_name: &str) -> Result<bool, String> {
        self.ensure_ready()?;
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed Binder range"))?;
        self.service
            .r#checkPackage(uid, Some(package_name))
            .map(|mode| mode == MODE_ALLOWED)
            .map_err(|error| format!("CrossProfileApps AppOps checkPackage failed: {error:?}"))
    }

    /// Returns the live `OP_INTERACT_ACROSS_PROFILES` mode through the API-34
    /// `unsafeCheckOpNoThrow` path.
    ///
    /// CrossProfileApps must invoke this while its clean-calling-identity guard is active. The
    /// typed service samples that identity and traverses the same CheckOpsPolicy dispatcher as
    /// Binder clients before consulting the mode authority.
    pub fn current_interact_across_profiles_mode_after_identity_clear(
        &self,
        uid: u32,
        package_name: &str,
    ) -> Result<i32, String> {
        self.ensure_ready()?;
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed Binder range"))?;
        self.service
            .r#checkOperation(
                OP_INTERACT_ACROSS_PROFILES,
                &AidlTarget {
                    uid,
                    r#packageName: Some(package_name.to_owned()),
                    r#attributionTag: None,
                },
                false,
            )
            .map_err(|error| {
                format!("CrossProfileApps AppOps current-mode check failed: {error:?}")
            })
    }

    /// Applies one UID mode through API-34 `AppOpsManager.setUidMode` with the ambient identity.
    ///
    /// A broad `MANAGE_APP_OPS_MODES` caller remains visible. CrossProfileApps clears identity
    /// before this call only for its narrower `CONFIGURE_INTERACT_ACROSS_PROFILES` authorization.
    pub fn set_interact_across_profiles_uid_mode(
        &self,
        uid: u32,
        new_mode: i32,
    ) -> Result<(), String> {
        self.ensure_ready()?;
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed Binder range"))?;
        self.service
            .r#setUidMode(OP_INTERACT_ACROSS_PROFILES, uid, new_mode)
            .map_err(|error| format!("CrossProfileApps AppOps setUidMode failed: {error:?}"))
    }

    /// Returns the default mode from this authority's API-34 operation catalog.
    pub fn default_interact_across_profiles_mode(&self) -> Result<i32, String> {
        self.ensure_ready()?;
        self.authority
            .interact_across_profiles_default_mode()
            .map_err(|error| format!("CrossProfileApps AppOps default-mode lookup failed: {error}"))
    }
}

/// PackageInstaller's narrow production view of AppOps `checkPackage`.
///
/// The source owns no package facts or calling identity. PackageInstaller supplies the original
/// Binder calling UID captured before its clean-identity scope; AppOps performs the same live
/// Package ownership and visibility queries as its published Binder authority.
pub struct NativePackageInstallerAppOpsSource {
    authority: Arc<AppOpsBinderAuthority>,
    lifecycle: Arc<Mutex<AppOpsSystemServerLifecycle>>,
    shutdown: Arc<AtomicBool>,
}

impl PackageInstallerAppOpsEnvironmentSource for NativePackageInstallerAppOpsSource {
    fn ensure_ready(&self) -> Result<(), String> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        let lifecycle = lock_lifecycle(&self.lifecycle)?;
        if !lifecycle.published {
            return Err("AppOps Binder has not been published".to_owned());
        }
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        Ok(())
    }

    fn check_package(&self, uid: i32, package_name: &str) -> Result<(), String> {
        self.ensure_ready()?;
        native_framework::native_appops_framework_client::check_package(uid, package_name, || {
            let mode = match u32::try_from(uid) {
                Ok(checked_uid) => self.authority.check_package_for_same_uid_caller(checked_uid, package_name)
                    .map_err(|error| format!("AppOps checkPackage failed: {error}"))?,
                // Same negative-UID result as the existing AppOpsService Binder entry.
                Err(_) => MODE_ERRORED,
            };
            if self.shutdown.load(Ordering::Acquire) {
                return Err("AppOps shutdown began during checkPackage".to_owned());
            }
            Ok(mode)
        }).map_err(|error| match error {
            native_framework::native_appops_framework_client::PackageCheckError::Service(error) => error,
            native_framework::native_appops_framework_client::PackageCheckError::Denied(status) => status.exception_message(),
        })
    }
}

impl Drop for NativeAppOpsOwner {
    fn drop(&mut self) {
        self.live_settings_registrations.take();
        self.shutdown.store(true, Ordering::Release);
        self.activity_manager_queue.quit(false);
        self.background_queue.quit(false);
    }
}

/// Exactly-once late composition edge for AppOps management owner projections.
///
/// The slot is AppOps-local because AMS constructs AppOps before its UserController and before
/// SystemServer starts DevicePolicy. It is not a service locator: the final host supplies the real
/// process-local AMS/Package/Permission/DevicePolicy adapters as one complete bundle before
/// AppOps `systemReady`. Storage has its own later optional LocalService-equivalent edge.
#[derive(Clone)]
pub struct NativeAppOpsManagementAdapter {
    environment: Arc<NativeAppOpsManagementEnvironment>,
    lifecycle: Arc<Mutex<AppOpsSystemServerLifecycle>>,
    shutdown: Arc<AtomicBool>,
}

impl NativeAppOpsManagementAdapter {
    /// Attaches all management owners once, after the legacy `appops` Binder was published and
    /// before AppOps `systemReady`. Calls reaching AppOps before this edge fail closed.
    pub fn attach_dependencies(
        &self,
        dependencies: NativeAppOpsManagementDependencies,
    ) -> Result<(), String> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        let mut lifecycle = lock_lifecycle(&self.lifecycle)?;
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        if !lifecycle.published {
            return Err(
                "AppOps management dependencies require published appops Binder".to_owned(),
            );
        }
        if lifecycle.management_dependencies_attached {
            return Err("AppOps management dependencies were attached more than once".to_owned());
        }
        self.environment.attach_dependencies(dependencies)?;
        lifecycle.management_dependencies_attached = true;
        Ok(())
    }

    /// Attaches StorageManagerInternal's synchronous observer once it is published.
    ///
    /// Before this edge, reset notifications intentionally no-op exactly like API 34's null
    /// `LocalServices.getService(StorageManagerInternal.class)` result.
    pub fn attach_storage(
        &self,
        storage: Arc<dyn super::AppOpsManagementStorageSource>,
    ) -> Result<(), String> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        let _lifecycle = lock_lifecycle(&self.lifecycle)?;
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        self.environment.attach_storage(storage)
    }
}

/// Exactly-once API-34 `AppOpsPolicy` composition edge.
///
/// SystemServer calls this after `ActivityManagerService.systemReady` has completed, at the same
/// point where API 34 installs `new AppOpsPolicy(mSystemContext)`. Before attachment the native
/// dispatcher deliberately follows the AOSP no-policy chain (temporary AMS delegate, if any,
/// then AppOps terminal); it does not install a synthetic pass-through policy.
#[derive(Clone)]
pub struct NativeAppOpsPolicyAttachment {
    service: NativeAppOpsService,
    lifecycle: Arc<Mutex<AppOpsSystemServerLifecycle>>,
    shutdown: Arc<AtomicBool>,
}

/// AppOpsPolicy after its Java-constructor-equivalent listener and restriction side effects,
/// but before AMS forwards it to the same AppOpsService. SystemServer evaluates this value
/// before calling `ActivityManagerService.setAppOpsPolicy`.
pub struct NativePreparedAppOpsPolicy {
    attachment: NativeAppOpsPolicyAttachment,
    policy: Arc<NativeAppOpsPolicy>,
}

impl NativeAppOpsPolicyAttachment {
    /// Triggers AppOpsPolicy's original class-static property read before SystemServer
    /// evaluates the constructor's Context/Role/Package arguments.
    pub fn initialize_class() -> Result<(), AppOpsPolicyConstructionError> {
        NativeAppOpsPolicy::initialize_class()
    }

    /// Builds the concrete policy exactly once before AMS forwards it for installation.
    ///
    /// All dependencies are real narrow owner endpoints. Voice remains live on each relevant
    /// dispatch; Location and Role/Package publish the listener-maintained AppOpsPolicy tags at
    /// their original callback points. Product features are read during policy construction.
    pub fn prepare_dependencies(
        &self,
        dependencies: NativeAppOpsPolicyDependencies,
    ) -> Result<NativePreparedAppOpsPolicy, AppOpsPolicyConstructionError> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned().into());
        }
        {
            let mut lifecycle = lock_lifecycle(&self.lifecycle)?;
            if self.shutdown.load(Ordering::Acquire) {
                return Err("AppOps shutdown has begun".to_owned().into());
            }
            if !lifecycle.system_ready_completed {
                return Err(
                    "AppOpsPolicy requires completed ActivityManager/AppOps systemReady".to_owned().into(),
                );
            }
            match lifecycle.check_ops_policy_attachment {
                AppOpsPolicyAttachmentState::NotAttached => {
                    lifecycle.check_ops_policy_attachment = AppOpsPolicyAttachmentState::Attaching;
                }
                AppOpsPolicyAttachmentState::Attaching => {
                    return Err("AppOpsPolicy attachment is already in progress".to_owned().into());
                }
                AppOpsPolicyAttachmentState::Attached => {
                    return Err("AppOpsPolicy was attached more than once".to_owned().into());
                }
            }
        }

        let result = self.construct_policy(dependencies);
        if result.is_err() {
            let mut lifecycle = lock_lifecycle(&self.lifecycle)?;
            if lifecycle.check_ops_policy_attachment != AppOpsPolicyAttachmentState::Attaching {
                return Err("AppOpsPolicy attachment lifecycle was changed concurrently".to_owned().into());
            }
            lifecycle.check_ops_policy_attachment = AppOpsPolicyAttachmentState::NotAttached;
        }
        result.map(|policy| NativePreparedAppOpsPolicy {
            attachment: self.clone(), policy,
        })
    }

    fn construct_policy(
        &self,
        dependencies: NativeAppOpsPolicyDependencies,
    ) -> Result<Arc<NativeAppOpsPolicy>, AppOpsPolicyConstructionError> {
        let policy = NativeAppOpsPolicy::new_production(dependencies)?;
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned().into());
        }
        if policy.restrict_phone_call_sensors() {
            self.service.set_policy_user_restriction_for_all_users(
                policy.restriction_token(),
                NativeAppOpsPolicy::phone_call_microphone_op(),
            )?;
            self.service.set_policy_user_restriction_for_all_users(
                policy.restriction_token(),
                NativeAppOpsPolicy::phone_call_camera_op(),
            )?;
        }
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned().into());
        }
        Ok(policy)
    }
}

impl ActivityManagerAppOpsPolicyInstall for NativePreparedAppOpsPolicy {
    fn install_prepared_policy(&self) -> Result<(), String> {
        let result = if self.attachment.shutdown.load(Ordering::Acquire) {
            Err("AppOps shutdown has begun".to_owned())
        } else {
            self.attachment.service.attach_check_ops_policy(self.policy.clone())
        };
        let mut lifecycle = lock_lifecycle(&self.attachment.lifecycle)?;
        if lifecycle.check_ops_policy_attachment != AppOpsPolicyAttachmentState::Attaching {
            return Err("AppOpsPolicy attachment lifecycle was changed concurrently".to_owned());
        }
        lifecycle.check_ops_policy_attachment = if result.is_ok() {
            AppOpsPolicyAttachmentState::Attached
        } else {
            AppOpsPolicyAttachmentState::NotAttached
        };
        result
    }
}

/// AMS-local lifecycle hooks plus the two existing ActivityManager consumer interfaces.
#[derive(Clone)]
pub struct NativeAppOpsActivityManagerAdapter {
    service: NativeAppOpsService,
    active_services: Arc<NativeActivityManagerAppOpsSource>,
    usage_stats: Arc<super::ActivityManagerUsageStatsAppOpsSource>,
}

impl NativeAppOpsActivityManagerAdapter {
    /// AppOps source shared by ActiveServices and broadcast policy.
    pub fn active_services_source(&self) -> Arc<NativeActivityManagerAppOpsSource> {
        self.active_services.clone()
    }

    /// AppOps source for AMS' PACKAGE_USAGE_STATS gate.
    pub fn usage_stats_source(&self) -> Arc<super::ActivityManagerUsageStatsAppOpsSource> {
        self.usage_stats.clone()
    }

    /// Applies AMS process-state/capability changes to AppOps' UID tracker.
    pub fn update_uid_proc_state(
        &self,
        uid: u32,
        process_state: i32,
        capability: u32,
    ) -> Result<(), String> {
        self.service
            .update_uid_proc_state(uid, process_state, capability)
    }

    /// Applies AppWidget visibility to AppOps' foreground evaluation.
    pub fn update_app_widget_visibility(&self, uid: u32, visible: bool) -> Result<(), String> {
        self.service.update_app_widget_visibility(uid, visible)
    }

    /// Removes a UID after AMS has committed its UID lifecycle transition.
    pub fn uid_removed(&self, uid: u32) -> Result<bool, String> {
        self.service.uid_removed(uid)
    }

    /// Resets one restored package after AMS selects the replacement `UID_REMOVED` branch.
    ///
    /// The user is converted back to Android's signed handle before AppOps performs the live AMS
    /// incoming-user projection.  Package identity, role grants, DevicePolicy deferral, watcher
    /// delivery and persistence remain in the one AppOps authority.
    pub fn reset_all_modes(&self, user_id: u32, package_name: &str) -> Result<(), String> {
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("AMS supplied AppOps user ID {user_id} outside Android range"))?;
        self.service
            .reset_all_modes_from_activity_manager(user_id, package_name)
    }

    /// Atomically replaces AMS' temporary ShellDelegate. Each in-flight Binder call retains the
    /// policy/delegate pair it observed at entry, matching API-34's immutable dispatcher swap.
    pub fn set_check_ops_delegate(&self, delegate: Option<Arc<dyn AppOpsCheckOpsDelegate>>) {
        self.service.inner.check_ops.set_delegate(delegate);
    }

    /// Returns AMS' currently installed temporary delegate.
    ///
    /// AMS calls this while holding its process lock to coordinate the AppOps and Permission
    /// shell delegates and reject a second instrumentation UID. AppOps returns only the delegate
    /// endpoint; the target UID, instrumentation validation, and PermissionManager transaction
    /// remain owned by AMS and PermissionManager respectively.
    pub fn check_ops_delegate(&self) -> Option<Arc<dyn AppOpsCheckOpsDelegate>> {
        self.service.inner.check_ops.delegate()
    }
}

// The existing AppOps adapter reports a text failure. Keep that producer's message as
// the owned cause when handing it to the shared Handler callback-failure transport.
#[derive(Debug)]
struct AppOpsUidProcStateFailure(String);

impl std::fmt::Display for AppOpsUidProcStateFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for AppOpsUidProcStateFailure {}

impl ProcessUidAppOpsEffects for NativeAppOpsActivityManagerAdapter {
    fn update_uid_proc_state(&self, uid: i32, state: i32, capability: i32)
        -> Result<(), CallbackFailure> {
        let uid = u32::try_from(uid).map_err(CallbackFailure::new)?;
        NativeAppOpsActivityManagerAdapter::update_uid_proc_state(self, uid, state,
            capability as u32)
            .map_err(|message| CallbackFailure::new(AppOpsUidProcStateFailure(message)))
    }
}

impl ActivityManagerAppOpsUidLifecycle for NativeAppOpsActivityManagerAdapter {
    fn uid_removed(&self, uid: u32) -> Result<(), String> {
        NativeAppOpsActivityManagerAdapter::uid_removed(self, uid).map(|_| ())
    }

    fn reset_all_modes(&self, user_id: u32, package_name: &str) -> Result<(), String> {
        NativeAppOpsActivityManagerAdapter::reset_all_modes(self, user_id, package_name)
    }
}

/// Process-local `AppOpsManagerInternal` surface.
///
/// The adapter is not a Binder manager. SensorPrivacy, ATMS, and DevicePolicy retain it directly;
/// PermissionPolicy instead receives [`NativeAppOpsPermissionPolicyProjection`], which owns its
/// canonical callback identity and cannot accept a host-supplied callback-to-ignore. All modes,
/// UID foreground state, restrictions, callback suppression, and persistence still terminate in
/// the one AppOps authority.
#[derive(Clone)]
pub struct NativeAppOpsInternalAdapter {
    service: NativeAppOpsService,
    lifecycle: Arc<Mutex<AppOpsSystemServerLifecycle>>,
    shutdown: Arc<AtomicBool>,
}

/// AppOps-owned operation metadata consumed by PermissionPolicy.
///
/// The requested operation remains distinct from its controlling switch because API-34 watches
/// the requested op but mutates/checks the switch-owned mode. The default is for the requested
/// operation, matching `AppOpsManager.opToDefaultMode(appOpCode)`.
#[derive(Clone)]
pub struct AppOpsPermissionPolicyOp {
    /// Operation obtained from `permissionToOpCode` or PermissionPolicy's soft restriction.
    pub requested_code: u32,
    /// Canonical `opToSwitch(requested_code)` result.
    pub switch_code: u32,
    /// Product-resolved `opToDefaultMode(requested_code)` result.
    pub default_mode: i32,
    authority_identity: Arc<PermissionPolicyAuthorityIdentity>,
}

impl std::fmt::Debug for AppOpsPermissionPolicyOp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AppOpsPermissionPolicyOp")
            .field("requested_code", &self.requested_code)
            .field("switch_code", &self.switch_code)
            .field("default_mode", &self.default_mode)
            .finish_non_exhaustive()
    }
}

impl PartialEq for AppOpsPermissionPolicyOp {
    fn eq(&self, other: &Self) -> bool {
        self.requested_code == other.requested_code
            && self.switch_code == other.switch_code
            && self.default_mode == other.default_mode
            && Arc::ptr_eq(&self.authority_identity, &other.authority_identity)
    }
}

impl Eq for AppOpsPermissionPolicyOp {}

/// Raw AccountManagerService consumer of the API-34 `OP_GET_ACCOUNTS` watcher.
///
/// AppOps owns watcher matching and AMS-Handler delivery.  Current-user lookup and Package UID
/// resolution remain outside this projection so those authorities are not migrated into AppOps.
pub trait AppOpsAccountModeObserver: Send + Sync {
    /// Receives the package name from AppOps' existing AMS-Handler mode-watcher dispatch.
    fn get_accounts_mode_changed(&self, package_name: Option<&str>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

struct AccountModeWatcherCallback(Arc<dyn AppOpsAccountModeObserver>);

impl AppOpsModeWatcherCallback for AccountModeWatcherCallback {
    fn op_changed(&self, op: u32, _uid: i32, package_name: Option<&str>) -> binder::Result<()> {
        if op != OP_GET_ACCOUNTS as u32 {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(format!(
                "Account AppOps watcher received operation {op}, expected {OP_GET_ACCOUNTS}"
            ))));
        }
        self.0.get_accounts_mode_changed(package_name)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn dispatch_op_changed(&self, op: u32, _uid: i32, package_name: Option<&str>)
        -> Result<(), AppOpsModeWatcherCallbackFailure> {
        let failure = if op == OP_GET_ACCOUNTS as u32 {
            self.0.get_accounts_mode_changed(package_name)
        } else {
            self.op_changed(op, _uid, package_name)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
        };
        failure.map_err(|failure| {
            // Membership is read from the original Throwable, never inferred from text.
            let status = native_framework::native_binder_death::failure::callback_failure_to_status(failure.clone());
            AppOpsModeWatcherCallbackFailure {
                remote_exception: native_framework::native_binder_death::is_remote_aidl_exception_status(&status),
                failure,
            }
        })
    }
}

#[derive(Default)]
struct AccountModeWatcherState {
    observer: Option<Arc<dyn AppOpsAccountModeObserver>>,
    callback: Option<Arc<dyn AppOpsModeWatcherCallback>>,
}

struct AccountModeWatcher {
    authority: Arc<AppOpsBinderAuthority>,
    watcher_id: u64,
    state: Mutex<AccountModeWatcherState>,
}

/// Exact registration of AccountManagerService's one constructor-time mode watcher.
pub struct AppOpsAccountModeRegistration {
    watcher: Arc<AccountModeWatcher>,
}

impl Drop for AppOpsAccountModeRegistration {
    fn drop(&mut self) {
        self.watcher
            .authority
            .stop_watching_mode(self.watcher.watcher_id);
        let mut state = lock_account_mode_watcher(&self.watcher.state);
        state.observer = None;
        state.callback = None;
    }
}

/// Narrow AppOps-owned AccountManagerService projection over the existing authority and queue.
#[derive(Clone)]
pub struct NativeAppOpsAccountProjection {
    service: NativeAppOpsService,
    lifecycle: Arc<Mutex<AppOpsSystemServerLifecycle>>,
    shutdown: Arc<AtomicBool>,
    watcher: Arc<AccountModeWatcher>,
}

impl NativeAppOpsAccountProjection {
    /// AccountManagerService.getAccountsAsUser's original AppOpsManager.checkPackage call.
    /// Capture the live incoming identity; Account clears it only after visibility checks.
    pub fn check_package(&self, uid: u32, package_name: &str)
        -> Result<(), native_framework::native_appops_framework_client::PackageCheckError<
            native_framework::native_handler_runtime::CallbackFailure>> {
        use native_framework::native_appops_framework_client::PackageCheckError;
        drop(self.lifecycle_guard().map_err(|diagnostic| PackageCheckError::Service(
            native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotConnected, diagnostic))))?);
        let transaction = native_framework::native_binder_process::BinderTransactionContext::capture();
        let caller = AppOpsBinderCaller { uid: transaction.calling_uid(),
            pid: transaction.calling_pid(), service_pid: self.service.inner.service_pid };
        native_framework::native_appops_framework_client::check_package(uid as i32, package_name, || {
            self.service.inner.authority.check_package(caller, uid, package_name)
                .map_err(|error| native_framework::native_binder_death::failure::status_to_callback_failure(
                    super::authority_status(error)))
        })
    }
    fn lifecycle_guard(&self) -> Result<MutexGuard<'_, AppOpsSystemServerLifecycle>, String> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        let lifecycle = lock_lifecycle(&self.lifecycle)?;
        if !lifecycle.published {
            return Err("Account watcher requires published AppOps service".to_owned());
        }
        Ok(lifecycle)
    }

    /// Registers AccountManagerService's one process-lifetime `OP_GET_ACCOUNTS` observer.
    pub fn register_get_accounts_observer(
        &self,
        observer: Arc<dyn AppOpsAccountModeObserver>,
    ) -> Result<AppOpsAccountModeRegistration, String> {
        let _lifecycle = self.lifecycle_guard()?;
        let mut state = lock_account_mode_watcher(&self.watcher.state);
        if state.observer.is_some()
            || self
                .watcher
                .authority
                .contains_mode_watcher(self.watcher.watcher_id)
        {
            return Err("Account AppOps mode watcher was registered more than once".to_owned());
        }
        let callback: Arc<dyn AppOpsModeWatcherCallback> =
            Arc::new(AccountModeWatcherCallback(observer.clone()));
        let caller = AppOpsBinderCaller {
            uid: SYSTEM_UID,
            pid: self.service.inner.service_pid,
            service_pid: self.service.inner.service_pid,
        };
        let inserted = self
            .watcher
            .authority
            .start_watching_mode_after_validation(
                caller,
                self.watcher.watcher_id,
                OP_GET_ACCOUNTS,
                None,
                false,
                0,
                callback.clone(),
            )
            .map_err(|error| error.to_string())?;
        if !inserted {
            return Err("Account AppOps mode watcher identity already existed".to_owned());
        }
        state.observer = Some(observer);
        state.callback = Some(callback);
        Ok(AppOpsAccountModeRegistration {
            watcher: self.watcher.clone(),
        })
    }

    /// API-34 `checkOpNoThrow(OP_GET_ACCOUNTS, uid, packageName)` on the live authority.
    pub fn check_get_accounts_mode(&self, uid: u32, package_name: &str)
        -> Result<i32, native_framework::native_handler_runtime::CallbackFailure> {
        let _lifecycle = self.lifecycle_guard().map_err(|diagnostic|
            native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotConnected, diagnostic)))?;
        let caller = AppOpsBinderCaller {
            uid: SYSTEM_UID,
            pid: self.service.inner.service_pid,
            service_pid: self.service.inner.service_pid,
        };
        self.service
            .inner
            .authority
            .check_operation(
                caller,
                OP_GET_ACCOUNTS as u32,
                &AppOpsBinderTarget {
                    uid,
                    package_name: Some(package_name.to_owned()),
                    attribution_tag: None,
                },
                false,
            )
            .map_err(|error| native_framework::native_binder_death::failure::status_to_callback_failure(
                super::authority_status(error)))
    }
}

/// One persisted `OP_RUN_ANY_IN_BACKGROUND` package entry returned to AppStateTracker.
///
/// This is the direct Native equivalent of the matching `PackageOps`/`OpEntry` portion of
/// `AppOpsManager.getPackagesForOps([OP_RUN_ANY_IN_BACKGROUND])`.  The mode remains raw so the
/// AppStateTracker owner keeps its original `MODE_ALLOWED` versus non-allowed decision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsRunAnyInBackgroundPackage {
    /// Full Android UID associated with this package operation.
    pub uid: i32,
    /// Package name from the package-scoped AppOps entry.
    pub package_name: String,
    /// Raw API-34 AppOps mode for `OP_RUN_ANY_IN_BACKGROUND`.
    pub mode: i32,
}

/// AppStateTracker's callback from the existing AppOps mode-watcher registry.
///
/// The callback runs on AppOps' existing ActivityManager Handler after its original watcher
/// matching, identity clearing, and package-read filtering.  `None` preserves the actual
/// UID-wide `IAppOpsCallback.opChanged` payload; the consumer must not manufacture a package.
pub trait AppOpsRunAnyInBackgroundObserver: Send + Sync {
    /// Receives one actual `OP_RUN_ANY_IN_BACKGROUND` mode-change notification.
    fn on_run_any_in_background_changed(&self, uid: i32, package_name: Option<&str>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

struct AppStateTrackerModeWatcherCallback(Arc<dyn AppOpsRunAnyInBackgroundObserver>);

impl AppOpsModeWatcherCallback for AppStateTrackerModeWatcherCallback {
    fn op_changed(&self, op: u32, uid: i32, package_name: Option<&str>) -> binder::Result<()> {
        if op != OP_RUN_ANY_IN_BACKGROUND as u32 {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(format!(
                "AppStateTracker AppOps watcher received operation {op}, expected {OP_RUN_ANY_IN_BACKGROUND}"
            ))));
        }
        self.0.on_run_any_in_background_changed(uid, package_name)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
}

#[derive(Default)]
struct AppStateTrackerModeWatcherState {
    observer: Option<Arc<dyn AppOpsRunAnyInBackgroundObserver>>,
    callback: Option<Arc<dyn AppOpsModeWatcherCallback>>,
}

struct AppStateTrackerModeWatcher {
    authority: Arc<AppOpsBinderAuthority>,
    watcher_id: u64,
    state: Mutex<AppStateTrackerModeWatcherState>,
}

/// RAII registration for AppStateTracker's one process-lifetime mode observer.
///
/// AppStateTracker retains this after its API-34 phase-500 registration.  If the Native owner is
/// explicitly torn down, dropping it removes only this original mode-watcher identity; the common
/// AppOps registry and its ActivityManager Handler stay owned by AppOps.
pub struct AppOpsRunAnyInBackgroundRegistration {
    watcher: Arc<AppStateTrackerModeWatcher>,
}

impl Drop for AppOpsRunAnyInBackgroundRegistration {
    fn drop(&mut self) {
        self.watcher
            .authority
            .stop_watching_mode(self.watcher.watcher_id);
        let mut state = lock_app_state_tracker_mode_watcher(&self.watcher.state);
        state.observer = None;
        state.callback = None;
    }
}

/// Narrow AppOps-owned projection for the original AppStateTracker RUN_ANY input path.
///
/// It exposes no generic mode-watch API: the operation, caller identity, dispatch queue, and
/// registration identity are fixed to the one `AppStateTrackerImpl` consumer.
#[derive(Clone)]
pub struct NativeAppOpsAppStateTrackerProjection {
    service: NativeAppOpsService,
    lifecycle: Arc<Mutex<AppOpsSystemServerLifecycle>>,
    shutdown: Arc<AtomicBool>,
    watcher: Arc<AppStateTrackerModeWatcher>,
}

/// Actual failures of the original tracker AppOps calls and Alarm's watcher registration.
/// Native lifecycle diagnostics are not RemoteException or an allowed-mode fallback.
#[derive(Debug)]
pub enum AppStateTrackerAppOpsFailure {
    /// Existing Native lifecycle or representation diagnostic, retained without class inference.
    Diagnostic(String),
    /// Original AppOps authority failure, including any actual Binder exception reference.
    Authority(AppOpsBinderError),
}
impl std::fmt::Display for AppStateTrackerAppOpsFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Diagnostic(message) => formatter.write_str(message),
            Self::Authority(error) => std::fmt::Display::fmt(error, formatter) }
    }
}
impl std::error::Error for AppStateTrackerAppOpsFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Authority(error) => Some(error), _ => None }
    }
}
impl AppStateTrackerAppOpsFailure {
    /// Original AppOpsWatcher catches checked RemoteException only.
    pub fn is_remote_exception(&self) -> bool {
        matches!(self, Self::Authority(AppOpsBinderError::Thrown(status))
            if status.is_remote_transport_failure() && status.local_exception().is_none())
    }
    /// Preserves the producer's original captured exception where supplied. An erased Native
    /// diagnostic remains opaque; it does not acquire a guessed Java Throwable class/stack.
    pub fn into_callback_failure(self) -> native_framework::native_handler_runtime::CallbackFailure {
        match self {
            Self::Authority(error) =>
                native_framework::native_binder_death::failure::status_to_callback_failure(super::authority_status(error)),
            error => native_framework::native_handler_runtime::CallbackFailure::new(error),
        }
    }
}

impl NativeAppOpsAppStateTrackerProjection {
    fn lifecycle_guard(&self) -> Result<MutexGuard<'_, AppOpsSystemServerLifecycle>, String> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        let lifecycle = lock_lifecycle(&self.lifecycle)?;
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        // AppStateTracker is started from DeviceIdle's phase-500 callback.  AOSP has already
        // published AppOps there, but AppOps' later `systemReady` work is not a prerequisite for
        // this watcher or initial package-op query.
        if !lifecycle.published {
            return Err("AppStateTracker requires published AppOps service".to_owned());
        }
        Ok(lifecycle)
    }

    fn system_server_caller(&self) -> AppOpsBinderCaller {
        AppOpsBinderCaller {
            uid: SYSTEM_UID,
            pid: self.service.inner.service_pid,
            service_pid: self.service.inner.service_pid,
        }
    }

    /// Registers AppStateTracker's exact `startWatchingMode(OP_RUN_ANY_IN_BACKGROUND, null, …)`
    /// watcher in the single AppOps mode-watcher registry.
    pub fn register_run_any_in_background_observer(
        &self,
        observer: Arc<dyn AppOpsRunAnyInBackgroundObserver>,
    ) -> Result<AppOpsRunAnyInBackgroundRegistration, AppStateTrackerAppOpsFailure> {
        let _lifecycle = self.lifecycle_guard().map_err(AppStateTrackerAppOpsFailure::Diagnostic)?;
        let mut state = lock_app_state_tracker_mode_watcher(&self.watcher.state);
        if state.observer.is_some()
            || self
                .watcher
                .authority
                .contains_mode_watcher(self.watcher.watcher_id)
        {
            return Err(AppStateTrackerAppOpsFailure::Diagnostic("AppStateTracker AppOps mode watcher was registered more than once".to_owned()));
        }
        let callback: Arc<dyn AppOpsModeWatcherCallback> =
            Arc::new(AppStateTrackerModeWatcherCallback(observer.clone()));
        let inserted = self
            .watcher
            .authority
            .start_watching_mode_after_validation(
                self.system_server_caller(),
                self.watcher.watcher_id,
                OP_RUN_ANY_IN_BACKGROUND,
                None,
                false,
                0,
                callback.clone(),
            )
            .map_err(AppStateTrackerAppOpsFailure::Authority)?;
        if !inserted {
            return Err(AppStateTrackerAppOpsFailure::Diagnostic("AppStateTracker AppOps mode watcher identity already existed".to_owned()));
        }
        state.observer = Some(observer);
        state.callback = Some(callback);
        Ok(AppOpsRunAnyInBackgroundRegistration {
            watcher: self.watcher.clone(),
        })
    }

    /// Performs the original initial `getPackagesForOps([OP_RUN_ANY_IN_BACKGROUND])` query.
    ///
    /// `None` is the API-34 nullable result.  Entries retain their raw mode and caller-visible
    /// order; AppStateTracker alone applies its original restricted-set update.
    pub fn get_run_any_in_background_packages(
        &self,
    ) -> Result<Option<Vec<AppOpsRunAnyInBackgroundPackage>>, AppStateTrackerAppOpsFailure> {
        let _lifecycle = self.lifecycle_guard().map_err(AppStateTrackerAppOpsFailure::Diagnostic)?;
        let snapshots = self
            .service
            .inner
            .authority
            .get_packages_for_ops(
                self.system_server_caller(),
                Some(vec![OP_RUN_ANY_IN_BACKGROUND as u32]),
            )
            .map_err(AppStateTrackerAppOpsFailure::Authority)?;
        let Some(snapshots) = snapshots else {
            return Ok(None);
        };
        let mut packages = Vec::new();
        for snapshot in snapshots {
            let uid = i32::try_from(snapshot.uid).map_err(|_| {
                AppStateTrackerAppOpsFailure::Diagnostic(format!(
                    "AppOps returned UID {} outside Android's signed range",
                    snapshot.uid
                ))
            })?;
            let package_name = snapshot.package_name.ok_or_else(|| {
                AppStateTrackerAppOpsFailure::Diagnostic(
                    "getPackagesForOps returned a UID-only AppOps entry for AppStateTracker".to_owned(),
                )
            })?;
            for operation in snapshot.operations {
                if operation.code != OP_RUN_ANY_IN_BACKGROUND as u32 {
                    continue;
                }
                packages.push(AppOpsRunAnyInBackgroundPackage {
                    uid,
                    package_name: package_name.clone(),
                    mode: operation.mode,
                });
            }
        }
        Ok(Some(packages))
    }

    /// Performs the original `IAppOpsService.checkOperation` for one watcher payload.
    ///
    /// The nullable package name is forwarded unchanged.  In particular, an AppOps UID-wide
    /// callback stays a UID-wide check instead of being guessed from Package state.
    pub fn check_run_any_in_background(
        &self,
        uid: i32,
        package_name: Option<&str>,
    ) -> Result<i32, AppStateTrackerAppOpsFailure> {
        let _lifecycle = self.lifecycle_guard().map_err(AppStateTrackerAppOpsFailure::Diagnostic)?;
        let uid = u32::try_from(uid)
            .map_err(|_| AppStateTrackerAppOpsFailure::Diagnostic(format!("invalid AppStateTracker AppOps callback UID {uid}")))?;
        self.service
            .inner
            .authority
            .check_operation(
                self.system_server_caller(),
                OP_RUN_ANY_IN_BACKGROUND as u32,
                &AppOpsBinderTarget {
                    uid,
                    package_name: package_name.map(str::to_owned),
                    attribution_tag: None,
                },
                false,
            )
            .map_err(AppStateTrackerAppOpsFailure::Authority)
    }
}

/// AlarmManager's original nullable `IAppOpsCallback.opChanged` payload. AppOps performs
/// watcher selection and dispatch on its existing AMS Handler; Alarm owns the permission change.
pub trait AppOpsExactAlarmObserver: Send + Sync {
    /// Delivers the signed UID and nullable package name without altering AppOps identity.
    fn on_exact_alarm_op_changed(&self, uid: i32, package_name: Option<&str>) -> binder::Result<()>;
}

struct AlarmModeWatcherCallback(Arc<dyn AppOpsExactAlarmObserver>);

impl AppOpsModeWatcherCallback for AlarmModeWatcherCallback {
    fn op_changed(&self, op: u32, uid: i32, package_name: Option<&str>) -> binder::Result<()> {
        if op != OP_SCHEDULE_EXACT_ALARM as u32 {
            return Err(binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE,
                Some(format!("Alarm AppOps watcher received operation {op}")),
            ));
        }
        self.0.on_exact_alarm_op_changed(uid, package_name)
    }
}

#[derive(Default)]
struct AlarmModeWatcherState {
    callback: Option<Arc<dyn AppOpsModeWatcherCallback>>,
}

struct AlarmModeWatcher {
    authority: Arc<AppOpsBinderAuthority>,
    watcher_id: u64,
    state: Mutex<AlarmModeWatcherState>,
}

/// The one process-lifetime exact-alarm watcher, retained by Alarm's phase-500 lifecycle owner.
pub struct AppOpsExactAlarmRegistration {
    watcher: Arc<AlarmModeWatcher>,
}

impl Drop for AppOpsExactAlarmRegistration {
    fn drop(&mut self) {
        self.watcher.authority.stop_watching_mode(self.watcher.watcher_id);
        let mut state = self.watcher.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        state.callback = None;
    }
}

/// Narrow AppOps-owned view for AlarmManager's phase-500 exact-alarm path.
#[derive(Clone)]
pub struct NativeAppOpsAlarmProjection {
    service: NativeAppOpsService,
    lifecycle: Arc<Mutex<AppOpsSystemServerLifecycle>>,
    shutdown: Arc<AtomicBool>,
    watcher: Arc<AlarmModeWatcher>,
}

impl NativeAppOpsAlarmProjection {
    fn lifecycle_guard(&self) -> Result<MutexGuard<'_, AppOpsSystemServerLifecycle>, String> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        let lifecycle = lock_lifecycle(&self.lifecycle)?;
        if !lifecycle.published {
            return Err("Alarm requires published AppOps service".to_owned());
        }
        Ok(lifecycle)
    }

    fn system_server_caller(&self) -> AppOpsBinderCaller {
        AppOpsBinderCaller {
            uid: SYSTEM_UID,
            pid: self.service.inner.service_pid,
            service_pid: self.service.inner.service_pid,
        }
    }

    /// Installs `startWatchingMode(OP_SCHEDULE_EXACT_ALARM, null, callback)` once, without
    /// inventing another queue or watcher authority. A second registration is an error.
    pub fn register_exact_alarm_observer(
        &self,
        observer: Arc<dyn AppOpsExactAlarmObserver>,
    ) -> Result<AppOpsExactAlarmRegistration, AppStateTrackerAppOpsFailure> {
        let _lifecycle = self.lifecycle_guard().map_err(AppStateTrackerAppOpsFailure::Diagnostic)?;
        let mut state = self.watcher.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.callback.is_some()
            || self.watcher.authority.contains_mode_watcher(self.watcher.watcher_id)
        {
            return Err(AppStateTrackerAppOpsFailure::Diagnostic("Alarm AppOps mode watcher was registered more than once".to_owned()));
        }
        let callback: Arc<dyn AppOpsModeWatcherCallback> =
            Arc::new(AlarmModeWatcherCallback(observer));
        let inserted = self.watcher.authority.start_watching_mode_after_validation(
            self.system_server_caller(), self.watcher.watcher_id,
            OP_SCHEDULE_EXACT_ALARM, None, false, 0, callback.clone(),
        ).map_err(AppStateTrackerAppOpsFailure::Authority)?;
        if !inserted {
            return Err(AppStateTrackerAppOpsFailure::Diagnostic("Alarm AppOps mode watcher identity already existed".to_owned()));
        }
        state.callback = Some(callback);
        Ok(AppOpsExactAlarmRegistration { watcher: self.watcher.clone() })
    }

    /// Exact `AppOpsManager.opToDefaultMode(OP_SCHEDULE_EXACT_ALARM)` catalog lookup.
    pub fn default_exact_alarm_mode(&self) -> Result<i32, String> {
        let _lifecycle = self.lifecycle_guard()?;
        self.service.inner.authority
            .permission_policy_op_metadata(OP_SCHEDULE_EXACT_ALARM as u32)
            .map(|(_, default_mode)| default_mode)
            .map_err(|error| error.to_string())
    }

    /// `AppOpsManager.checkOpNoThrow`: ordinary checkOperation, including its foreground-to-
    /// allowed normalization. Preserve the callback's nullable package name and signed UID.
    pub fn check_exact_alarm_mode(&self, uid: i32, package_name: Option<&str>) -> Result<i32, String> {
        let _lifecycle = self.lifecycle_guard()?;
        let uid = u32::try_from(uid)
            .map_err(|_| format!("invalid Alarm AppOps callback UID {uid}"))?;
        let mode = self.service.inner.authority.check_operation(
            self.system_server_caller(), OP_SCHEDULE_EXACT_ALARM as u32,
            &AppOpsBinderTarget {
                uid,
                package_name: package_name.map(str::to_owned),
                attribution_tag: None,
            },
            false,
        ).map_err(|error| error.to_string())?;
        Ok(if mode == 4 { MODE_ALLOWED } else { mode })
    }
}

struct PermissionPolicyModeWatcherCallback(Arc<dyn PermissionPolicyAppOpsObserver>);

impl AppOpsModeWatcherCallback for PermissionPolicyModeWatcherCallback {
    fn op_changed(&self, op: u32, uid: i32, package_name: Option<&str>) -> binder::Result<()> {
        let op = op as i32;
        // ModeWatchers owns the callback payload. Preserve its signed Android UID exactly,
        // including UID_ANY; PermissionPolicy owns sentinel interpretation and rejection.
        self.0.on_app_op_changed(op, uid, package_name).map_err(|error|
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(error)))
    }
}

struct PermissionPolicyAuthorityIdentity;

#[derive(Default)]
struct PermissionPolicyCanonicalWatcherState {
    observer: Option<Arc<dyn PermissionPolicyAppOpsObserver>>,
    callback: Option<Arc<dyn AppOpsModeWatcherCallback>>,
}

struct PermissionPolicyCanonicalWatcher {
    authority: Arc<AppOpsBinderAuthority>,
    watcher_id: u64,
    authority_identity: Arc<PermissionPolicyAuthorityIdentity>,
    state: Mutex<PermissionPolicyCanonicalWatcherState>,
}

impl PermissionPolicyCanonicalWatcher {
    fn require_registered(&self) -> Result<u64, String> {
        if lock_permission_policy_watcher(&self.state)
            .observer
            .is_none()
        {
            return Err(
                "PermissionPolicy AppOps mutation requires its canonical mode observer registration"
                    .to_owned(),
            );
        }
        if !self.authority.contains_mode_watcher(self.watcher_id) {
            return Err(
                "PermissionPolicy canonical AppOps mode observer was removed before owner teardown"
                    .to_owned(),
            );
        }
        Ok(self.watcher_id)
    }
}

impl Drop for PermissionPolicyCanonicalWatcher {
    fn drop(&mut self) {
        if lock_permission_policy_watcher(&self.state)
            .observer
            .is_some()
        {
            self.authority.stop_watching_mode(self.watcher_id);
        }
    }
}

/// Narrow AppOps-owned projection used by API-34 PermissionPolicyService.
///
/// It retains no Permission or Package state. Mapping/default/switch values come from AppOps'
/// catalog; raw checks and package-mode writes revalidate through the one Binder authority;
/// observer delivery uses the existing ModeWatchers registry and AMS Handler.
#[derive(Clone)]
pub struct NativeAppOpsPermissionPolicyProjection {
    service: NativeAppOpsService,
    internal: NativeAppOpsInternalAdapter,
    lifecycle: Arc<Mutex<AppOpsSystemServerLifecycle>>,
    shutdown: Arc<AtomicBool>,
    canonical_watcher: Arc<PermissionPolicyCanonicalWatcher>,
}

impl NativeAppOpsPermissionPolicyProjection {
    fn lifecycle_guard(&self) -> Result<MutexGuard<'_, AppOpsSystemServerLifecycle>, String> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        let lifecycle = lock_lifecycle(&self.lifecycle)?;
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        if !lifecycle.published {
            return Err("PermissionPolicy requires published AppOps service".to_owned());
        }
        Ok(lifecycle)
    }

    fn metadata(&self, code: u32) -> Result<AppOpsPermissionPolicyOp, String> {
        let (switch_code, default_mode) = self
            .service
            .inner
            .authority
            .permission_policy_op_metadata(code)
            .map_err(|error| error.to_string())?;
        Ok(AppOpsPermissionPolicyOp {
            requested_code: code,
            switch_code,
            default_mode,
            authority_identity: self.canonical_watcher.authority_identity.clone(),
        })
    }

    fn validate_metadata(&self, op: &AppOpsPermissionPolicyOp) -> Result<(), String> {
        if !Arc::ptr_eq(
            &op.authority_identity,
            &self.canonical_watcher.authority_identity,
        ) {
            return Err("AppOps PermissionPolicy metadata belongs to another authority".to_owned());
        }
        let current = self.metadata(op.requested_code)?;
        if current.requested_code != op.requested_code
            || current.switch_code != op.switch_code
            || current.default_mode != op.default_mode
        {
            return Err("stale AppOps PermissionPolicy operation metadata".to_owned());
        }
        Ok(())
    }

    /// AppOpsManager.permissionToOpCode plus switch/default metadata from one catalog snapshot.
    pub fn permission_op(
        &self,
        permission_name: &str,
    ) -> Result<Option<AppOpsPermissionPolicyOp>, String> {
        let _lifecycle = self.lifecycle_guard()?;
        let code = native_framework::native_appops_framework_client::permission_to_op_code(Some(permission_name))
            .map_err(binder_error)?;
        if code == OP_NONE { Ok(None) } else { self.metadata(code as u32).map(Some) }
    }

    /// Returns switch/default metadata for one explicit operation selected by PermissionPolicy.
    /// Soft-restriction permission-to-extra-op policy remains outside AppOps.
    pub fn op_metadata(&self, code: u32) -> Result<AppOpsPermissionPolicyOp, String> {
        let _lifecycle = self.lifecycle_guard()?;
        self.metadata(code)
    }

    /// API-34 `unsafeCheckOpRaw(NoThrow)` through current Package verification and AppOps state.
    pub fn check_op_raw(&self, code: u32, uid: u32, package_name: &str) -> Result<i32, String> {
        let _lifecycle = self.lifecycle_guard()?;
        let caller = AppOpsBinderCaller {
            uid: SYSTEM_UID,
            pid: self.service.inner.service_pid,
            service_pid: self.service.inner.service_pid,
        };
        self.service
            .inner
            .authority
            .check_operation(
                caller,
                code,
                &AppOpsBinderTarget {
                    uid,
                    package_name: Some(package_name.to_owned()),
                    attribution_tag: None,
                },
                true,
            )
            .map_err(|error| error.to_string())
    }

    /// Adds one requested operation to PermissionPolicy's single canonical ModeCallback.
    ///
    /// Repeated requested or switch-alias operations are deduplicated by the existing AppOps
    /// registry. Every call must supply the exact same observer allocation as the first call.
    /// OP_NONE retains the canonical callback without adding an op index. It is not a new
    /// global subscription; the first callback's notification selection survives later calls.
    pub fn watch_mode_change(
        &self,
        requested_op: i32,
        observer: Arc<dyn PermissionPolicyAppOpsObserver>,
    ) -> Result<(), String> {
        let _lifecycle = self.lifecycle_guard()?;
        if requested_op != -1 {
            let code = u32::try_from(requested_op)
                .map_err(|_| format!("invalid watched PermissionPolicy operation {requested_op}"))?;
            self.metadata(code)?;
        }
        let mut watcher_state = lock_permission_policy_watcher(&self.canonical_watcher.state);
        let first_registration = watcher_state.observer.is_none();
        let callback = match (&watcher_state.observer, &watcher_state.callback) {
            (Some(canonical_observer), Some(callback)) => {
                let canonical_data = Arc::as_ptr(canonical_observer) as *const ();
                let supplied_data = Arc::as_ptr(&observer) as *const ();
                if canonical_data != supplied_data {
                    return Err(
                        "PermissionPolicy attempted to replace its canonical AppOps mode observer"
                            .to_owned(),
                    );
                }
                if !self
                    .canonical_watcher
                    .authority
                    .contains_mode_watcher(self.canonical_watcher.watcher_id)
                {
                    return Err(
                        "PermissionPolicy canonical AppOps mode observer is no longer registered"
                            .to_owned(),
                    );
                }
                callback.clone()
            }
            (None, None) => Arc::new(PermissionPolicyModeWatcherCallback(observer.clone()))
                as Arc<dyn AppOpsModeWatcherCallback>,
            _ => {
                return Err(
                    "PermissionPolicy canonical AppOps watcher state is inconsistent".to_owned(),
                )
            }
        };
        let caller = AppOpsBinderCaller {
            uid: SYSTEM_UID,
            pid: self.service.inner.service_pid,
            service_pid: self.service.inner.service_pid,
        };
        let inserted_identity = self
            .canonical_watcher
            .authority
            .start_watching_mode_after_validation(
                caller,
                self.canonical_watcher.watcher_id,
                requested_op,
                None,
                false,
                0,
                callback.clone(),
            )
            .map_err(|error| error.to_string())?;
        if inserted_identity != first_registration {
            if inserted_identity {
                self.canonical_watcher
                    .authority
                    .stop_watching_mode(self.canonical_watcher.watcher_id);
            }
            return Err(
                "PermissionPolicy canonical AppOps watcher registry identity changed unexpectedly"
                    .to_owned(),
            );
        }
        if first_registration {
            watcher_state.observer = Some(observer);
            watcher_state.callback = Some(callback);
        }
        Ok(())
    }

    /// PermissionPolicy UID mutation with automatic exclusion of its canonical observer.
    pub fn set_uid_mode(
        &self,
        op: &AppOpsPermissionPolicyOp,
        uid: u32,
        mode: i32,
    ) -> Result<bool, String> {
        let watcher_id = self.canonical_watcher.require_registered()?;
        self.validate_metadata(op)?;
        self.internal.set_uid_mode_from_permission_policy(
            op.requested_code,
            uid,
            mode,
            Some(watcher_id),
        )
    }

    /// PermissionPolicy package mutation with live Package verification and automatic exclusion
    /// of its canonical observer.
    pub fn set_package_mode(
        &self,
        op: &AppOpsPermissionPolicyOp,
        uid: u32,
        package_name: &str,
        mode: i32,
    ) -> Result<bool, String> {
        let watcher_id = self.canonical_watcher.require_registered()?;
        self.validate_metadata(op)?;
        self.internal.set_mode_from_permission_policy(
            op.requested_code,
            uid,
            package_name,
            mode,
            Some(watcher_id),
        )
    }
}

/// Original AppOpsService.publish receiver retained by AMS's Lifecycle.
pub struct NativeAppOpsPublication {
    binder: SpIBinder,
    internal: NativeAppOpsInternalAdapter,
    local: NativeAppOpsLocalAdapter,
}
impl NativeAppOpsPublication {
    /// Registers Binder, LocalService, then LocalManager in AOSP order. A later failure
    /// does not undo an earlier successful registration or mark full publication complete.
    pub fn publish(&self) -> Result<(), String> {
        native_framework::native_framework_service_manager::add_service(super::APP_OPS_SERVICE_NAME,
            self.binder.clone()).map_err(|error| error.to_string())?;
        super::local_services::publish_internal(self.internal.clone())?;
        super::local_services::publish_local(self.local.clone())?;
        lock_lifecycle(&self.internal.lifecycle)?.published = true;
        Ok(())
    }
}

/// Process-local `AppOpsManagerLocal` projection.
///
/// `AppOpsService.publish()` registers this direct manager at the same point as the public
/// Binder and `AppOpsManagerInternal`.  It reads the one UID-state tracker rather than copying a
/// foreground cache, and it creates neither a Handler nor an execution context.
#[derive(Clone)]
pub struct NativeAppOpsLocalAdapter {
    service: NativeAppOpsService,
}

impl NativeAppOpsLocalAdapter {
    /// Mirrors `AppOpsManagerLocal.isUidInForeground` from the current AppOps UID-state tracker.
    /// The original object needs neither a separate readiness check nor a lifecycle mutex.
    pub fn is_uid_in_foreground(&self, uid: u32) -> bool {
        self.service.inner.authority.is_uid_in_foreground(uid)
    }
}

impl NativeAppOpsInternalAdapter {
    fn internal_lifecycle_guard(
        &self,
    ) -> Result<MutexGuard<'_, AppOpsSystemServerLifecycle>, String> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        let lifecycle = lock_lifecycle(&self.lifecycle)?;
        if self.shutdown.load(Ordering::Acquire) {
            return Err("AppOps shutdown has begun".to_owned());
        }
        if !lifecycle.published {
            return Err("AppOpsManagerInternal requires published AppOps service".to_owned());
        }
        Ok(lifecycle)
    }

    /// Replaces the API-34 device/profile-owner UID map through the original LocalService path.
    pub fn set_device_and_profile_owners(&self, owners: BTreeMap<u32, u32>) -> Result<(), String> {
        let _lifecycle = self.internal_lifecycle_guard()?;
        self.service
            .inner
            .authority
            .set_device_and_profile_owners(owners);
        Ok(())
    }

    /// Applies the original AppWidget UID batch.  Package names are intentionally accepted only
    /// as the API-34 caller's map values: UidStateTracker keys its pending visibility by UID and
    /// must not retain a parallel AppOps package map.
    pub fn update_app_widget_visibility(
        &self,
        uid_package_names: &BTreeMap<u32, String>,
        visible: bool,
    ) -> Result<(), String> {
        // Original AppOpsService.updateAppWidgetVisibility synchronizes the entire batch
        // on the service, including an empty map. The Native lifecycle storage mutex is
        // neither that monitor nor safe to hold across reentrant owner callbacks.
        let monitor = self.service.inner.authority.service_monitor();
        let _service = monitor.enter();
        for uid in uid_package_names.keys() {
            self.service.update_app_widget_visibility(*uid, visible)?;
        }
        Ok(())
    }

    /// Calls `setUidModeFromPermissionPolicy` without Permission's ordinary REVOKED_COMPAT
    /// update and suppresses only the supplied registered PermissionPolicy watcher ID.
    pub(crate) fn set_uid_mode_from_permission_policy(
        &self,
        code: u32,
        uid: u32,
        mode: i32,
        watcher_to_ignore: Option<u64>,
    ) -> Result<bool, String> {
        let _lifecycle = self.internal_lifecycle_guard()?;
        self.service
            .inner
            .authority
            .set_uid_mode_from_permission_policy(code, uid, mode, watcher_to_ignore)
            .map_err(|error| error.to_string())
    }

    /// Calls `setModeFromPermissionPolicy` with API-34 Package validation, watcher suppression,
    /// started-operation updates, and the synchronous nullable Storage notification retained by
    /// AppOps rather than PermissionPolicy.
    pub(crate) fn set_mode_from_permission_policy(
        &self,
        code: u32,
        uid: u32,
        package_name: &str,
        mode: i32,
        watcher_to_ignore: Option<u64>,
    ) -> Result<bool, String> {
        let _lifecycle = self.internal_lifecycle_guard()?;
        self.service
            .inner
            .authority
            .set_mode_from_permission_policy(code, uid, package_name, mode, watcher_to_ignore)
            .map_err(|error| error.to_string())
    }

    /// Applies one global restriction. A dead remote token is the same silent no-op as the Java
    /// `ClientGlobalRestrictionState` constructor's caught `RemoteException`.
    pub fn set_global_restriction(
        &self,
        code: u32,
        restricted: bool,
        token: &SpIBinder,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // A direct LocalServices call can still carry a remote Binder identity. Retaining
        // this adapter is not a substitute for AppOpsManagerInternalImpl's original gate.
        if binder::ThreadState::get_calling_pid() != std::process::id() as i32 {
            return Err(super::security("Only the system can set global restrictions").into());
        }
        NativeAppOpsServiceInner::apply_global_restriction(
            &self.service.inner,
            token,
            code,
            restricted,
        )
    }

    /// Counts matching user and global restriction tokens before package bypass, as consumed by
    /// ATMS camera launch policy.
    pub fn restriction_count(
        &self,
        code: u32,
        user_id: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
    ) -> Result<usize, String> {
        let _lifecycle = self.internal_lifecycle_guard()?;
        self.service
            .inner
            .authority
            .restriction_count(code, user_id, package_name, attribution_tag)
            .map_err(|error| error.to_string())
    }
}

/// Package-local observer hooks into the retained AppOps service/death registry.
///
/// Original callbacks can run during systemReady, as soon as registered or submitted. Their
/// AppOps monitor is held by the operation owner, not an additional lifecycle/readiness mutex.
#[derive(Clone)]
pub struct NativeAppOpsPackageAdapter {
    service: NativeAppOpsService,
}

impl NativeAppOpsPackageAdapter {
    /// Same AppOps update receiver body for framework delivery and boot recovery submissions.
    /// The caller performs the original Intent extraction before dispatching here.
    pub fn package_update_received(&self, action: &str, package_name: &str, uid: u32)
        -> Result<usize, String> {
        self.service.package_update_received(action, package_name, uid)
    }

    /// Reconciles attribution tags after package replacement.
    pub fn package_replaced(
        &self,
        uid: u32,
        package_name: &str,
        live_attribution_tags: &BTreeSet<Option<String>>,
        inherit_from: &BTreeMap<String, String>,
    ) -> Result<usize, String> {
        self.service
            .package_replaced(uid, package_name, live_attribution_tags, inherit_from)
    }

    /// Adds one concrete user/package state and optional sampling candidate.
    pub fn package_added(
        &self,
        uid: u32,
        package_name: &str,
        is_sampling_target: bool,
    ) -> Result<bool, String> {
        self.service
            .package_added(uid, package_name, is_sampling_target)
    }

    /// Removes one concrete user/package state after Package commits removal.
    pub fn package_removed(&self, uid: u32, package_name: &str) -> Result<usize, String> {
        self.service.package_removed(uid, package_name)
    }

    /// Invalidates suspension-sensitive AppOps state for changed packages.
    pub fn packages_suspension_changed(
        &self,
        changed_uids: Option<&[i32]>,
        changed_packages: Option<&[Option<String>]>,
    ) -> Result<usize, String> {
        self.service.packages_suspension_changed(changed_uids, changed_packages)
    }

    /// Adds a newly installed runtime-message sampling target.
    pub fn sampling_target_package_added(&self, package_name: &str) -> Result<(), String> {
        self.service.sampling_target_package_added(package_name)
    }
}

/// User-owned restriction/removal effects backed by one stable local Binder token.
#[derive(Clone)]
pub struct NativeAppOpsUserAdapter {
    service: NativeAppOpsService,
    restriction_token: SpIBinder,
}

impl UserAppOpsEffects for NativeAppOpsUserAdapter {
    fn set_user_restrictions(
        &self,
        user_id: i32,
        restrictions: &BTreeSet<String>,
    ) -> Result<(), String> {
        let restrictions = restrictions.iter().cloned().collect::<Vec<_>>();
        self.service
            .r#setUserRestrictions(&restrictions, &self.restriction_token, user_id)
            .map_err(binder_error)
    }

    fn remove_user(&self, user_id: i32) -> Result<(), String> {
        let user_id = u32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} must be non-negative"))?;
        self.service.user_removed(user_id).map(|_| ())
    }
}

/// Permission-local AppOps path used by PermissionChecker and auto-revoke APIs.
#[derive(Clone)]
pub struct NativeAppOpsPermissionAdapter(NativeAppOpsService, Arc<AppOpsBinderAuthority>,
    native_framework::native_service_context_client::ServiceContext);

impl NativeAppOpsPermissionAdapter {
    fn target(
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
    ) -> Result<AidlTarget, String> {
        Ok(AidlTarget {
            r#uid: i32::try_from(uid)
                .map_err(|_| format!("Android UID {uid} exceeds the signed Binder range"))?,
            r#packageName: Some(package_name.to_owned()),
            r#attributionTag: attribution_tag.map(str::to_owned),
        })
    }

    fn check_target(&self, code: i32, target: &AidlTarget, raw: bool) -> binder::Result<i32> {
        self.0.r#checkOperation(code, target, raw)
    }

    fn check_permission_request(
        &self,
        request: &PermissionCheckerAppOpRequest<'_>,
        target: &AidlTarget,
    ) -> Result<i32, CheckerFailure> {
        if request.self_access {
            return self.check_target(request.op, target, true).map_err(checker_status_failure);
        }
        let proxy_uid = request
            .proxy_uid
            .ok_or_else(|| checker_native("PermissionChecker raw check has no proxy UID"))?;
        let proxy_package_name = request
            .proxy_package_name
            .as_deref()
            .ok_or_else(|| checker_native("PermissionChecker raw check has no proxy package name"))?;
        let proxy = Self::target(proxy_uid, proxy_package_name, None).map_err(checker_native)?;
        let proxy_mode = self.check_target(request.op, &proxy, true).map_err(checker_status_failure)?;
        if proxy_mode == MODE_ALLOWED {
            self.check_target(request.op, target, true).map_err(checker_status_failure)
        } else {
            Ok(proxy_mode)
        }
    }

    fn perform_data_delivery(
        &self,
        request: &PermissionCheckerAppOpRequest<'_>,
        target: &AidlTarget,
    ) -> Result<i32, CheckerFailure> {
        // This Context view was issued by the original system ContextImpl during
        // production composition. It selects that SAME Context's cached manager.
        #[cfg(target_os = "android")]
        let manager = unsafe {
            native_framework::native_activity_thread_runtime::NativeContextAppOpsManager::from_services(&self.2)
        }.map_err(|error| match error {
            native_framework::native_activity_thread_runtime::NativeAppOpsConstructionError::Framework(error) =>
                checker_status_failure(error),
            native_framework::native_activity_thread_runtime::NativeAppOpsConstructionError::Pending(reason) =>
                checker_native(reason),
        })?.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let attributed = request.attributed_op != OP_NONE && request.attributed_op != request.op;
        let operation = if attributed {
            request.attributed_op
        } else {
            request.op
        };
        let checked_mode = if attributed {
            let mode = self.check_target(request.op, target, false).map_err(checker_status_failure)?;
            if mode == MODE_ERRORED {
                return Ok(mode);
            }
            mode
        } else {
            MODE_ALLOWED
        };
        let message = request.message.as_deref();
        let operation_mode = if request.self_access {
            let call = if request.start_data_delivery {
                let token = request.chain_start_token.as_ref().ok_or_else(
                    native_framework::native_throwable_sdk::null_pointer_failure)?;
                #[cfg(target_os = "android")]
                let started = manager.start_op_no_throw_with_token(token, operation,
                    target.r#uid, target.r#packageName.as_deref(), false,
                    target.r#attributionTag.as_deref(), message,
                    request.proxy_attribution_flags, request.attribution_chain_id);
                #[cfg(not(target_os = "android"))]
                let started =
                self.0
                    .r#startOperation(
                        token,
                        operation,
                        target,
                        false,
                        false,
                        message,
                        true,
                        request.proxy_attribution_flags,
                        request.attribution_chain_id,
                    )
                    .map(|result| result.r#mode);
                started
            } else {
                #[cfg(target_os = "android")]
                let noted = manager.note_op_no_throw(operation, target.r#uid,
                    target.r#packageName.as_deref(), target.r#attributionTag.as_deref(), message);
                #[cfg(not(target_os = "android"))]
                let noted = self.0.r#noteOperation(operation, target, false, message, true)
                    .map(|result| result.r#mode);
                noted
            };
            match call {
                Ok(mode) => mode,
                Err(error) if error.exception_code() == ExceptionCode::SECURITY => {
                    // Original Slog.w runs before either proxy fallback. Its source
                    // is this SAME AttributionSource object, not resolved target fields.
                    checker_datasource_warning(request.source, request.op)?;
                    #[cfg(not(target_os = "android"))]
                    let source_fields = request.source.to_wire();
                    #[cfg(not(target_os = "android"))]
                    let source = &source_fields;
                    if request.start_data_delivery {
                        let token = request.chain_start_token.as_ref().ok_or_else(
                            native_framework::native_throwable_sdk::null_pointer_failure)?;
                        #[cfg(target_os = "android")]
                        let started = manager.start_proxy_op_no_throw(token,
                            request.attributed_op, request.source, message,
                            request.skip_proxy_operation, request.proxy_attribution_flags,
                            request.proxied_attribution_flags, request.attribution_chain_id);
                        #[cfg(not(target_os = "android"))]
                        let started =
                        self.0
                            .r#startProxyOperation(
                                token,
                                request.attributed_op,
                                source,
                                false,
                                false,
                                message,
                                true,
                                request.skip_proxy_operation,
                                request.proxy_attribution_flags,
                                request.proxied_attribution_flags,
                                request.attribution_chain_id,
                            )
                            .map(|result| result.r#mode);
                        started.map_err(checker_status_failure)?
                    } else {
                        #[cfg(target_os = "android")]
                        let noted = manager.note_proxy_op_no_throw(operation, request.source,
                            message, request.skip_proxy_operation);
                        #[cfg(not(target_os = "android"))]
                        let noted = self.0.r#noteProxyOperation(operation, source,
                            false, message, true, request.skip_proxy_operation).map(|result| result.r#mode);
                        noted.map_err(checker_status_failure)?
                    }
                }
                Err(error) => return Err(checker_status_failure(error)),
            }
        } else if request.start_data_delivery {
            #[cfg(not(target_os = "android"))]
            let source_fields = request.resolved_source.to_wire();
            #[cfg(not(target_os = "android"))]
            let source = &source_fields;
            let token = request.chain_start_token.as_ref().ok_or_else(
                native_framework::native_throwable_sdk::null_pointer_failure)?;
            #[cfg(target_os = "android")]
            let started = manager.start_proxy_op_no_throw(token, operation,
                request.resolved_source, message, request.skip_proxy_operation,
                request.proxy_attribution_flags, request.proxied_attribution_flags,
                request.attribution_chain_id);
            #[cfg(not(target_os = "android"))]
            let started =
            self.0
                .r#startProxyOperation(
                    token,
                    operation,
                    source,
                    false,
                    false,
                    message,
                    true,
                    request.skip_proxy_operation,
                    request.proxy_attribution_flags,
                    request.proxied_attribution_flags,
                    request.attribution_chain_id,
                )
                .map(|result| result.r#mode);
            started.map_err(|error| checker_proxy_failure(operation, &request.source.to_wire(), error))?
        } else {
            #[cfg(not(target_os = "android"))]
            let source_fields = request.resolved_source.to_wire();
            #[cfg(not(target_os = "android"))]
            let source = &source_fields;
            #[cfg(target_os = "android")]
            let noted = manager.note_proxy_op_no_throw(operation, request.resolved_source,
                message, request.skip_proxy_operation);
            #[cfg(not(target_os = "android"))]
            let noted = self.0.r#noteProxyOperation(operation, source,
                false, message, true, request.skip_proxy_operation).map(|result| result.r#mode);
            noted.map_err(|error| checker_proxy_failure(operation, &request.source.to_wire(), error))?
        };
        Ok(checked_mode.max(operation_mode))
    }
}

fn checker_datasource_warning(
    source: &native_framework::native_attribution_source_client::StateObject, op: i32,
) -> Result<(), CheckerFailure> {
    let mut text: Vec<u16> = "Datasource ".to_utf16_vec();
    text.extend(native_framework::native_attribution_source_client::object_to_string(source)?);
    text.extend(" protecting data with platform defined runtime permission ".encode_utf16());
    // This reached fallback's op came from the original permission-to-op owner;
    // no raw invalid request is converted to a nullable permission here.
    let permission = native_framework::native_appops_framework_metadata_client::permission_for_code(op as u32);
    text.extend(permission.unwrap_or("null").encode_utf16());
    text.extend(" while not having android.permission.UPDATE_APP_OPS_STATS".encode_utf16());
    let tag: Vec<u16> = "PermissionManagerService".to_utf16_vec();
    native_framework::native_log_println::println_buffer(
        native_framework::native_log_output::SYSTEM, 5, &tag, &text);
    Ok(())
}

// PermissionManagerService.performOpTransaction's non-self proxy catch replaces
// only SecurityException. Every other Status, including local Error/opaque CF,
// keeps the original owner and catch membership unchanged.
fn checker_proxy_failure(
    operation: i32,
    source: &framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState,
    error: binder::Status,
) -> CheckerFailure {
    if error.exception_code() != ExceptionCode::SECURITY {
        return checker_status_failure(error);
    }
    let next = source.r#next.first();
    let mut message = format!("Security exception for op {operation} with source {}:{}, {}:{}",
        source.r#uid, source.r#packageName.as_deref().unwrap_or("null"),
        next.map_or(-1, |next| next.r#uid),
        next.and_then(|next| next.r#packageName.as_deref()).unwrap_or("null"));
    if let Some(next) = next {
        let after = next.r#next.first();
        message.push_str(&format!(", {}:{}",
            after.and_then(|node| node.r#packageName.as_deref()).unwrap_or("null"),
            after.map_or(-1, |node| node.r#uid)));
    }
    message.push(':');
    message.push_str(&error.exception_message());
    // Original Java creates a new SecurityException without a cause.
    native_framework::native_throwable_sdk::security_message(Some(&message.to_utf16_vec()))
}

impl PermissionCheckerAppOps for NativeAppOpsPermissionAdapter {
    fn permission_to_op(&self, permission_name: &str) -> Result<Option<i32>, CheckerFailure> {
        native_framework::native_appops_framework_client::permission_to_op_code(Some(permission_name))
            .map(|code| (code != OP_NONE).then_some(code))
            .map_err(checker_status_failure)
    }

    fn perform_op(&self, request: &PermissionCheckerAppOpRequest<'_>) -> Result<i32, CheckerFailure> {
        let target = Self::target(
            request.uid,
            &request.package_name,
            request.attribution_tag.as_deref(),
        ).map_err(checker_native)?;
        if request.for_data_delivery {
            self.perform_data_delivery(request, &target)
        } else {
            self.check_permission_request(request, &target)
        }
    }

    fn finish_op(&self, request: &PermissionCheckerFinishRequest<'_>) -> Result<(), CheckerFailure> {
        let target = Self::target(
            request.uid,
            &request.package_name,
            request.attribution_tag.as_deref(),
        ).map_err(checker_native)?;
        if request.self_access {
            self.0
                .r#finishOperation(&request.chain_start_token, request.op, &target)
                .map_err(checker_status_failure)
        } else {
            let source_fields = request.source.to_wire();
            let source = &source_fields;
            self.0
                .r#finishProxyOperation(
                    &request.chain_start_token,
                    request.op,
                    source,
                    request.skip_proxy_operation,
                )
                .map_err(checker_status_failure)
        }
    }
}

impl PermissionAutoRevokeAppOps for NativeAppOpsPermissionAdapter {
    fn check_mode(&self, op: u32, uid: u32, package_name: &str) -> Result<i32, String> {
        // API 34 preserves the external caller for the installer-managed gate, but clears it for
        // the actual exemption lookup after Permission has authorized package visibility/access.
        let _identity =
            (op == OP_AUTO_REVOKE_PERMISSIONS_IF_UNUSED).then(BinderCallingIdentity::clear);
        let op = i32::try_from(op)
            .map_err(|_| format!("AppOps operation {op} exceeds the signed Binder range"))?;
        self.check_target(op, &Self::target(uid, package_name, None)?, false)
            .map_err(binder_error)
    }

    fn set_mode(&self, op: u32, uid: u32, package_name: &str, mode: i32) -> Result<(), String> {
        // Permission has already enforced whitelist/installer access. AOSP clears identity before
        // AppOpsManager.setMode so the mutation runs with system_server authority.
        let _identity = BinderCallingIdentity::clear();
        let op = i32::try_from(op)
            .map_err(|_| format!("AppOps operation {op} exceeds the signed Binder range"))?;
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed Binder range"))?;
        self.0
            .r#setMode(op, uid, package_name, mode)
            .map_err(binder_error)
    }
}

impl PermissionLegacyAppOps for NativeAppOpsPermissionAdapter {
    fn note_op(
        &self,
        op_name: &str,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        message: Option<&str>,
    ) -> Result<i32, String> {
        let operation = self
            .1
            .code_for_name(op_name)
            .ok_or_else(|| format!("unknown API-34 AppOps operation {op_name:?}"))?;
        let operation = i32::try_from(operation)
            .map_err(|_| format!("AppOps operation {operation} exceeds the signed Binder range"))?;
        self.0
            .r#noteOperation(
                operation,
                &Self::target(uid, package_name, attribution_tag)?,
                false,
                message,
                true,
            )
            .map(|result| result.r#mode)
            .map_err(binder_error)
    }
}

fn binder_error(error: binder::Status) -> String {
    format!("AppOps Binder adapter call failed: {error:?}")
}

fn checker_status_failure(error: binder::Status) -> CheckerFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(error)
}
fn checker_native(message: impl Into<String>) -> CheckerFailure {
    CheckerFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message.into()))
}

#[cfg(test)]
mod live_settings_tests {
    use super::*;

    #[test]
    fn app_ops_constants_parser_matches_first_equals_and_whole_string_failure() {
        let parsed = parse_comma_key_value_list(" a = 1=2,b=3,").unwrap();
        assert_eq!(parsed.get("a").map(String::as_str), Some("1=2"));
        assert_eq!(parsed.get("b").map(String::as_str), Some("3"));
        assert!(parse_comma_key_value_list("a=1,broken,b=3").is_err());
    }

    #[test]
    fn duration_setting_accepts_java_long_and_iso_duration_forms() {
        assert_eq!(parse_duration_millis("1500"), Some(1_500));
        assert_eq!(parse_duration_millis("PT1.234567S"), Some(1_234));
        assert_eq!(parse_duration_millis("p1dt2h3m4s"), Some(93_784_000));
        assert_eq!(parse_duration_millis("-PT1S"), None);
        assert_eq!(parse_duration_millis("not-a-duration"), None);
    }

    #[test]
    fn discrete_ops_parser_preserves_empty_and_rejects_one_bad_element() {
        assert_eq!(parse_discrete_ops(""), Some(BTreeSet::new()));
        assert_eq!(parse_discrete_ops("1,26"), Some(BTreeSet::from([1, 26])));
        assert_eq!(parse_discrete_ops("1, 26"), None);
    }
}
