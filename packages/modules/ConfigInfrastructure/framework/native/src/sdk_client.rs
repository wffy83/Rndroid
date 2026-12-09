// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure DeviceConfig SDK interfaces and immutable values; all class policy stays in its APEX.
pub use native_device_config_values::*;
pub use native_device_config_sdk_abi::AppError;
use native_device_config_sdk_abi::listener_abi;
#[path = "app_sdk_client.rs"]
mod app;
pub use app::{ApplicationDeviceConfig, get_property, get_boolean};
#[path = "listeners_client.rs"]
mod listeners;
pub use listeners::{HandlerListener, NativeDeviceConfigChangeListener, NativeDeviceConfigListenerRegistration};
/// Consumer-local Executor override for the original listener API.
pub use listeners::{register_handler_namespace_listener, register_namespace_listener};
/// Static current-Application registration preserving the original first-namespace lookup order.
pub use listeners::register_current_namespace_listener;
/// Actual selected DeviceConfig API, without a client-side parser or permission/cache state.
pub trait DeviceConfigInterface: Send + Sync {
    /// Original getProperty.
    fn get_string(&self, namespace: &str, name: &str) -> binder::Result<Option<String>>;
    /// Original getInt.
    fn get_int(&self, namespace: &str, name: &str, default: i32) -> binder::Result<i32>;
    /// Original getFloat.
    fn get_float(&self, namespace: &str, name: &str, default: f32) -> binder::Result<f32>;
    /// Original getBoolean.
    fn get_boolean(&self, namespace: &str, name: &str, default: bool) -> binder::Result<bool>;
    /// Original getLong.
    fn get_long(&self, namespace: &str, name: &str, default: i64) -> binder::Result<i64>;
}
/// Immutable Properties API operations delegated to the one original class implementation.
pub trait DeviceConfigPropertiesExt {
    /// Original Properties.getInt.
    fn get_int(&self, name: &str, default: i32) -> i32;
    /// Original Properties.getLong.
    fn get_long(&self, name: &str, default: i64) -> i64;
    /// Original Properties.getFloat.
    fn get_float(&self, name: &str, default: f32) -> f32;
    /// Original Properties.getBoolean.
    fn get_boolean(&self, name: &str, default: bool) -> bool;
}
impl DeviceConfigPropertiesExt for NativeDeviceConfigProperties {
    fn get_int(&self, name: &str, default: i32) -> i32 { native_device_config_properties::get_int(&self.properties, name, default) }
    fn get_long(&self, name: &str, default: i64) -> i64 { native_device_config_properties::get_long(&self.properties, name, default) }
    fn get_float(&self, name: &str, default: f32) -> f32 { native_device_config_properties::get_float(&self.properties, name, default) }
    fn get_boolean(&self, name: &str, default: bool) -> bool { native_device_config_properties::get_boolean(&self.properties, name, default) }
}
