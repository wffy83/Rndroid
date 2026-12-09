// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NetworkStatsServiceInitializer lifecycle, retained in the Connectivity module.
use crate::service::{NetworkStatsService, ServiceCreateError};
use native_context_sdk::{Context as NativeApplicationContext};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

const TAG: &str = "NetworkStatsServiceInitializer";
const PHASE_ACTIVITY_MANAGER_READY: i32 = 550;

/// One original SystemService registration retains the same constructed NetworkStats owner.
pub struct NetworkStatsServiceInitializer {
    context: NativeApplicationContext,
    service: Arc<NetworkStatsService>,
}

impl NetworkStatsServiceInitializer {
    /// API 34's maybeCreateNetworkStatsService always selects the T-and-later branch.
    /// There is no Native class-loader/JNI prerequisite in front of this owner constructor.
    pub fn new(context: NativeApplicationContext, config: SystemServerDeviceConfig)
        -> Result<Self, ServiceCreateError> {
        let service = NetworkStatsService::create(context.clone(), config)?;
        Ok(Self { context, service })
    }
    /// Original public SystemService lifecycle on this same already-constructed instance.
    pub fn on_start_typed(&self) -> Result<(), CallbackFailure> {
        native_log_output::info_record(native_log_output::MAIN, TAG, "Registering netstats");
        native_framework_service_manager_client::add_service("netstats", self.service.as_binder())
            .map_err(CallbackFailure::new)?;
        native_traffic_stats_client::init(&self.context)?;
        // Original guard is Build.TYPE != user, not ro.debuggable. API 34 is at least U.
        let build_type = native_build_time::build_type().map_err(CallbackFailure::new)?;
        if build_type != "user" {
            native_log_output::info_record(native_log_output::MAIN, TAG,
                "Initializing network tracing hooks");
            extern "C" { fn native_network_stats_init_network_tracing(); }
            // Mature NetworkTraceHandler remains in the original shared libnetworkstats.
            unsafe { native_network_stats_init_network_tracing(); }
        }
        Ok(())
    }

    /// Original phase notification; no SDK callback starts a second service or thread.
    pub fn on_boot_phase_typed(&self, phase: i32) -> Result<(), CallbackFailure> {
        if phase == PHASE_ACTIVITY_MANAGER_READY {
            self.service.system_ready().map_err(|error|
                error.into_callback_failure())?;
        }
        Ok(())
    }
}
