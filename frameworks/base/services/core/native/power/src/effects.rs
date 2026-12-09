// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original Injector.createClock: stateless SystemClock calls, not a supplied service
// or a private clock/time origin. Both calls use the already-shared runtime owner.
pub(in crate::native_power) struct Clock;

impl Clock {
    pub(in crate::native_power) fn uptime_millis(&self) -> i64 {
        native_framework::native_handler_runtime::uptime_millis() as i64
    }

    pub(in crate::native_power) fn elapsed_realtime_millis(&self) -> i64 {
        native_framework::native_handler_runtime::elapsed_realtime_millis() as i64
    }
}

/// Existing C++ system-suspend and PowerHalController owners, exposed without JNI.
pub trait NativePowerEffects: Send + Sync {
    /// The original nativeInit global reference, bound to this same constructed PMS.
    fn initialize(&self, service: std::sync::Arc<once_cell::sync::OnceCell<
        std::sync::Arc<crate::native_power::NativePowerAuthority>>>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    fn acquire_suspend_blocker(&self, name: &str) -> Result<(), String>;
    fn release_suspend_blocker(&self, name: &str) -> Result<(), String>;
    fn set_auto_suspend(&self, enabled: bool) -> Result<(), String>;
    fn set_power_boost(&self, boost: i32, duration_millis: i32) -> Result<(), String>;
    fn set_power_mode(&self, mode: i32, enabled: bool) -> Result<bool, String>;
    fn force_suspend(&self) -> Result<bool, String>;
}

pub trait ShutdownEffects: Send + Sync {
    /// Records the Binder caller before Power clears its calling identity.
    fn record_checkpoint(&self, calling_pid: i32, reason: Option<&str>) -> Result<(), crate::native_power::PowerError>;
    fn reboot(&self, confirm: bool, reason: Option<&str>, wait: bool,
        system_ready: bool) -> Result<(), crate::native_power::PowerError>;
    fn reboot_safe_mode(&self, confirm: bool, wait: bool,
        system_ready: bool) -> Result<(), crate::native_power::PowerError>;
    fn shutdown(&self, confirm: bool, reason: Option<&str>, wait: bool,
        system_ready: bool) -> Result<(), crate::native_power::PowerError>;
    fn crash_system_server(&self, message: &str) -> !;
    fn last_shutdown_reason(&self) -> Result<i32, crate::native_power::PowerError>;
}

pub trait PowerScheduler: Send + Sync {
    /// Posts on system_server's already-existing main Looper.
    fn post_main(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), String>;
}

// Only dependencies retained by the early Power instance. The staged shutdown and policy
// operations take their mandatory owner edges at the operation boundary: neither is invoked
// by the AOSP constructor/onStart. This does not make those operations implemented or optional.
pub struct PowerConstructionDependencies {
    /// SystemServer's existing immutable core-recovery diagnostic selection.
    /// Only the explicitly deferred wakeup statistics consume this profile bit.
    pub core_diagnostic: bool,
    /// The original service Context, retained with its existing Resources/service cache.
    pub context: native_framework::native_context_impl::NativeApplicationContext,
    pub settings: native_framework::native_content_settings_client::NativePowerSettingsClient,
    /// Existing Context/ActivityThread handles, used only at the original systemReady calls.
    pub main_handler: native_framework::native_handler_runtime::Handler,
    pub device_config: native_device_config_system_server::SystemServerDeviceConfig,
    /// The already-created system ActivityThread used by Context.registerReceiver.
    /// Broadcast ownership remains in AMS; Power retains only its registrations.
    pub activity_thread: std::sync::Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>,
}
