// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOps-owned clients for the Settings inputs reached by API-34 `systemReady`.
//!
//! The source retains clones of system_server's one ContentResolver and DeviceConfig client. It
//! owns only AppOps' two ContentObserver registrations and one DeviceConfig listener lifetime;
//! it creates no Settings authority, cache, executor, or thread.

use super::system_server::{
    AppOpsDiscreteHistoryListener, AppOpsDiscreteHistoryProperties, AppOpsGlobalSettingListener,
    AppOpsLiveSettingsRegistration, AppOpsLiveSettingsSource, AppOpsLiveSettingsRead,
};
use native_framework::native_async_task_executor::{AsyncTaskExecutor, Executor};
use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentObserverChange, ContentObserverRegistration,
    ContentObserverServiceEndpoint, ContentObserverTransport, NativeContentObserverTransport,
};
use native_framework::native_content_settings_client::NativeAppOpsGlobalSettingsClient;
use native_framework::native_handler_runtime::HandlerExecutor;
use native_settings_client::{
    NativeDeviceConfigProperties,
    DEVICE_CONFIG_NAMESPACE_PRIVACY,
};
use native_device_config_read::{NativeDeviceConfigListenerRegistration};
use native_device_config_system_server::SystemServerDeviceConfig;
use std::sync::Arc;

const PLATFORM_TARGET_SDK: i32 = 34;
const DISCRETE_HISTORY_CUTOFF: &str = "discrete_history_cutoff_millis";
const DISCRETE_HISTORY_QUANTIZATION: &str = "discrete_history_quantization_millis";
const DISCRETE_HISTORY_OP_FLAGS: &str = "discrete_history_op_flags";
const DISCRETE_HISTORY_OPS_CSLIST: &str = "discrete_history_ops_cslist";

struct AppOpsContentRegistration {
    _registration: ContentObserverRegistration,
}

impl AppOpsLiveSettingsRegistration for AppOpsContentRegistration {}

struct AppOpsDeviceConfigRegistration {
    _registration: NativeDeviceConfigListenerRegistration,
}

impl AppOpsLiveSettingsRegistration for AppOpsDeviceConfigRegistration {}

/// Exact Settings/DeviceConfig projection consumed by the one AppOps authority.
pub struct NativeAppOpsLiveSettingsSource {
    global: NativeAppOpsGlobalSettingsClient,
    content_service: Arc<dyn ContentObserverServiceEndpoint>,
    device_config: SystemServerDeviceConfig,
}

impl NativeAppOpsLiveSettingsSource {
    /// Joins the existing shared clients without creating or resolving another authority.
    pub fn new(
        global: NativeAppOpsGlobalSettingsClient,
        content_service: Arc<dyn ContentObserverServiceEndpoint>,
        device_config: SystemServerDeviceConfig,
    ) -> Self {
        Self {
            global,
            content_service,
            device_config,
        }
    }
}

impl AppOpsLiveSettingsSource for NativeAppOpsLiveSettingsSource {
    fn observe_app_ops_constants_then_read(
        &self,
        executor: HandlerExecutor,
        listener: Arc<dyn AppOpsGlobalSettingListener>,
    ) -> Result<AppOpsLiveSettingsRead<Option<String>>, String> {
        let global = self.global.clone();
        let observer = NativeContentObserverTransport::new(
            allocate_content_observer_id(),
            Some(Arc::new(executor)),
            Arc::new(move |_change: ContentObserverChange| {
                listener.on_setting_changed(global.app_ops_constants());
            }),
        )
        .map_err(|error| format!("constructing APP_OPS_CONSTANTS observer: {error}"))?;
        let observer: Arc<dyn ContentObserverTransport> = observer;
        let registration = self.global.register_app_ops_constants_observer(
            Arc::clone(&self.content_service),
            observer,
            PLATFORM_TARGET_SDK,
        )?;
        let value = self.global.app_ops_constants();
        Ok(AppOpsLiveSettingsRead {
            registration: Box::new(AppOpsContentRegistration {
                _registration: registration,
            }),
            initial: value,
        })
    }

    fn observe_appop_history_parameters_then_read(
        &self,
        executor: HandlerExecutor,
        listener: Arc<dyn AppOpsGlobalSettingListener>,
    ) -> Result<AppOpsLiveSettingsRead<Option<String>>, String> {
        let global = self.global.clone();
        let observer = NativeContentObserverTransport::new(
            allocate_content_observer_id(),
            Some(Arc::new(executor)),
            Arc::new(move |_change: ContentObserverChange| {
                listener.on_setting_changed(global.appop_history_parameters());
            }),
        )
        .map_err(|error| format!("constructing APPOP_HISTORY_PARAMETERS observer: {error}"))?;
        let observer: Arc<dyn ContentObserverTransport> = observer;
        let registration = self.global.register_appop_history_parameters_observer(
            Arc::clone(&self.content_service),
            observer,
            PLATFORM_TARGET_SDK,
        )?;
        let value = self.global.appop_history_parameters();
        Ok(AppOpsLiveSettingsRead {
            registration: Box::new(AppOpsContentRegistration {
                _registration: registration,
            }),
            initial: value,
        })
    }

    fn observe_discrete_history_then_read(
        &self,
        executor: Arc<AsyncTaskExecutor>,
        listener: Arc<dyn AppOpsDiscreteHistoryListener>,
    ) -> Result<AppOpsLiveSettingsRead<AppOpsDiscreteHistoryProperties>, String> {
        let listener = Arc::new(move |properties: NativeDeviceConfigProperties| {
            listener.on_properties_changed(Ok(discrete_properties(properties)));
        });
        let executor: Arc<dyn Executor> = executor;
        let registration = self
            .device_config
            .register_namespace_listener(DEVICE_CONFIG_NAMESPACE_PRIVACY, executor, listener)
            .map_err(|error| format!("registering privacy DeviceConfig listener: {error}"))?;
        let initial = self
            .device_config
            .read_properties(DEVICE_CONFIG_NAMESPACE_PRIVACY, &[])
            .map(discrete_properties)
            .map_err(|error| format!("reading privacy DeviceConfig properties: {error}"));
        Ok(AppOpsLiveSettingsRead {
            registration: Box::new(AppOpsDeviceConfigRegistration {
                _registration: registration,
            }),
            initial,
        })
    }
}

fn discrete_properties(
    properties: NativeDeviceConfigProperties,
) -> AppOpsDiscreteHistoryProperties {
    AppOpsDiscreteHistoryProperties {
        cutoff_millis: properties
            .properties
            .get(DISCRETE_HISTORY_CUTOFF)
            .cloned()
            .flatten(),
        quantization_millis: properties
            .properties
            .get(DISCRETE_HISTORY_QUANTIZATION)
            .cloned()
            .flatten(),
        op_flags: properties
            .properties
            .get(DISCRETE_HISTORY_OP_FLAGS)
            .cloned()
            .flatten(),
        ops_cslist: properties
            .properties
            .get(DISCRETE_HISTORY_OPS_CSLIST)
            .cloned()
            .flatten(),
    }
}
