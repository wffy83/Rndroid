// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Lifecycle.onStart order: construct (publishing external), assign mService,
//! then publish vibrator_manager. Phase 500 is still an explicit unfinished path.
use super::{ConstructionFailure, VibratorManagerService};
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use crate::native_system_service::SystemService;
use std::sync::{Arc, Mutex};

pub struct Lifecycle {
    thread: Arc<NativeSystemActivityThread>,
    settings: NativeSettingsIntClient,
    service: Mutex<Option<Arc<VibratorManagerService>>>,
    // SystemService's existing String error API cannot yet carry a Throwable. Preserve
    // the original producer instead of destroying it during diagnostic formatting. This
    // does NOT implement the still-missing outer RuntimeException/cause reporting chain.
    failure: Mutex<Option<ConstructionFailure>>,
}
impl Lifecycle {
    /// No owner construction, service query or publication occurs before onStart.
    /// # Safety
    /// SystemServer calls onStart on its prepared original main Looper, with process
    /// uncaught handlers installed and the same Context's retained Settings resolver.
    pub unsafe fn new(thread: Arc<NativeSystemActivityThread>, settings: NativeSettingsIntClient) -> Self {
        Self { thread, settings, service: Mutex::new(None), failure: Mutex::new(None) }
    }
    fn start(&self) -> Result<(), ConstructionFailure> {
        let service = unsafe { VibratorManagerService::construct(
            self.thread.application_context(), self.settings.clone(), &self.thread)? };
        let previous = self.service.lock().expect("Lifecycle service").replace(service.clone());
        drop(previous);
        native_framework::native_framework_service_manager::add_service("vibrator_manager",
            service.binder_for_publication()).map_err(ConstructionFailure::Publication)
    }
}
impl SystemService for Lifecycle {
    fn name(&self) -> &'static str { "com.android.server.vibrator.VibratorManagerService$Lifecycle" }
    fn on_start(&self) -> Result<(), String> {
        self.start().map_err(|error| {
            let message = error.to_string();
            let old = self.failure.lock().expect("Lifecycle failure").replace(error);
            drop(old);
            message
        })
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        if phase != 500 { return Ok(()); }
        // Do not invent successful systemReady, advance the next phase, or suppress this
        // missing mandatory behavior. Settings/Input and updateServiceState must be ported
        // before this original entry can be executed and accepted.
        Err("Native VibratorManagerService.systemReady phase 500 not implemented".into())
    }
}
