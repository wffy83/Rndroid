// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppStandbyController's reached PHASE_SYSTEM_SERVICES_READY effects. Every lookup and
//! registration stays on the original controller; a later failure keeps earlier effects.

#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;

#[cfg(target_os = "android")]
use native_framework::native_activity_manager_framework_client;
#[cfg(target_os = "android")]
use native_framework::native_content_settings_client;
#[cfg(target_os = "android")]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{lock, Event, NativeAppStandbyNetworkPolicyOwner};
use binder::SpIBinder;
use native_framework::native_activity_thread_runtime::{NativeContextActivityManager, NativeContextAppOpsManager,
    NativeContextAppWidgetManager, NativeContextBatteryManager, NativeContextPowerManager};
use native_appops_framework_client::{AppStandbyModeCallback, AppStandbyModeRegistration,
    register_system_exemption_mode_watcher};
use native_content_runtime::{allocate_content_observer_id, ContentObserverRegistration,
    ContentObserverTransport, NativeContentObserverTransport};
use native_content_settings_client::NativeAppStandbySettingsClient;
use native_device_config_read::{NativeDeviceConfigListenerRegistration,
    NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_handler_runtime::{CallbackFailure, HandlerError, HandlerExecutor, MessageOptions};
use native_framework::native_local_services::LocalService;
use native_package_manager_internal_client::PackageManagerInternal;
use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Weak};

const NAMESPACE: &str = "app_standby";
pub(super) const PHASE_SYSTEM_SERVICES_READY: i32 = 500;
const SYSTEM_UPDATE_DURATION: &str = "system_update_usage_duration";
pub(super) const MSG_ONE_TIME_CHECK_IDLE_STATES: i32 = 10;

mod resources {
    include!(concat!(env!("OUT_DIR"), "/appstandby_resource_ids.rs"));
}

/// Retained references mirror Injector and the phase-500 fields. A registration is installed
/// immediately after success, so a later step cannot accidentally unregister it on unwind.
#[derive(Default)]
#[allow(dead_code)] // Retained original Injector fields have later consumers beyond phase 500.
pub(in crate::native_appstandby_networkpolicy) struct Phase500State {
    // Injector.mBootPhase is assigned at the end of Injector.onBootPhase, before the
    // controller starts its observers; it is not mSystemServicesReady.
    pub(in crate::native_appstandby_networkpolicy) boot_phase: i32,
    pub(in crate::native_appstandby_networkpolicy) wellbeing_app: Option<String>,
    pub(in crate::native_appstandby_networkpolicy) device_idle: Option<binder::Strong<dyn crate::native_device_idle::DeviceIdleBinder>>,
    pub(in crate::native_appstandby_networkpolicy) battery_stats: Option<Arc<crate::native_battery_stats_device_idle::BatteryStatsServiceClient>>,
    pub(in crate::native_appstandby_networkpolicy) package_manager_internal: Option<PackageManagerInternal>,
    pub(in crate::native_appstandby_networkpolicy) power_manager: Option<NativeContextPowerManager>,
    pub(in crate::native_appstandby_networkpolicy) battery_manager: Option<NativeContextBatteryManager>,
    pub(in crate::native_appstandby_networkpolicy) cross_profile: Option<LocalService>,
    #[cfg(native_services_image)]
    pub(in crate::native_appstandby_networkpolicy) alarm_manager:
        Option<Arc<crate::native_alarm::NativeAlarmManagerInternal>>,
    #[cfg(not(native_services_image))]
    pub(in crate::native_appstandby_networkpolicy) alarm_manager: Option<LocalService>,
    pub(in crate::native_appstandby_networkpolicy) activity_manager: Option<NativeContextActivityManager>,
    pub(in crate::native_appstandby_networkpolicy) app_widget_manager: Option<NativeContextAppWidgetManager>,
    pub(in crate::native_appstandby_networkpolicy) app_ops_manager: Option<NativeContextAppOpsManager>,
    pub(in crate::native_appstandby_networkpolicy) raw_app_ops: Option<SpIBinder>,
    pub(in crate::native_appstandby_networkpolicy) settings_observer: Option<Arc<dyn ContentObserverTransport>>,
    pub(in crate::native_appstandby_networkpolicy) settings_registrations: Vec<ContentObserverRegistration>,
    pub(in crate::native_appstandby_networkpolicy) device_config_registration: Option<NativeDeviceConfigListenerRegistration>,
    pub(in crate::native_appstandby_networkpolicy) app_ops_registration: Option<AppStandbyModeRegistration>,
    // AppStandbyController.mAppStandbyProperties retains every DeviceConfig name/value, even
    // values whose later consumers are outside the currently reached boot path.
    pub(in crate::native_appstandby_networkpolicy) properties: BTreeMap<String, Option<String>>,
}

struct ModeCallback(Weak<NativeAppStandbyNetworkPolicyOwner>);
impl AppStandbyModeCallback for ModeCallback {
    fn op_changed(&self, _op: i32, uid: i32, package_name: Option<&str>) {
        let Some(owner) = self.0.upgrade() else {
            log::error!("AppStandby AppOps callback arrived after controller release");
            return;
        };
        // The original SparseIntArray monitor ends before the Handler send. AppOps invokes a
        // local Binder callback synchronously on its own Handler when in this process.
        lock(&owner.system_exemption_mode).remove(&uid);
        if let Err(error) = owner.post_check_package_idle_state(package_name, uid / 100_000, uid) {
            log::error!("AppStandby AppOps Handler send failed: {error}");
        }
    }
}

fn callback_error(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, message.into()))
}

impl NativeAppStandbyNetworkPolicyOwner {
    /// Original Injector.onBootPhase(500) assignment order. Null LocalServices/Binder results
    /// remain null; this method does not turn a later dereference into an early readiness gate.
    pub(super) fn phase500_injector(&self) -> Result<(), super::SystemServicesReadyFailure> {
        let context = self.constructor_context()
            .ok_or_else(|| "AppStandby constructor Context is null".to_owned())?;
        let idle = native_framework_service_manager::get_service("deviceidle")
            .map_err(|error| error.to_string())?;
        lock(&self.phase500).device_idle = idle.map(
            <dyn crate::native_device_idle::DeviceIdleBinder as binder::FromIBinder>::try_from).transpose()
            .map_err(|error| format!("IDeviceIdleController.asInterface: {error:?}"))?;
        let battery_stats = native_framework_service_manager::get_service("batterystats")
            .map_err(|error| error.to_string())?;
        lock(&self.phase500).battery_stats =
            crate::native_battery_stats_device_idle::BatteryStatsServiceClient::as_interface(battery_stats)
                .map_err(|error| error.to_string())?;
        lock(&self.phase500).package_manager_internal = PackageManagerInternal::get();
        *lock(&self.display_manager) = Some(context.display_manager()
            .map_err(|error| error.to_string())?);
        lock(&self.phase500).power_manager = context.power_manager()
            .map_err(|error| format!("Context PowerManager: {error:?}"))?;
        lock(&self.phase500).battery_manager = context.battery_manager()
            .map_err(|error| format!("Context BatteryManager: {error:?}"))?;
        lock(&self.phase500).cross_profile =
            LocalService::get("android.content.pm.CrossProfileAppsInternal");
        #[cfg(native_services_image)]
        let alarm = crate::native_alarm::NativeAlarmManagerInternal::get();
        #[cfg(not(native_services_image))]
        let alarm = LocalService::get("com.android.server.AlarmManagerInternal");
        lock(&self.phase500).alarm_manager = alarm;
        let manager = context.activity_manager()
            .map_err(|error| format!("Context ActivityManager: {error:?}"))?;
        let low_ram = manager.is_low_ram_device()?;
        if low_ram || native_activity_manager_framework_client::is_small_battery_device()
            .map_err(super::SystemServicesReadyFailure::Original)? {
            // The original one-hour auto-restricted-bucket delay is replaced with twelve hours.
            // Its later bucket consumer is still an explicit gate; retain this decision now.
            lock(&self.state).auto_restricted_bucket_delay_ms = Some(12 * 60 * 60 * 1_000);
        }
        lock(&self.phase500).activity_manager = Some(manager);
        lock(&self.phase500).boot_phase = PHASE_SYSTEM_SERVICES_READY;
        Ok(())
    }

    /// ConstantsObserver.start: two registrations on the same observer Binder, DeviceConfig
    /// AppScheduling executor registration, full namespace read, then live Settings read.
    pub(super) fn phase500_constants(self: &Arc<Self>,
        settings: &NativeAppStandbySettingsClient,
        device_config: &SystemServerDeviceConfig) -> Result<(), String> {
        let context = self.constructor_context()
            .ok_or("AppStandby constructor Context is null")?;
        let service = native_content_adapter::framework_content_service()
            .map_err(|error| format!("ContentService: {error:?}"))?;
        let owner = Arc::downgrade(self);
        let observer: Arc<dyn ContentObserverTransport> =
            NativeContentObserverTransport::new_fallible_handler(
                allocate_content_observer_id(),
                HandlerExecutor::new(self.handler.handler()),
                Arc::new(move |change| {
                    let owner = owner.upgrade().ok_or_else(||
                        callback_error("AppStandby Settings callback after owner release"))?;
                    for _ in &change.uris {
                        owner.phase500_update_settings().map_err(callback_error)?;
                        owner.post_one_time_check_idle_states()?;
                    }
                    Ok(())
                }),
            ).map_err(|error| error.to_string())?;
        let sdk = context.application_target_sdk()?;
        let first = settings.register_app_standby_observer(
            Arc::clone(&service), Arc::clone(&observer), sdk)?;
        lock(&self.phase500).settings_observer = Some(Arc::clone(&observer));
        lock(&self.phase500).settings_registrations.push(first);
        let second = settings.register_adaptive_battery_observer(
            service, observer, sdk)?;
        lock(&self.phase500).settings_registrations.push(second);
        let executor = crate::native_appscheduling_thread::AppSchedulingModuleThread::get_executor()
            .map_err(|error| error.to_string())?
            .ok_or("AppSchedulingModuleThread.getExecutor() returned null")?;
        let owner = Arc::downgrade(self);
        let listener = device_config.register_handler_namespace_listener(NAMESPACE, executor,
            Arc::new(move |properties| {
                let owner = owner.upgrade().ok_or_else(||
                    callback_error("AppStandby DeviceConfig callback after owner release"))?;
                owner.phase500_process_properties(properties).map_err(callback_error)?;
                owner.post_one_time_check_idle_states()
            })).map_err(|error| format!("AppStandby DeviceConfig listener: {error:?}"))?;
        lock(&self.phase500).device_config_registration = Some(listener);
        let initial = device_config.read_properties(NAMESPACE, &[])
            .map_err(|error| format!("AppStandby DeviceConfig initial properties: {error:?}"))?;
        self.phase500_process_properties(initial)?;
        self.phase500_update_settings()
    }

    fn phase500_process_properties(&self, properties: NativeDeviceConfigProperties)
        -> Result<(), String> {
        let _monitor = self.app_idle_monitor.enter();
        let mut state = lock(&self.state);
        for (name, value) in properties.properties {
            if name == SYSTEM_UPDATE_DURATION {
                let parsed = value.as_ref().and_then(|text|
                    native_decimal_parse::i64_from_utf16(
                        &text.to_utf16_vec()));
                if value.is_some() && parsed.is_none() {
                    native_log_output::error(native_log_output::SYSTEM, "AppStandbyController",
                        "Invalid DeviceConfig system_update_usage_duration; using default");
                }
                state.system_update_usage_timeout_ms =
                    Some(parsed.unwrap_or(2 * 60 * 60 * 1_000));
            } else if name.starts_with("screen_threshold_")
                || name.starts_with("elapsed_threshold_") {
                // updateTimeThresholds performs two additional atomic namespace queries at
                // this exact point. Until its array owner is paired, do not claim a value.
                return Err(format!("AppStandby updateTimeThresholds for {name} unfinished"));
            } else if matches!(name.as_str(),
                "auto_restricted_bucket_delay_ms" | "cross_profile_apps_share_standby_buckets"
                | "initial_foreground_service_start_duration" | "notification_seen_duration"
                | "notification_seen_promoted_bucket"
                | "retain_notification_seen_impact_for_pre_t_apps"
                | "trigger_quota_bump_on_notification_seen" | "slice_pinned_duration"
                | "strong_usage_duration" | "prediction_timeout"
                | "system_interaction_duration" | "sync_adapter_duration"
                | "exempted_sync_scheduled_d_duration"
                | "exempted_sync_scheduled_nd_duration" | "exempted_sync_start_duration"
                | "unexempted_sync_scheduled_duration"
                | "broadcast_response_window_timeout_ms" | "broadcast_response_fg_threshold_state"
                | "broadcast_sessions_duration_ms" | "broadcast_sessions_with_response_duration_ms"
                | "note_response_event_for_all_broadcast_sessions"
                | "brodacast_response_exempted_roles"
                | "brodacast_response_exempted_permissions") {
                // These fields have distinct later readers. An override encountered during
                // this reached initial read must not be silently replaced by its default.
                return Err(format!("AppStandby DeviceConfig {name} override is unfinished"));
            }
            lock(&self.phase500).properties.insert(name, value);
        }
        Ok(())
    }

    fn phase500_update_settings(&self) -> Result<(), String> {
        let context = self.constructor_context()
            .ok_or("AppStandby constructor Context is null")?;
        let settings = lock(&self.phase500_sources).clone()
            .ok_or("AppStandby phase500 Settings source is null")?.0;
        let build_flag = context.context_boolean_classified(resources::CONFIG_ENABLEAUTOPOWERMODES)
            .map_err(|error| error.to_string())?;
        // Java evaluates runtimeFlag even when buildFlag is false, but short-circuits the
        // second Settings read when APP_STANDBY_ENABLED is not 1.
        let runtime_flag = settings.app_standby_enabled()?
            && settings.adaptive_battery_management_enabled()?;
        self.phase500_set_app_idle_enabled(build_flag && runtime_flag)
    }

    fn phase500_set_app_idle_enabled(&self, enabled: bool) -> Result<(), String> {
        let usage = crate::native_usage_stats_internal_client::UsageStatsInternal::get()
            .ok_or("UsageStatsManagerInternal missing at AppStandby phase500")?;
        let identity = self as *const Self as usize;
        if enabled {
            // The reached device's resource is normally false, but a true setting must not
            // register a callback that silently discards app events. Keep this branch gated.
            return Err("AppStandby enabled UsageStats event listener is unfinished".into());
        }
        usage.unregister_listener(identity);
        let _monitor = self.app_idle_monitor.enter();
        let old_parole = self.is_in_parole();
        self.app_idle_enabled.store(false, std::sync::atomic::Ordering::SeqCst);
        if self.is_in_parole() != old_parole {
            self.handler.handler().remove_messages(9);
            match self.handler.send(Event::ParoleStateChanged,
                MessageOptions { what: 9, ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => {},
                Err(error) => return Err(format!("AppStandby parole Handler send: {error}")),
            }
        }
        Ok(())
    }

    pub(super) fn phase500_register_app_ops(self: &Arc<Self>) -> Result<(), String> {
        let context = self.constructor_context()
            .ok_or("AppStandby constructor Context is null")?;
        lock(&self.phase500).app_widget_manager = context.app_widget_manager()
            .map_err(|error| format!("Context AppWidgetManager: {error:?}"))?;
        lock(&self.phase500).app_ops_manager = context.appops_manager()
            .map_err(|error| error.to_string())?;
        let service = native_framework_service_manager::get_service("appops")
            .map_err(|error| error.to_string())?;
        lock(&self.phase500).raw_app_ops = service.clone();
        let service = service.ok_or("AppStandby Injector.mIAppOpsService is null")?;
        let callback: Arc<dyn AppStandbyModeCallback> =
            Arc::new(ModeCallback(Arc::downgrade(self)));
        match register_system_exemption_mode_watcher(&service, callback) {
            Ok(registration) => {
                lock(&self.phase500).app_ops_registration = Some(registration);
                Ok(())
            }
            Err(error) if error.exception_code() == binder::ExceptionCode::TRANSACTION_FAILED
                && error.transaction_error() != binder::StatusCode::PERMISSION_DENIED => {
                native_log_wtf::wtf(native_log_output::SYSTEM, "AppStandbyController",
                    &format!("Failed start watching for app op: {error:?}"), None);
                Ok(())
            }
            Err(error) => Err(format!("AppStandby raw AppOps watcher: {error:?}")),
        }
    }

    pub(super) fn phase500_finish(self: &Arc<Self>) -> Result<(), String> {
        self.register_phase500_display_listener()?;
        lock(&self.state).system_services_ready = true;
        let exists = self.system_user_file_exists()?;
        let pending = lock(&self.state).pending_initialize_defaults;
        if pending || !exists {
            self.initialize_defaults_from_context_package_manager().map_err(|error| error.to_string())?;
        }
        if lock(&self.state).pending_one_time_check_idle_states {
            self.post_one_time_check_idle_states().map_err(|error| error.to_string())?;
        }
        self.populate_system_package_app_ids()
    }
}

#[cfg(native_services_image)]
use native_framework::{native_appops_framework_client, native_content_adapter, native_content_runtime, native_framework_service_manager};
