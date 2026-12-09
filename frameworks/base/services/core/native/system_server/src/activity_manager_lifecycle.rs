// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemService integration for the original AMS Lifecycle. No AMS state is owned here.
//! onStart publishes BatteryStats then AppOps's original service set; missing owner hooks remain explicit.
use crate::native_activity_manager_runtime::boot_phase::ActivityManagerBootPhase;
use crate::native_battery_stats_device_idle::{NativeBatteryStatsDeviceIdleOwner,
    BatteryStatsSystemServicesReadyDependencies};
use crate::native_system_service::{SystemService, TargetUser, PHASE_SYSTEM_SERVICES_READY,
    SystemServicePhaseFailure, PHASE_ACTIVITY_MANAGER_READY, PHASE_THIRD_PARTY_APPS_CAN_START};
use crate::native_activity_manager_runtime::broadcast::BroadcastQueueAuthority;
use native_framework::native_content_runtime::ContentObserverServiceEndpoint;
use native_framework::native_content_settings_client::NativeBroadcastSettingsClient;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{CallbackFailure, Handler};
use crate::native_package_watchdog::NativePackageWatchdog;
use crate::native_activity_manager_runtime::uid_observer::UidObserverController;
use std::sync::{Arc, Mutex};
use crate::process_stats_internal::ProcessStatsInternalOwner;
use crate::native_activity_manager_service::local_service::ActivityManagerLocalService;

fn broadcast_observer_uncaught(message: &str) -> ! {
    native_framework::native_activity_thread_runtime::terminate_after_native_callback_failure(
        "ActivityManager BroadcastConstants", message,
    )
}

struct BroadcastObserverInputs {
    settings: NativeBroadcastSettingsClient,
    content_service: Arc<dyn ContentObserverServiceEndpoint>,
    device_config: SystemServerDeviceConfig,
    handler: Handler,
    target_sdk: i32,
    uid_observers: UidObserverController,
}

pub struct ActivityManagerLifecycleSystemService {
    phase: ActivityManagerBootPhase,
    battery_stats: Arc<NativeBatteryStatsDeviceIdleOwner>,
    package_watchdog: Arc<NativePackageWatchdog>,
    app_ops: crate::native_appops_service::NativeAppOpsPublication,
    process_stats: Arc<ProcessStatsInternalOwner>,
    activity_manager_internal: Arc<ActivityManagerLocalService>,
    app_profiler: Arc<crate::native_activity_manager_runtime::app_profiler::AppProfiler>,
    activity_task_manager: Arc<crate::native_activity_task_manager::ActivityTaskManagerAuthority>,
    pending_intents: crate::native_activity_manager_runtime::pending_intent::PendingIntentControllerAuthority,
    active_services: crate::native_activity_manager_runtime::services::ActiveServicesAuthority,
    ready_inputs: Mutex<Option<BatteryStatsSystemServicesReadyDependencies>>,
    broadcasts: Mutex<Option<BroadcastQueueAuthority>>,
    broadcast_inputs: Mutex<Option<BroadcastObserverInputs>>,
}
impl ActivityManagerLifecycleSystemService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(phase: ActivityManagerBootPhase,
        battery_stats: Arc<NativeBatteryStatsDeviceIdleOwner>,
        package_watchdog: Arc<NativePackageWatchdog>,
        app_ops: crate::native_appops_service::NativeAppOpsPublication,
        process_stats: Arc<ProcessStatsInternalOwner>,
        activity_manager_internal: Arc<ActivityManagerLocalService>,
        app_profiler: Arc<crate::native_activity_manager_runtime::app_profiler::AppProfiler>,
        activity_task_manager: Arc<crate::native_activity_task_manager::ActivityTaskManagerAuthority>,
        pending_intents: crate::native_activity_manager_runtime::pending_intent::PendingIntentControllerAuthority,
        active_services: crate::native_activity_manager_runtime::services::ActiveServicesAuthority) -> Self {
        Self {
            phase,
            battery_stats,
            package_watchdog,
            app_ops,
            process_stats,
            activity_manager_internal,
            app_profiler,
            activity_task_manager,
            pending_intents,
            active_services,
            ready_inputs: Mutex::new(None),
            broadcasts: Mutex::new(None),
            broadcast_inputs: Mutex::new(None),
        }
    }
    // The same Settings/ContentResolver is attached when it becomes live, not queried or
    // synthesized at early AMS construction. This is a reference handoff, not another owner.
    pub fn attach_ready_inputs(&self, inputs: BatteryStatsSystemServicesReadyDependencies)
        -> Result<(), String> {
        let mut slot = self.ready_inputs.lock().unwrap_or_else(|error| error.into_inner());
        if slot.is_some() { return Err("AMS BatteryStats ready inputs already attached".into()); }
        *slot = Some(inputs);
        Ok(())
    }

    pub fn attach_broadcasts(&self, broadcasts: BroadcastQueueAuthority) -> Result<(), String> {
        let mut slot = self.broadcasts.lock().unwrap_or_else(|error| error.into_inner());
        if slot.is_some() {
            return Err("AMS BroadcastQueue already attached to Lifecycle".to_owned());
        }
        self.activity_manager_internal.attach_broadcasts(broadcasts.clone())?;
        *slot = Some(broadcasts);
        Ok(())
    }

    pub fn attach_broadcast_observer_inputs(
        &self,
        settings: NativeBroadcastSettingsClient,
        content_service: Arc<dyn ContentObserverServiceEndpoint>,
        device_config: SystemServerDeviceConfig,
        handler: Handler,
        target_sdk: i32,
        uid_observers: UidObserverController,
    ) -> Result<(), String> {
        let mut slot = self
            .broadcast_inputs
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if slot.is_some() {
            return Err("AMS Broadcast observer inputs already attached".to_owned());
        }
        *slot = Some(BroadcastObserverInputs {
            settings,
            content_service,
            device_config,
            handler,
            target_sdk,
            uid_observers,
        });
        Ok(())
    }
}
impl SystemService for ActivityManagerLifecycleSystemService {
    fn name(&self) -> &'static str { "com.android.server.am.ActivityManagerService$Lifecycle" }
    fn on_start(&self) -> Result<(), String> {
        self.battery_stats.publish()?;
        self.app_ops.publish()?;
        self.process_stats.publish().map_err(|error| error.to_string())?;
        self.activity_manager_internal.publish().map_err(|error| error.to_string())?;
        self.activity_manager_internal.publish_local_manager()
            .map_err(|error| error.to_string())?;
        // AOSP invokes these hooks only after both LocalServices and LocalManagerRegistry
        // publication. Keep the same owner order; AppProfiler remains the first explicit
        // incomplete owner after ATMS/PendingIntent have run.
        self.activity_task_manager.on_activity_manager_internal_added()
            .map_err(|error| error.to_string())?;
        self.pending_intents.on_activity_manager_internal_added();
        self.app_profiler.on_activity_manager_internal_added()?;
        // AOSP CriticalEventLog.init is the final AMS.start side effect. Its owner starts the
        // single CriticalEventLogIO HandlerThread and queues the asynchronous disk load; startup
        // does not wait for that load or create a second log instance.
        crate::native_critical_event_log::CriticalEventLog::process_shared()
            .map(|_| ())
            .map_err(|error| format!("CriticalEventLog initialization failed: {error}"))
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.phase.record(phase);
        match phase {
            PHASE_SYSTEM_SERVICES_READY => {
                let inputs = self.ready_inputs.lock().unwrap_or_else(|error| error.into_inner())
                    .take().ok_or_else(|| "AMS BatteryStats real Settings inputs missing".to_owned())?;
                // Original ordering: BatteryStats first, then ActiveServices. No integration
                // lock is held across either owner, observer registration, or Binder calls.
                self.battery_stats.system_services_ready(inputs)?;
                self.active_services.system_services_ready()
            }
            PHASE_ACTIVITY_MANAGER_READY => {
                let broadcasts = self
                    .broadcasts
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .take()
                    .ok_or_else(|| "AMS BroadcastQueue real owner missing".to_owned())?;
                let inputs = self
                    .broadcast_inputs
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .take()
                    .ok_or_else(|| "AMS Broadcast observer inputs missing".to_owned())?;
                broadcasts.start_observers(
                    inputs.settings,
                    inputs.content_service,
                    inputs.device_config,
                    &inputs.handler,
                    inputs.target_sdk,
                    inputs.uid_observers,
                    broadcast_observer_uncaught,
                )
            }
            PHASE_THIRD_PARTY_APPS_CAN_START => self.package_watchdog.on_packages_ready()
                .map_err(|error| error.to_string()),
            _ => Ok(()),
        }
    }
    fn on_boot_phase_typed(&self, phase: i32) -> Result<(), SystemServicePhaseFailure> {
        if phase == PHASE_THIRD_PARTY_APPS_CAN_START {
            return self.package_watchdog.on_packages_ready().map_err(|error| {
                // Keep an already captured original failure, including its printer/readout.
                // Other owner Errors remain opaque causes, never fabricated Throwables.
                let failure = match error.downcast::<CallbackFailure>() {
                    Ok(failure) => *failure,
                    Err(error) => CallbackFailure::from_boxed(error),
                };
                SystemServicePhaseFailure::Original(failure)
            });
        }
        self.on_boot_phase(phase).map_err(SystemServicePhaseFailure::Diagnostic)
    }

    fn on_user_stopped(&self, _: &TargetUser) -> Result<(), String> {
        Err("AMS BatteryStats.onCleanupUser lifecycle is unfinished".into())
    }
}
