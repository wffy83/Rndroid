// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original SystemService Lifecycle owns the one canonical IMMS instance.
use crate::input_method::{binder_service, InputMethodManagerService};
#[cfg(target_os = "android")]
use native_framework::{native_context_impl, native_handler_runtime,
    native_framework_service_manager};
use native_context_impl::NativeApplicationContext;
use native_handler_runtime::CallbackFailure;
use crate::native_system_service::{SystemService, SystemServicePhaseFailure, TargetUser,
    PHASE_ACTIVITY_MANAGER_READY};
use std::sync::Arc;

/// Original SystemService wrapper retaining the one IMMS constructed for this Lifecycle.
pub struct Lifecycle { service: Arc<InputMethodManagerService> }
impl Lifecycle {
    /// SystemServer supplies its original Context and DeviceConfig authority. No publication
    /// or boot-phase work is moved ahead of the service's real constructor.
    pub fn new(context: NativeApplicationContext,
        config: &native_device_config_system_server::SystemServerDeviceConfig,
        activity_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>)
        -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self { service: InputMethodManagerService::new(context, config, activity_thread)? }))
    }

    fn start(&self) -> Result<(), CallbackFailure> {
        // LocalServices publication precedes the Binder publication; an exceptional second
        // operation does not roll back the original first registration or its service root.
        self.service.publish_local_service()?;
        let binder = binder_service::new(self.service.clone());
        native_framework_service_manager::add_service_with_options("input_method",
            binder, false, 1 | 4 | 16).map_err(|error| {
                let status = binder::Status::from_ndk_fields(error.exception_code,
                    error.transaction_error, error.service_specific_error,
                    Some(&error.message), None);
                native_binder_failure_sdk::status_to_callback_failure(status)
            })
    }
}

impl SystemService for Lifecycle {
    fn name(&self) -> &'static str {
        "com.android.server.inputmethod.InputMethodManagerService$Lifecycle"
    }
    fn on_start(&self) -> Result<(), String> { self.start().map_err(|error| error.to_string()) }
    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        self.start().map_err(SystemServicePhaseFailure::Original)
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.on_boot_phase_typed(phase).map_err(|error| match error {
            SystemServicePhaseFailure::Diagnostic(value) => value,
            SystemServicePhaseFailure::Original(value) => value.to_string(),
        })
    }
    fn on_boot_phase_typed(&self, phase: i32) -> Result<(), SystemServicePhaseFailure> {
        if phase == PHASE_ACTIVITY_MANAGER_READY {
            self.service.system_running().map_err(SystemServicePhaseFailure::Original)
        } else { Ok(()) }
    }
    fn on_user_unlocking(&self, user: &TargetUser) -> Result<(), String> {
        self.service.schedule_unlock_user(user.user_id() as i32)
            .map_err(|error| error.to_string())
    }
    fn on_user_unlocking_typed(&self, user: &TargetUser) -> Result<(), SystemServicePhaseFailure> {
        self.service.schedule_unlock_user(user.user_id() as i32)
            .map_err(SystemServicePhaseFailure::Original)
    }
    fn on_user_switching(&self, _from: Option<&TargetUser>, to: &TargetUser)
        -> Result<(), String> {
        self.service.schedule_switch_user(to.user_id() as i32).map_err(|error| error.to_string())
    }
}
