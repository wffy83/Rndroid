// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/feature/DeviceConfigParameterProvider.java
// Copyright (C) 2023 The Android Open Source Project

//! Android 14 display.feature.DeviceConfigParameterProvider, over the shared DeviceConfig.
#![allow(missing_docs)]
use native_device_config_read::{NativeDeviceConfigListenerRegistration,
    NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use std::sync::Arc;
const NAMESPACE: &str = "display_manager";
pub struct DeviceConfigParameterProvider { config: SystemServerDeviceConfig }
impl DeviceConfigParameterProvider {
    /// Original constructor only retains DeviceConfigInterface; no provider lookup or read.
    pub fn new(config: SystemServerDeviceConfig) -> Self { Self { config } }
    pub fn disable_screen_wake_locks_while_cached(&self) -> binder::Result<bool> {
        self.config.get_boolean_snapshot(NAMESPACE, "disable_screen_wake_locks_while_cached", true)
            .map(|snapshot| snapshot.value)
    }
    pub fn add_on_properties_changed_listener(&self, executor: HandlerExecutor,
        listener: Arc<dyn Fn(NativeDeviceConfigProperties) -> Result<(), CallbackFailure> + Send + Sync>)
        -> binder::Result<NativeDeviceConfigListenerRegistration> {
        self.config.register_handler_namespace_listener(NAMESPACE, executor, listener)
    }
}
