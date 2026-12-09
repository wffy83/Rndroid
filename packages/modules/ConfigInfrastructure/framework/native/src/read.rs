// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DeviceConfig's reached system-server string/int/float getters. The caller supplies its
//! existing process-wide Settings client and system application Context; no new connection,
//! registry, cached values or listener thread is created by this facade. The underlying
//! Native Settings transport's generation caching remains outside this projection.
#![allow(missing_docs)]
use crate::native_core_oj::native_decimal_parse;
use crate::native_long;
use native_utf16::EncodeUtf16 as _;
use native_device_config_sdk_abi::listener_abi;
#[path = "listeners.rs"]
mod listeners;
pub(super) use listeners::{ObserverConfigReader, add_listener, add_listener_deferred,
    app_reader, app_reader_current};
// Properties is already the payload of this Framework API. Consumers need not depend on
// SettingsProvider's client merely to name that payload; no state/authority is moved here.
use native_device_config_values::{MonitorCallback, NativeDeviceConfigProperties};
/// Original DeviceConfig.setMonitorCallback is only Settings.Config delegation. The supplied
/// executor is the actual selected newSingleThreadExecutor, not a Config-owned queue.
pub fn set_monitor_callback(
    resolver: &crate::native_content_runtime::ContentResolverClient,
    executor: std::sync::Arc<crate::native_thread_pool_executor::SingleThreadExecutor>,
    callback: std::sync::Arc<dyn MonitorCallback>)
    -> Result<(), crate::native_handler_runtime::CallbackFailure> {
    crate::native_content_settings_client::config_monitor::set_monitor_callback(
        resolver, executor, callback)
}
use native_application_context_sdk::ApplicationReference as Application;
type ContentError = native_settings_config_sdk::AppError;

/// DeviceConfig.getProperties through Settings.Config's original app ContentResolver path.
/// The app retains its ContextImpl resolver; this facade retains no provider or value cache.
#[derive(Clone)]
pub(super) struct ApplicationDeviceConfig {
    application: Application,
    user_id: i32,
}
impl ApplicationDeviceConfig {
    pub(super) fn new(application: Application, user_id: i32) -> Self {
        Self {
            application,
            user_id,
        }
    }

    fn user_id(&self) -> i32 {
        self.user_id
    }

    fn application(&self) -> &Application { &self.application }

    /// Settings.Config.getStrings through this Application's original resolver. An empty names
    /// slice reads the whole namespace, as DeviceConfig's ContentObserver.handleChange does.
    pub(super) fn read_properties(
        &self,
        namespace: &str,
        names: &[&str],
    ) -> Result<NativeDeviceConfigProperties, ContentError> {
        native_settings_config_sdk::app_properties(&self.application, self.user_id, namespace, names)
    }
    pub(super) fn read_property(
        &self,
        namespace: &str,
        name: &str,
    ) -> Result<Option<String>, ContentError> {
        Ok(self
            .read_properties(namespace, &[name])?
            .properties
            .remove(name)
            .flatten())
    }

    pub(super) fn get_boolean(
        &self,
        namespace: &str,
        name: &str,
        default: bool,
    ) -> Result<bool, ContentError> {
        Ok(self
            .read_property(namespace, name)?
            .map_or(default, |value| value.eq_ignore_ascii_case("true")))
    }

    /// Original app-process DeviceConfig.getInt: read the live property through this
    /// Application's ContentResolver, then default only for absent or malformed integers.
    pub(super) fn get_int(&self, namespace: &str, name: &str, default: i32) -> Result<i32, ContentError> {
        let Some(value) = self.read_property(namespace, name)? else { return Ok(default); };
        match native_decimal_parse::i32_from_utf16(&value.to_utf16_vec()) {
            Some(value) => Ok(value),
            None => {
                malformed("integer", namespace, name);
                Ok(default)
            }
        }
    }

    pub(super) fn get_long(&self, namespace: &str, name: &str, default: i64) -> Result<i64, ContentError> {
        let Some(value) = self.read_property(namespace, name)? else { return Ok(default); };
        match native_long::parse_decimal(&value.to_utf16_vec()) {
            Some(value) => Ok(value),
            None => {
                malformed("long", namespace, name);
                Ok(default)
            }
        }
    }
}

pub(super) fn malformed(kind: &str, namespace: &str, name: &str) {
    native_log_sdk::error("DeviceConfig",
        &format!("Parsing {kind} failed for {namespace}:{name}"),
    );
}
