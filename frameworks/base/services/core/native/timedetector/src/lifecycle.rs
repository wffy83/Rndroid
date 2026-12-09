// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TimeDetectorService.Lifecycle over the existing time-detection owners.
use crate::time_detector_service::TimeDetectorService;
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use super::NativeTimeDetectorSettingsClient;
use native_framework::native_context_impl::NativeApplicationContext;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::CallbackFailure;
use crate::native_system_service::{SystemService, SystemServicePhaseFailure};
use std::sync::Arc;

/// Lifecycle construction retains only dependencies; service creation/publication is onStart.
pub struct TimeDetectorLifecycle {
    context: NativeApplicationContext,
    thread: Arc<NativeSystemActivityThread>,
    settings: NativeTimeDetectorSettingsClient,
    device_config: SystemServerDeviceConfig,
}

impl TimeDetectorLifecycle {
    /// Receives the original system Context/ActivityThread and shared Settings/DeviceConfig.
    pub fn new(context: NativeApplicationContext, thread: Arc<NativeSystemActivityThread>,
        settings: NativeTimeDetectorSettingsClient, device_config: SystemServerDeviceConfig)
        -> Self {
        Self { context, thread, settings, device_config }
    }
}

impl SystemService for TimeDetectorLifecycle {
    fn name(&self) -> &'static str { "com.android.server.timedetector.TimeDetectorService$Lifecycle" }

    fn on_start(&self) -> Result<(), String> {
        self.on_start_typed().map_err(|error| format!("{error:?}"))
    }

    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        // The original lifecycle keeps no separate service field: LocalServices and the
        // published Binder retain the objects created by this original onStart sequence.
        TimeDetectorService::start(self.context.clone(), &self.thread,
            self.settings.clone(), self.device_config.clone()).map(|_| ()).map_err(|error| {
                let error = match error.downcast::<CallbackFailure>() {
                    Ok(original) => return SystemServicePhaseFailure::Original(*original),
                    Err(error) => error,
                };
                match error.downcast::<binder::Status>() {
                    Ok(status) => SystemServicePhaseFailure::Original(
                        native_framework::native_binder_death::failure::status_to_callback_failure(*status)),
                    Err(error) => SystemServicePhaseFailure::Original(
                        CallbackFailure::from_boxed(error)),
                }
            })
    }
}
