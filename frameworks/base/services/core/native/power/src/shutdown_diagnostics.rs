// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The one ShutdownThread metrics/checkpoint producer, with a mandatory PreRebootLogger edge.

#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

use crate::native_power::shutdown::{
    NativeShutdownCheckPoints, PreRebootLogFailure, ShutdownCheckpointDump,
    ShutdownDiagnosticsEffects, ShutdownRequest,
};
use crate::native_power::shutdown_checkpoint_dump::ActiveCheckpointDump;
use crate::native_power::shutdown_metrics::ShutdownMetrics;
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// The original Power-owned PreRebootLogger. Its producer performs the live Context/Settings/
/// PackageInstaller decision and classifies exceptions for ShutdownThread's original catch.
/// No missing producer may be replaced with a successful or empty implementation.
pub trait ShutdownPreRebootEffects: Send + Sync {
    fn log(&self) -> Result<(), PreRebootLogFailure>;
}

pub struct NativeShutdownDiagnostics {
    metrics: Arc<ShutdownMetrics>,
    pre_reboot: Arc<dyn ShutdownPreRebootEffects>,
}

impl NativeShutdownDiagnostics {
    pub fn new(pre_reboot: Arc<dyn ShutdownPreRebootEffects>) -> Arc<Self> {
        Arc::new(Self {
            metrics: Arc::new(ShutdownMetrics::new()),
            pre_reboot,
        })
    }
}

impl ShutdownCheckpointDump for ActiveCheckpointDump {
    fn wait(self: Box<Self>, timeout_millis: i64) {
        (*self).wait(timeout_millis);
    }
}

impl ShutdownDiagnosticsEffects for NativeShutdownDiagnostics {
    fn wall_time_millis(&self) -> i64 {
        native_system_time::current_time_millis()
    }

    fn start_checkpoint_dump(
        &self,
        checkpoints: Arc<NativeShutdownCheckPoints>,
    ) -> Result<Box<dyn ShutdownCheckpointDump>, CallbackFailure> {
        ActiveCheckpointDump::start(checkpoints)
            .map(|thread| Box::new(thread) as Box<dyn ShutdownCheckpointDump>)
    }

    fn log_pre_reboot(&self) -> Result<(), PreRebootLogFailure> {
        self.pre_reboot.log()
    }

    fn save_metrics(&self, request: &ShutdownRequest) -> Result<(), CallbackFailure> {
        match self.metrics.save(request) {
            Ok(()) => Ok(()),
            Err(error) if error.caught_io() => {
                self.report(&format!("Cannot save shutdown metrics: {error}"));
                Ok(())
            }
            Err(error) => Err(match error.into_policy_uncaught() {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(error) => CallbackFailure::new(error),
            }),
        }
    }

    fn metric_shutdown_start(&self) {
        self.metrics.shutdown_start();
    }
    fn metric_started(&self, key: &'static str) {
        self.metrics.started(key);
    }
    fn metric_ended(&self, key: &'static str) -> Result<(), CallbackFailure> {
        self.metrics.ended(key).map_err(CallbackFailure::new)
    }

    fn report(&self, message: &str) {
        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "ShutdownThread", message);
    }
}
