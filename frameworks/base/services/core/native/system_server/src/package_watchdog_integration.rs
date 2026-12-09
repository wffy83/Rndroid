// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Thin AMS constructor wiring; PackageWatchdog retains its policy and recovery authority.
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::Handler;
use crate::native_package_watchdog::{ConnectivityHealthAuthority, ContextHealthCheckConnector,
    NativePackageWatchdog, NativePackageWatchdogDependencies, PackageWatchdogError,
    WatchdogClock, WatchdogSystemProperties};
use std::{path::PathBuf, sync::Arc};

struct SystemClock;
impl WatchdogClock for SystemClock {
    fn uptime_millis(&self) -> i64 { native_framework::native_handler_runtime::uptime_millis() as i64 }
}
struct SystemProperties;
impl WatchdogSystemProperties for SystemProperties {
    fn get_i64(&self, name: &str, default: i64) -> Result<i64, PackageWatchdogError> {
        Ok(native_framework::native_system_properties::get_long(name, default)?)
    }
    fn get_i32(&self, name: &str, default: i32) -> Result<i32, PackageWatchdogError> {
        Ok(native_framework::native_system_properties::get_int(name, default)?)
    }
    fn get_string(&self, name: &str, default: &str) -> Result<String, PackageWatchdogError> {
        let value = native_framework::native_system_properties::get(name)?;
        Ok(if value.is_empty() { default.to_owned() } else { value })
    }
    fn set(&self, name: &str, value: &str) -> Result<(), PackageWatchdogError> {
        native_framework::native_system_properties_values_owner::SystemProperties::set_str(name, value).map_err(|original|
            Box::new(native_framework::native_property_invalidated_cache::property_write_failure(original))
                as PackageWatchdogError)
    }
}

pub fn construct(activity_thread: &Arc<NativeSystemActivityThread>,
    device_config: &SystemServerDeviceConfig, constructor_handler: &Handler,
    background_handler: Handler) -> Result<Arc<NativePackageWatchdog>, PackageWatchdogError> {
    let context = activity_thread.system_ui_context(0)?;
    NativePackageWatchdog::new(NativePackageWatchdogDependencies {
        // Environment.getDataDirectory and getMetadataDirectory; preserve an explicit
        // ANDROID_DATA value, including empty, rather than inventing path validation.
        data_root: std::env::var_os("ANDROID_DATA").map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/data")),
        metadata_root: PathBuf::from("/metadata"),
        short_handler: constructor_handler.create_handler(false, false),
        long_handler: background_handler,
        clock: Arc::new(SystemClock),
        system_properties: Arc::new(SystemProperties),
        packages: None, // Queried only on later failure/mitigation paths, not initial binding.
        context: context.clone(),
        device_config: device_config.with_context(context.for_application_attach()),
        main_handler: activity_thread.main_thread_handler(),
        explicit_health_connector: Arc::new(ContextHealthCheckConnector::new(
            Arc::clone(activity_thread), context)),
        connectivity: Arc::new(ConnectivityHealthAuthority::get_instance()),
    })
}
