// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemServer's narrow construction adapter for the original SyncManager owner.
//!
//! This module retains no Sync state. It only supplies the already-constructed Context,
//! Account, Package, ActivityManager, Settings and Content owners at their API-34 boundaries.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

use crate::native_account_service::NativeAccountLocalService;
use crate::native_activity_manager_service::local_service::ActivityManagerLocalService;
use native_framework::native_activity_thread_runtime::{NativeApplicationContext, NativeService,
    NativeServiceContext, NativeSystemActivityThread, NativeSystemSyncJobServiceConstructor,
    ServiceInfo};
use native_framework::native_content_runtime::{ContentObserverServiceEndpoint, NativeContentResolver};
use crate::native_content_service::sync_lifecycle::{ContentSyncManager, ContentSyncManagerConstructor,
    ContentSyncRequest, ContentSyncTarget};
use crate::native_content_service::sync_settings::{SyncConstantsDiagnostics, SyncManagerConstants,
    SyncProvisionedState, SyncSettingsContext};
use native_framework::native_content_runtime::ContentError;
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_file_writer::Error as WriterError;
use native_framework::native_handler_runtime::{CallbackFailure, Handler};
#[cfg(target_os = "android")]
use native_framework::native_package_client;
use native_monitor_client::Monitor;
use crate::sync_storage::execution::SyncExecutionOwner;
use crate::sync_storage::logger::{SyncLoggerDiagnostics, SyncLoggerOwner};
use crate::sync_storage::manager::{RetainedOwner, SyncAccountAuthority, SyncConstants,
    SyncJobSchedulerInternal,
    SyncConstructorSources, SyncLogger, SyncManager, SyncManagerConstructor, SyncProvisioned,
    SyncPackageFailure, SyncRequest, SyncResult, SyncTarget};
use crate::sync_storage::owner::SyncStatusAccess;
use crate::sync_storage::StorageError;
use crate::sync_storage::restore_sources::ContextAccountRestoreSources;
use std::path::PathBuf;
use std::sync::Arc;

fn sync_package_failure(status: binder::Status) -> SyncPackageFailure {
    // Classification remains at the original Framework Binder producer before moving its
    // status; the retained failure is passed on unchanged, not inferred from message text.
    let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
    let original = native_framework::native_binder_death::failure::status_to_callback_failure(status);
    SyncPackageFailure { original, remote }
}

/// One diagnostic sink for checked owner failures. It never converts an owner error into a
/// successful default; the original failure is returned to the caller when the owner requires it.
pub struct SystemServerSyncDiagnostics;

impl crate::native_content_service::production_adapter::ContentDiagnosticSink
    for SystemServerSyncDiagnostics
{
    fn record(&self, detail: &str) {
        native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "SyncManager", detail);
    }
}

impl SyncConstantsDiagnostics for SystemServerSyncDiagnostics {
    fn bad_constants(&self, value: Option<&str>) -> Result<(), CallbackFailure> {
        native_framework::native_log_wtf::wtf_message(
            native_framework::native_log_wtf::SYSTEM,
            "SyncManagerConfig",
            &format!("Bad constants: {}", value.unwrap_or("null")),
        )
        .map(|_| ())
        .map_err(CallbackFailure::new)
    }
}

impl SyncLoggerDiagnostics for SystemServerSyncDiagnostics {
    fn io_error(&self, message: &str, error: &WriterError) -> SyncResult<()> {
        native_framework::native_log_output::error(
            native_framework::native_log_output::SYSTEM,
            "SyncLogger",
            &format!("{message}: {error}"),
        );
        // Android's SyncLogger handles checked file I/O by logging it once and continuing;
        // this is not a successful file-write fallback and must not abort SyncManager startup.
        let _ = error;
        Ok(())
    }
}

/// Narrow trait adapters retain the concrete Arc required by the original implementations while
/// exposing only the shared SyncManager capability. No settings state is copied here.
struct SyncConstantsOwner(Arc<SyncManagerConstants>);
impl SyncConstants for SyncConstantsOwner {
    fn start(&self) -> SyncResult<()> { self.0.start() }
    fn initial_retry_seconds(&self) -> i32 { self.0.values().initial_retry_seconds }
    fn retry_increase_factor(&self) -> f32 { self.0.values().retry_increase_factor }
    fn max_retry_seconds(&self) -> i32 { self.0.values().max_retry_seconds }
    fn max_retries_with_standby_exemption(&self) -> i32 {
        self.0.values().max_retries_with_standby_exemption
    }
    fn exemption_whitelist_seconds(&self) -> i32 { self.0.values().exemption_whitelist_seconds }
}

struct SyncProvisionedOwner(Arc<SyncProvisionedState>);
impl SyncProvisioned for SyncProvisionedOwner {
    fn initialize(&self, monitor: &Monitor) -> SyncResult<()> { self.0.initialize(monitor) }
    fn is_provisioned(&self) -> bool { self.0.is_provisioned() }
}

/// Adapter over AccountManagerService's one published same-process authority. These calls do
/// not use the Binder-visible account list, whose app-visibility rules differ from SyncManager's
/// system-only singleton queries.
struct SystemServerSyncAccounts(NativeAccountLocalService);
impl SyncAccountAuthority for SystemServerSyncAccounts {
    fn validate_accounts(&self, user: u32) -> SyncResult<()> {
        self.0.validate_accounts_for_sync(user).map_err(crate::native_account_state::AccountError::into_callback_failure)
    }
    fn running_accounts(&self) -> SyncResult<Vec<(crate::native_account_state::Account, u32)>> {
        self.0.running_accounts_for_sync().map_err(crate::native_account_state::AccountError::into_callback_failure)
    }
    fn all_accounts(&self) -> SyncResult<Vec<(crate::native_account_state::Account, u32)>> {
        self.0.all_accounts_for_sync().map_err(crate::native_account_state::AccountError::into_callback_failure)
    }
    fn alive_users(&self) -> SyncResult<Vec<u32>> {
        self.0.alive_users_for_sync().map_err(crate::native_account_state::AccountError::into_callback_failure)
    }
    fn accounts_for_user(&self, user: u32, op_package: &str)
        -> SyncResult<Vec<crate::native_account_state::Account>> {
        self.0.accounts_for_sync_user(user, op_package).map_err(crate::native_account_state::AccountError::into_callback_failure)
    }
}

struct SystemServerAccountAccessCallback(Arc<dyn Fn(bool) -> SyncResult<()> + Send + Sync>);

impl crate::native_account_state::AccountAccessRequestCallback for SystemServerAccountAccessCallback {
    fn on_account_access_result(&self, granted: bool)
        -> Result<(), crate::native_account_state::AccountError> {
        (self.0)(granted).map_err(crate::native_account_state::AccountError::from_callback_failure)
    }
}

/// Live Context/Compat calls and the nullable Account local owner captured at Content's
/// constructor tail, after its original receiver registrations. No policy state is copied.
pub struct SystemServerContentSyncApiAccess {
    context: NativeApplicationContext,
    account: Option<NativeAccountLocalService>,
}

impl SystemServerContentSyncApiAccess {
    /// Retains the original constructor-tail capability without constructing SyncManager.
    pub fn new(context: NativeApplicationContext, account: Option<NativeAccountLocalService>)
        -> Self {
        Self { context, account }
    }
}

impl crate::native_content_service::ContentSyncApiAccess for SystemServerContentSyncApiAccess {
    fn enforce_permission(&self, permission: &'static str, message: &str)
        -> SyncResult<()> {
        self.context.enforce_calling_or_self_permission(permission, Some(message))
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    fn compat_change_enabled(&self, change: i64, uid: u32) -> SyncResult<bool> {
        native_framework::native_compat_changes_client::is_change_enabled_by_uid(
            change, uid as i32)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    fn has_account_access(&self,
        account: &native_framework::native_account_framework_values::Account, uid: u32)
        -> SyncResult<bool> {
        self.account.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .has_account_access(account, uid)
            .map_err(crate::native_account_state::AccountError::into_callback_failure)
    }
}

/// Borrowed composition calls at ContentService's original constructor tail. Provider
/// registration retains only its callback; Account capture executes after the two filters.
pub struct SystemServerContentConstructorTailSources<'a> {
    context: NativeApplicationContext,
    legacy: &'a crate::native_permission_manager::LegacyPermissionServices,
    account: &'a crate::native_account_service::NativeAccountSystemServerComposition,
}

impl<'a> SystemServerContentConstructorTailSources<'a> {
    /// Uses the original already-published owners without pre-reading the Account capability.
    pub fn new(context: NativeApplicationContext,
        legacy: &'a crate::native_permission_manager::LegacyPermissionServices,
        account: &'a crate::native_account_service::NativeAccountSystemServerComposition) -> Self {
        Self { context, legacy, account }
    }
}

impl crate::native_content_service::production_adapter::ContentConstructorTailSources
    for SystemServerContentConstructorTailSources<'_> {
    fn install_sync_adapter_packages_provider(&self,
        provider: Arc<dyn Fn(&str, i32) -> Result<Vec<String>, ContentError> + Send + Sync>)
        -> Result<(), ContentError> {
        self.legacy.set_default_permission_sync_adapter_provider(Some(Arc::new(
            move |authority, user| provider(authority, user as i32).map(Some)
                .map_err(|error| {
                    native_framework::native_binder_death::failure::callback_failure_to_status(
                        error.into_callback_failure())
                }),
        ))).map_err(ContentError::Operation)
    }

    fn capture_sync_api_access(&self)
        -> Result<Arc<dyn crate::native_content_service::ContentSyncApiAccess>, ContentError> {
        let account = self.account.local_service().map_err(|error|
            ContentError::Original(error.into_callback_failure()))?;
        Ok(Arc::new(SystemServerContentSyncApiAccess::new(
            self.context.clone(), Some(account))))
    }
}

/// SyncStorageEngine.reportChange reaches ContentResolver's process-shared ContentService
/// Binder cache before it examines observer cookies. Keep that IPC even with no listeners.
struct SystemServerSyncStatusAccess(
    Option<native_package_manager_internal_client::PackageManagerInternal>);
impl SyncStatusAccess for SystemServerSyncStatusAccess {
    fn adapter_package(&self, account_type: &str, authority: &str, user: i32)
        -> Result<Option<String>, StorageError> {
        native_framework::native_content_adapter::framework_sync_adapter_package_as_user(
            account_type, authority, user)
            .map_err(|status| Box::new(
                native_framework::native_binder_death::failure::status_to_callback_failure(status))
                as StorageError)
    }

    fn filter_app_access(&self, package: &str, register_uid: u32, user: i32)
        -> Result<bool, StorageError> {
        let captured = self.0.as_ref().ok_or_else(|| Box::new(
            native_throwable_sdk::null_pointer_failure()) as StorageError)?;
        captured.filter_app_access(package, register_uid as i32, user)
            .map_err(|status| Box::new(
                native_framework::native_binder_death::failure::status_to_callback_failure(status))
                as StorageError)
    }
}

// Two typed views retain one captured original PackageManagerInternal publisher. Neither
// contains a Computer snapshot, Package policy, mutable state or another LocalServices lookup.
struct SystemServerSyncPackageInternal {
    client: native_package_manager_internal_client::PackageManagerInternal,
    owner: crate::native_package_service::PackageManagerLocalServiceLease,
}

/// One lease of JobSchedulerService's original JobSchedulerInternal LocalService. The Host
/// retains no JobSet or second scheduler state; absent publication stays absent to SyncManager.
struct SystemServerJobSchedulerInternal(crate::native_job_store::JobSchedulerInternal);
impl SyncJobSchedulerInternal for SystemServerJobSchedulerInternal {
    fn system_scheduled_own_jobs(&self, namespace: &str)
        -> SyncResult<Vec<native_framework::native_job_info::JobInfo>> {
        self.0.system_scheduled_own_jobs(Some(namespace))
    }

    fn persist_stats(&self) -> SyncResult<String> {
        self.0.persist_stats()
    }
}

/// Context and already-published local owners consumed by SyncManager's constructor.
pub struct SystemServerSyncSources {
    context: NativeApplicationContext,
    activity_thread: Arc<NativeSystemActivityThread>,
    resolver: NativeContentResolver,
    settings: NativeSettingsIntClient,
    observers: Arc<dyn ContentObserverServiceEndpoint>,
    target_sdk: i32,
    device_config: SystemServerDeviceConfig,
    account: NativeAccountLocalService,
    // Preserve the constructor-captured local-service lease and its original release lifetime.
    #[allow(dead_code)]
    activity: Arc<ActivityManagerLocalService>,
    logger_directory: PathBuf,
    debuggable: bool,
    build_fingerprint: String,
}

impl SystemServerSyncSources {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        context: NativeApplicationContext,
        activity_thread: Arc<NativeSystemActivityThread>,
        resolver: NativeContentResolver,
        settings: NativeSettingsIntClient,
        observers: Arc<dyn ContentObserverServiceEndpoint>,
        target_sdk: i32,
        device_config: SystemServerDeviceConfig,
        account: NativeAccountLocalService,
        activity: Arc<ActivityManagerLocalService>,
        logger_directory: PathBuf,
        debuggable: bool,
        build_fingerprint: String,
    ) -> Self {
        Self { context, activity_thread, resolver, settings, observers, target_sdk, device_config,
            account, activity, logger_directory, debuggable,
            build_fingerprint }
    }

    fn settings_context(&self) -> SyncSettingsContext {
        SyncSettingsContext {
            resolver: self.resolver.clone(), settings: self.settings.clone(),
            observers: Arc::clone(&self.observers), user_id: self.context.user_id() as i32,
            target_sdk: self.target_sdk,
        }
    }
}

impl SyncConstructorSources for SystemServerSyncSources {
    fn job_builder_compatibility(&self) -> (bool, bool) {
        // JobInfo.Builder.build queries the original process delegate in this order.
        let disallow_prefetch_deadlines = native_compatibility_client::is_change_enabled(194532703);
        let reject_negative_network_estimates = native_compatibility_client::is_change_enabled(253665015);
        (disallow_prefetch_deadlines, reject_negative_network_estimates)
    }

    fn activity_thread(&self) -> Arc<NativeSystemActivityThread> {
        Arc::clone(&self.activity_thread)
    }

    fn app_start_mode_disabled(&self, activity: &RetainedOwner, uid: i32,
        package: &str) -> SyncResult<bool> {
        let captured = activity.downcast_ref::<
            ActivityManagerInternal>()
            .expect("same SyncManager captured ActivityManagerInternal lease");
        captured.is_app_start_mode_disabled(uid, package)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    fn was_package_ever_launched(&self, package_internal: &RetainedOwner,
        package: &str, user: i32) -> SyncResult<bool> {
        let captured = package_internal.downcast_ref::<
            SystemServerSyncPackageInternal>()
            .expect("same SyncManager captured PackageManagerInternal lease");
        match captured.owner.was_package_ever_launched(package, user) {
            Ok(launched) => Ok(launched),
            Err(error) if error.is_illegal_argument() => Ok(false),
            Err(error) => Err(error.into_callback_failure()),
        }
    }

    fn request_account_access(&self, account: &crate::native_account_state::Account,
        package: &str, user: i32,
        callback: Arc<dyn Fn(bool) -> SyncResult<()> + Send + Sync>) -> SyncResult<()> {
        self.account.request_account_access(account, package, user,
            Arc::new(SystemServerAccountAccessCallback(callback)))
            .map_err(crate::native_account_state::AccountError::into_callback_failure)
    }

    fn battery_sync_start(&self,
        client: &Arc<crate::native_battery_stats_device_idle::BatteryStatsServiceClient>,
        name: &str, uid: i32) -> SyncResult<()> {
        client.note_sync_start(name, uid)
    }

    fn battery_sync_finish(&self,
        client: &Arc<crate::native_battery_stats_device_idle::BatteryStatsServiceClient>,
        name: &str, uid: i32) -> SyncResult<()> {
        client.note_sync_finish(name, uid)
    }

    fn report_sync_scheduled(&self, package: &str, user: i32, exempted: bool)
        -> SyncResult<()> {
        if let Some(internal) = crate::native_usage_stats_internal_client::UsageStatsInternal::get() {
            crate::native_usage_stats_service::UsageStatsLocalServiceLease::from_internal(&internal)?
                .report_sync_scheduled(package, user, exempted)?;
        }
        Ok(())
    }

    fn report_exempted_sync_start(&self, package: &str, user: i32) -> SyncResult<()> {
        if let Some(internal) = crate::native_usage_stats_internal_client::UsageStatsInternal::get() {
            crate::native_usage_stats_service::UsageStatsLocalServiceLease::from_internal(&internal)?
                .report_exempted_sync_start(package, user)?;
        }
        Ok(())
    }

    fn device_idle_temp_whitelist(&self, package: &str, user: i32,
        duration_millis: i64) -> SyncResult<()> {
        use crate::native_device_idle::{
            DeviceIdleInternal, TemporaryAllowlistRequest,
            TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_NOT_ALLOWED,
        };
        if let Some(internal) = DeviceIdleInternal::get() {
            internal.add_power_save_temp_allowlist_app(TemporaryAllowlistRequest {
                calling_uid: 1000,
                package_name: package.to_owned(),
                duration_millis,
                user_id: user,
                sync: false,
                reason_code: 12,
                reason: Some("sync by top app".to_owned()),
                temp_allowlist_type: TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_NOT_ALLOWED,
            }).map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        }
        Ok(())
    }

    fn uid_rx_bytes(&self, uid: i32) -> SyncResult<i64> {
        native_traffic_stats_client::get_uid_rx_bytes(uid)
    }

    fn uid_tx_bytes(&self, uid: i32) -> SyncResult<i64> {
        native_traffic_stats_client::get_uid_tx_bytes(uid)
    }

    fn filter_adapter_package_access(&self, package_internal: &RetainedOwner,
        package: &str, calling_uid: u32, user: i32)
        -> SyncResult<bool> {
        let captured = package_internal.downcast_ref::<SystemServerSyncPackageInternal>()
            .expect("same SyncManager captured PackageManagerInternal lease");
        captured.client.filter_app_access(package, calling_uid as i32, user)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    fn sync_account_authority(&self) -> SyncResult<Arc<dyn SyncAccountAuthority>> {
        Ok(Arc::new(SystemServerSyncAccounts(self.account.clone())))
    }

    fn context_job_scheduler(&self, context: &NativeApplicationContext)
        -> SyncResult<native_framework::native_job_scheduler_client::JobScheduler> {
        // SyncManager asks its own Context for the default JobScheduler before applying the
        // "SyncManager" namespace. This reuses ContextImpl's original cached fetcher and
        // service-manager failure behavior; no second Binder proxy/cache lives in the Host.
        let scheduler = context.job_scheduler()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(scheduler.client())
    }

    fn job_scheduler_internal(&self) -> SyncResult<Option<Arc<dyn SyncJobSchedulerInternal>>> {
        Ok(crate::native_job_store::JobSchedulerInternal::get()
            .map(|client| Arc::new(SystemServerJobSchedulerInternal(client))
                as Arc<dyn SyncJobSchedulerInternal>))
    }

    fn account_added_backup(&self, context: &NativeApplicationContext, user: i32)
        -> SyncResult<()> {
        native_framework::native_account_sync_settings_backup::account_added(context, user)
    }

    fn logger(&self) -> SyncResult<Arc<dyn SyncLogger>> {
        SyncLoggerOwner::process_shared(
            self.debuggable,
            self.logger_directory.clone(),
            Arc::new(SystemServerSyncDiagnostics),
        )
        .map(|owner| owner as Arc<dyn SyncLogger>)
    }

    fn constants(&self, _context: &NativeApplicationContext, background: &Handler)
        -> SyncResult<Arc<dyn SyncConstants>> {
        Ok(Arc::new(SyncConstantsOwner(SyncManagerConstants::new(
            self.settings_context(),
            background.clone(),
            Arc::new(SystemServerSyncDiagnostics),
        ))) as Arc<dyn SyncConstants>)
    }

    fn app_cloning(&self, context: &NativeApplicationContext) -> SyncResult<RetainedOwner> {
        let helper = native_framework::app_cloning::AppCloningDeviceConfigHelper::get_instance(
            context,
            self.device_config.clone(),
        )?;
        Ok(Arc::new(helper))
    }

    fn app_cloning_resource_enabled(&self, context: &NativeApplicationContext) -> SyncResult<bool> {
        context.context_boolean_classified(
            crate::system_server_resource_ids::CONFIG_ENABLEAPPCLONINGBUILDINGBLOCKS,
        ).map_err(|error| {
            if let Some(original) = &error.original {
                // This temporary carrier only borrows the producer's local exception;
                // no wire status or Android catch class is inferred from resource diagnostics.
                let status = binder::Status::ok().with_local_exception(original.clone());
                if let Some(original) =
                    native_framework::native_binder_death::failure::uncaught_exception(&status)
                {
                    return unsafe { CallbackFailure::from_uncaught(original) };
                }
            }
            // Keep the complete owned resource error when its producer has no usable readout.
            CallbackFailure::new(error)
        })
    }

    fn app_cloning_enabled(&self, helper: &RetainedOwner) -> SyncResult<bool> {
        let captured = helper.downcast_ref::<
            native_framework::app_cloning::AppCloningDeviceConfigHelper>()
            .expect("same SyncManager captured AppCloningDeviceConfigHelper lease");
        Ok(captured.get_enable_app_cloning_building_blocks())
    }

    fn restricted_account_type(&self, package: &str, user: i32)
        -> Result<Option<Option<String>>, SyncPackageFailure> {
        // AppGlobals reads ActivityThread's same process Package Binder at this call point;
        // it does not go through the Context PackageManager or its PackageInfo cache.
        let package_manager = native_package_client::NativePackageClient::connect()
            .map_err(sync_package_failure)?
            .ok_or_else(|| SyncPackageFailure {
                original: native_throwable_sdk::null_pointer_failure(),
                remote: false,
            })?;
        package_manager.package_info(package, 0, user)
            .map(|info| info.map(|info| info.restrictedAccountType))
            .map_err(sync_package_failure)
    }

    fn account_internal(&self) -> SyncResult<Option<NativeAccountLocalService>> {
        Ok(Some(self.account.clone()))
    }

    fn package_internal(&self) -> SyncResult<Option<RetainedOwner>> {
        Ok(native_package_manager_internal_client::PackageManagerInternal::get()
            .map(|internal| Arc::new(SystemServerSyncPackageInternal {
                owner: crate::native_package_service::PackageManagerLocalServiceLease::from_internal(
                    &internal),
                client: internal,
            }) as RetainedOwner))
    }

    fn sync_status_access(&self, package: Option<&RetainedOwner>)
        -> SyncResult<Arc<dyn SyncStatusAccess>> {
        let captured = package.map(|package| package.downcast_ref::<
            SystemServerSyncPackageInternal>()
            .expect("same SyncStorage captured PackageManagerInternal lease").client.clone());
        Ok(Arc::new(SystemServerSyncStatusAccess(captured)))
    }

    fn activity_internal(&self) -> SyncResult<Option<RetainedOwner>> {
        // Capture the original published AMI at SyncManager's LocalServices lookup point.
        // Later operations use this exact lease, not another lookup or a Host state copy.
        Ok(ActivityManagerInternal::get()
            .map(|internal| Arc::new(internal) as RetainedOwner))
    }

    fn battery_stats(&self)
        -> SyncResult<Option<Arc<crate::native_battery_stats_device_idle::BatteryStatsServiceClient>>> {
        let binder = native_framework::native_framework_service_manager::get_service(
            "batterystats")
            .map_err(CallbackFailure::new)?;
        // Match the constructor's one Stub.asInterface call. Every note consumes this same
        // captured client, while a missing publication remains null until the original use.
        crate::native_battery_stats_device_idle::BatteryStatsServiceClient::as_interface(binder)
            .map_err(crate::native_battery_stats_device_idle::alarm_failure_into_callback)
    }

    fn provisioned(&self, _context: &NativeApplicationContext)
        -> SyncResult<Arc<dyn SyncProvisioned>> {
        Ok(Arc::new(SyncProvisionedOwner(SyncProvisionedState::new(
            self.settings_context(),
        ))) as Arc<dyn SyncProvisioned>)
    }

    fn build_fingerprint(&self) -> SyncResult<String> {
        Ok(self.build_fingerprint.clone())
    }

    fn can_access_account(&self, context: &NativeApplicationContext,
        account: &crate::native_account_state::Account, package: &str, uid: i32) -> SyncResult<bool> {
        let manager = context.account_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let user_id = native_framework::native_user_handle::get_user_id(uid);
        if manager.has_account_access_as_user(account, Some(package), uid as u32, user_id as u32)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
            return Ok(true);
        }
        let package_manager = context.package_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(package_manager
            .application_info_as_user(package, 0x0010_0000, user_id)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .is_some())
    }
}

/// Fixed class-constructor capability, retaining no Service, logger or manager instance.
pub struct SystemServerSyncJobServiceConstructor {
    logger_directory: PathBuf,
    debuggable: bool,
}

impl SystemServerSyncJobServiceConstructor {
    pub fn new(sources: &SystemServerSyncSources) -> Self {
        // Retain only the immutable inputs to the original process-shared class logger.
        // Retaining Sources would close ActivityThread -> constructor -> Sources -> Thread.
        Self { logger_directory: sources.logger_directory.clone(), debuggable: sources.debuggable }
    }
}

impl NativeSystemSyncJobServiceConstructor for SystemServerSyncJobServiceConstructor {
    fn instantiate_sync_job_service(&self, _info: &ServiceInfo,
        context: NativeServiceContext, main_handler: &Handler)
        -> SyncResult<Box<dyn NativeService>> {
        // ActivityThread has selected the exact android/SyncJobService class and supplies
        // its original Service Context/main Handler. Only the original class logger is read
        // during construction; the Service resolves the canonical manager at message use.
        let logger = SyncLoggerOwner::process_shared(
            self.debuggable, self.logger_directory.clone(), Arc::new(SystemServerSyncDiagnostics))
            .map(|owner| owner as Arc<dyn SyncLogger>)?;
        Ok(crate::sync_storage::job_service::instantiate_service(context, main_handler, logger))
    }
}

/// Rebuilds the execution half for each constructor call. SyncHandler and lock identity are
/// fields of one SyncManager instance and must not survive a failed retry as a shared adapter.
pub struct SystemServerSyncConstructor {
    context: NativeApplicationContext,
    activity_thread: Arc<NativeSystemActivityThread>,
    background: Handler,
    data_directory: PathBuf,
    sources: Arc<SystemServerSyncSources>,
    factory_test: bool,
}

impl SystemServerSyncConstructor {
    pub fn new(
        context: NativeApplicationContext,
        activity_thread: Arc<NativeSystemActivityThread>,
        background: Handler,
        data_directory: PathBuf,
        sources: Arc<SystemServerSyncSources>,
        factory_test: bool,
    ) -> Self {
        Self { context, activity_thread, background, data_directory, sources, factory_test }
    }
}

impl ContentSyncManagerConstructor for SystemServerSyncConstructor {
    fn construct(&self) -> Result<Arc<dyn ContentSyncManager>, ContentError> {
        let constructor = SyncManagerConstructor {
            context: self.context.clone(),
            activity_thread: self.activity_thread.clone(),
            background: self.background.clone(),
            data_directory: self.data_directory.clone(),
            factory_test: self.factory_test,
            restore_sources: Arc::new(ContextAccountRestoreSources::new(self.context.clone())),
            sources: self.sources.clone(),
            execution: Arc::new(SyncExecutionOwner::new()),
        };
        let manager = constructor.construct().map_err(ContentError::Original)?;
        Ok(Arc::new(SystemServerSyncManager { manager }))
    }
}

struct SystemServerSyncManager {
    manager: Arc<SyncManager>,
}

fn sync_target(target: ContentSyncTarget) -> SyncTarget {
    SyncTarget { account: target.account, authority: target.authority, user: target.user }
}

impl ContentSyncManager for SystemServerSyncManager {
    fn schedule_sync(&self, request: ContentSyncRequest) -> Result<(), ContentError> {
        self.manager.schedule_sync(SyncRequest {
            account: request.target.account,
            user_id: request.target.user,
            reason: request.reason,
            authority: request.target.authority,
            extras: request.extras,
            target_sync_state: request.target_sync_state,
            sync_exemption: request.exemption,
            calling_uid: request.calling_uid,
            calling_pid: request.calling_pid,
            calling_package: request.calling_package,
        }).map_err(ContentError::Original)
    }

    fn clear_scheduled_sync_operations(&self, target: ContentSyncTarget)
        -> Result<(), ContentError> {
        self.manager.clear_scheduled_sync_operations(sync_target(target))
            .map_err(ContentError::Original)
    }

    fn cancel_scheduled_sync_operation(&self, target: ContentSyncTarget,
        extras: native_framework::native_bundle::Bundle) -> Result<(), ContentError> {
        self.manager.cancel_scheduled_sync_operation(sync_target(target), extras)
            .map_err(ContentError::Original)
    }

    fn cancel_active_sync(&self, target: ContentSyncTarget,
        extras: Option<native_framework::native_bundle::Bundle>, why: &str)
        -> Result<(), ContentError> {
        self.manager.cancel_active_sync(sync_target(target), extras, why)
            .map_err(ContentError::Original)
    }

    fn update_or_add_periodic_sync(&self, target: ContentSyncTarget, period_seconds: i64,
        flex_seconds: i64, extras: Option<native_framework::native_bundle::Bundle>)
        -> Result<(), ContentError> {
        self.manager.update_or_add_periodic_sync(
            sync_target(target), period_seconds, flex_seconds, extras)
            .map_err(ContentError::Original)
    }

    fn remove_periodic_sync(&self, target: ContentSyncTarget,
        extras: Option<native_framework::native_bundle::Bundle>, why: &str)
        -> Result<(), ContentError> {
        self.manager.remove_periodic_sync(sync_target(target), extras, why)
            .map_err(ContentError::Original)
    }

    fn periodic_syncs(&self, target: ContentSyncTarget)
        -> Result<Vec<native_framework::native_content_runtime::sync_types::SyncRequest>,
            ContentError> {
        self.manager.periodic_syncs(sync_target(target)).map_err(ContentError::Original)
    }

    fn sync_adapter_packages_for_authority(&self, authority: &str,
        calling_uid: u32, user: i32) -> Result<Vec<String>, ContentError> {
        self.manager.sync_adapter_packages_for_authority(authority, calling_uid, user)
            .map_err(ContentError::Original)
    }

    fn get_sync_automatically(&self, target: ContentSyncTarget) -> Result<bool, ContentError> {
        self.manager.get_sync_automatically(sync_target(target)).map_err(ContentError::Original)
    }

    fn set_sync_automatically(&self, target: ContentSyncTarget, enabled: bool, exemption: i32,
        calling_uid: i32, calling_pid: i32) -> Result<(), ContentError> {
        self.manager.set_sync_automatically(
            sync_target(target), enabled, exemption, calling_uid, calling_pid)
            .map_err(ContentError::Original)
    }

    fn get_is_syncable(&self, target: ContentSyncTarget) -> Result<i32, ContentError> {
        self.manager.get_is_syncable(sync_target(target)).map_err(ContentError::Original)
    }

    fn set_is_syncable(&self, target: ContentSyncTarget, syncable: i32,
        calling_uid: i32, calling_pid: i32) -> Result<(), ContentError> {
        self.manager.set_is_syncable(sync_target(target), syncable, calling_uid, calling_pid)
            .map_err(ContentError::Original)
    }

    fn sync_adapter_package_as_user(&self, account_type: &str, authority: &str,
        calling_uid: u32, user: i32) -> Result<Option<String>, ContentError> {
        self.manager.sync_adapter_package_as_user(account_type, authority, calling_uid, user)
            .map_err(ContentError::Original)
    }

    #[cfg(target_os = "android")]
    fn add_status_change_listener(&self, mask: i32, uid: u32,
        observer: Arc<dyn crate::sync_storage::owner::SyncStatusObserver>)
        -> Result<(), ContentError> {
        let storage = self.manager.storage().ok_or_else(||
            ContentError::Operation("SyncStorageEngine is not assigned".to_owned()))?;
        storage.add_status_change_listener(mask, uid, observer)
            .map_err(|error| ContentError::Original(CallbackFailure::from_boxed(error)))
    }
    #[cfg(target_os = "android")]
    fn remove_status_change_listener(&self, identity: u64) -> Result<(), ContentError> {
        let storage = self.manager.storage().ok_or_else(||
            ContentError::Operation("SyncStorageEngine is not assigned".to_owned()))?;
        storage.remove_status_change_listener(identity);
        Ok(())
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), ContentError> {
        self.manager.on_boot_phase(phase).map_err(ContentError::Original)
    }
    fn on_start_user(&self, user: i32) -> Result<(), ContentError> {
        self.manager.on_start_user(user).map_err(ContentError::Original)
    }
    fn on_unlock_user(&self, user: i32) -> Result<(), ContentError> {
        self.manager.on_unlock_user(user).map_err(ContentError::Original)
    }
    fn on_stop_user(&self, user: i32) -> Result<(), ContentError> {
        self.manager.on_stop_user(user).map_err(ContentError::Original)
    }
    fn schedule_local_sync(&self, request: crate::native_content_service::production_adapter::ContentLocalSyncRequest)
        -> Result<(), ContentError> {
        self.manager.schedule_local_sync(crate::sync_storage::manager::LocalSyncRequest {
            user_id: request.calling_user_id, uid: request.calling_uid,
            pid: request.calling_pid, package: request.calling_package,
            authority: request.authority, exemption: request.sync_exemption,
        }).map_err(ContentError::Original)
    }
}
