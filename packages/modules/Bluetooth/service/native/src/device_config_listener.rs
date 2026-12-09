// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

//! BluetoothDeviceConfigListener.java

use super::device_config_change_tracker::{ChangeTracker, NAMESPACE};
use native_device_config_read::{
    NativeDeviceConfigChangeListener, NativeDeviceConfigListenerRegistration,
};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{Executor, ExecutorError, ExecutorTask};
use std::sync::{Arc, Mutex};

const TAG: &str = "BluetoothDeviceConfigListener";

/// The listener uses the original direct Executor. Only the manager's existing
/// onInitFlagsChanged callback may enqueue work on its Bluetooth Handler.
struct InlineExecutor;

impl Executor for InlineExecutor {
    fn execute(&self, task: ExecutorTask) -> Result<(), ExecutorError> {
        task();
        Ok(())
    }
}

/// Read the namespace before registering the Bluetooth manager's one listener.
/// DeviceConfig retains the listener for the service lifetime. The callback
/// retains the supplied manager route and no listener registration.
pub fn register(
    config: &SystemServerDeviceConfig,
    on_init_flags_changed: impl Fn() + Send + Sync + 'static,
) -> binder::Result<NativeDeviceConfigListenerRegistration> {
    let properties = config.read_properties(NAMESPACE, &[])?;
    let tracker = Mutex::new(ChangeTracker::new(&properties.properties));
    let listener: Arc<dyn NativeDeviceConfigChangeListener> =
        Arc::new(move |properties: native_device_config_read::NativeDeviceConfigProperties| {
            let restart = tracker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .should_restart_when_properties_updated(
                    &properties.namespace,
                    &properties.properties,
                );
            if restart {
                log::debug!(target: TAG, "Properties changed, enqueuing restart");
                on_init_flags_changed();
            } else {
                log::debug!(target: TAG, "All properties unchanged, skipping restart");
            }
        });
    config.register_namespace_listener(NAMESPACE, Arc::new(InlineExecutor), listener)
}
