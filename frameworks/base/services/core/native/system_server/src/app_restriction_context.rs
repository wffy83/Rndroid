// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original AMS Context, passed by reference into its AppRestrictionController.
use crate::native_activity_manager_runtime::app_battery_tracker::AppBatteryPolicyResources;
use crate::native_activity_manager_runtime::app_restriction_controller::{
    AppRestrictionContext, AppRestrictionNotificationManager,
};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextNotificationManager};
use std::sync::Arc;

pub(crate) struct AppRestrictionSystemContext(pub NativeApplicationContext);
struct NotificationReference {
    _manager: NativeContextNotificationManager,
}
impl AppRestrictionNotificationManager for NotificationReference {}
impl AppRestrictionContext for AppRestrictionSystemContext {
    fn system_application_uid(&self, package: &str) -> Result<Option<i32>, String> {
        self.0.package_manager().map_err(|error| error.to_string())?
            .ok_or_else(|| "AppRestriction Context PackageManager unavailable".to_owned())?
            .system_application_uid(package).map_err(|error| error.to_string())
    }
    fn notification_manager(&self) -> Result<Option<Arc<dyn AppRestrictionNotificationManager>>, String> {
        self.0.notification_manager().map(|manager| manager.map(|manager| {
            Arc::new(NotificationReference { _manager: manager })
                as Arc<dyn AppRestrictionNotificationManager>
        })).map_err(|error| error.to_string())
    }
}
impl AppBatteryPolicyResources for AppRestrictionSystemContext {
    fn boolean(&self, id: u32) -> Result<bool, String> { self.0.system_context_boolean(id) }
    fn integer(&self, id: u32) -> Result<i32, String> { self.0.context_integer(id) }
    fn float_array(&self, id: u32) -> Result<Vec<f32>, String> {
        self.0.context_numeric_float_array(id, f32::NAN).map_err(|error| error.message)
    }
    fn is_low_ram_device_static(&self) -> Result<bool, String> {
        native_framework::native_activity_manager_framework_client::is_low_ram_device_static()
    }
}
