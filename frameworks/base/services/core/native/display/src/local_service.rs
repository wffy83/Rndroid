// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DisplayManagerService.LocalService under the original process-wide LocalServices key.
use crate::display_service::service::DisplayManagerService;
use native_framework::native_display_info::{DisplayInfo, DisplayInfoWire, RefreshRateRange};
use native_framework::native_display_manager_internal::{
    DisplayGroupListenerHandle, DisplayPowerCallbacksHandle, DisplayPowerRequest,
    DisplayProperties, RefreshRateLimitation, SensorManagerReference,
};
use native_framework::native_handler_runtime::{CallbackFailure, Handler};
use native_framework::native_local_services::{self, DuplicateService};
use native_framework::native_surface_control_client::Transaction;
use std::{collections::BTreeMap, sync::Arc};

const SERVICE: &str = "android.hardware.display.DisplayManagerInternal";
type Result<T> = std::result::Result<T, CallbackFailure>;

pub(crate) struct DisplayManagerInternal(Arc<DisplayManagerService>);

impl DisplayManagerInternal {
    pub(crate) fn get() -> Option<Self> {
        native_local_services::get_typed_service(SERVICE).map(|owner| {
            Self(owner.downcast().expect("DisplayManagerInternal registration"))
        })
    }

    pub(crate) fn on_early_interactivity_change(&self, interactive: bool) -> Result<()> {
        self.0.on_early_interactivity_change(interactive).map_err(original_failure)
    }

    pub(crate) fn refresh_rate_for_display_and_sensor(&self, display: i32,
        name: Option<&str>, kind: Option<&str>) -> Result<Option<RefreshRateRange>> {
        self.0.refresh_rate_for_display_and_sensor(display, name, kind).map_err(original_failure)
    }

    pub(crate) fn refresh_rate_limitations(&self, display: i32)
        -> Result<Option<Arc<Vec<RefreshRateLimitation>>>> {
        self.0.refresh_rate_limitations(display).map_err(original_failure)
    }

    pub(crate) fn refresh_rate_switching_type(&self) -> i32 {
        self.0.refresh_rate_switching_type()
    }

    pub(crate) fn request_power_state(&self, group: i32, request: &DisplayPowerRequest,
        wait: bool) -> Result<bool> {
        self.0.request_power_state(group, request, wait).map_err(CallbackFailure::from_boxed)
    }

    pub(crate) fn proximity_sensor_available(&self) -> Result<bool> {
        self.0.proximity_sensor_available().map_err(CallbackFailure::from_boxed)
    }

    pub(crate) fn ignore_proximity_sensor_until_changed(&self) -> Result<()> {
        self.0.ignore_proximity_until_changed().map_err(CallbackFailure::from_boxed)
    }

    pub(crate) fn init_power_management(&self, callbacks: &DisplayPowerCallbacksHandle,
        handler: &Handler, sensors: &SensorManagerReference) -> Result<()> {
        self.0.init_power_management(callbacks.clone(), handler.clone(), sensors.clone())
            .map_err(CallbackFailure::from_boxed)
    }

    pub(crate) fn register_display_group_listener(&self, listener: &DisplayGroupListenerHandle) {
        self.0.register_display_group_listener(listener.clone());
    }

    pub(crate) fn unregister_display_group_listener(&self, listener: &DisplayGroupListenerHandle) {
        self.0.unregister_display_group_listener(listener);
    }

    pub(crate) fn display_info(&self, id: i32) -> Result<Option<DisplayInfo>> {
        // LocalService uses Process.myUid without clearing the caller's Binder identity.
        self.0.display_info_for_uid(id, unsafe { libc::getuid() } as i32)
            .map(|info| info.as_deref().map(copy_display_info))
            .map_err(|error| CallbackFailure::from_boxed(Box::new(error)))
    }

    pub(crate) fn non_override_display_info(&self, id: i32) -> Result<Option<DisplayInfo>> {
        let mut value = None;
        self.0.with_non_override_display_info(id, |info| {
            value = info.as_ref().map(copy_display_info);
        });
        Ok(value)
    }

    pub(crate) fn set_display_info_override_from_window_manager(&self, id: i32,
        info: Option<&DisplayInfo>) -> Result<()> {
        let info = info.map(copy_display_info);
        self.0.set_display_info_override_from_window_manager(id, info.as_ref())
            .map_err(CallbackFailure::from_boxed)
    }

    pub(crate) fn perform_traversal(&self, transaction: &mut Transaction) -> Result<()> {
        self.0.perform_traversal(&mut transaction.borrowed())
            .map_err(CallbackFailure::from_boxed)
    }

    pub(crate) fn set_display_properties(&self, properties: &DisplayProperties) -> Result<()> {
        self.0.set_display_properties(properties).map_err(CallbackFailure::from_boxed)
    }

    pub(crate) fn display_id_to_mirror(&self, id: i32) -> Result<i32> {
        self.0.display_id_to_mirror(id).map_err(CallbackFailure::from_boxed)
    }

    pub(crate) fn possible_display_info(&self, id: i32) -> Result<Vec<DisplayInfo>> {
        self.0.possible_display_infos(id)
            .map(|infos| infos.iter().map(copy_display_info).collect())
            .map_err(CallbackFailure::from_boxed)
    }

    pub(crate) fn display_group_ids(&self) -> Result<Vec<i32>> {
        self.0.display_group_ids().map_err(CallbackFailure::from_boxed)
    }

    pub(crate) fn set_display_access_uids_empty(&self) {
        self.0.set_display_access_uids(&BTreeMap::new());
    }

    pub(crate) fn require_absent_display_window_policy_controller(&self, id: i32) -> Result<()> {
        self.0.require_absent_display_window_policy_controller(id).map_err(CallbackFailure::from_boxed)
    }
}

fn original_failure(error: Box<dyn std::error::Error + Send + Sync>) -> CallbackFailure {
    match error.downcast::<CallbackFailure>() {
        Ok(original) => *original,
        Err(original) => CallbackFailure::from_boxed(original),
    }
}

fn copy_display_info(info: &DisplayInfo) -> DisplayInfo {
    // Keep the current LocalService snapshot fields and defensive copy semantics.
    let snapshot = DisplayInfoWire::borrow(info);
    unsafe { snapshot.wire.copy_value() }
}

pub(super) fn publish(owner: Arc<DisplayManagerService>) -> std::result::Result<(), DuplicateService> {
    match native_local_services::add_typed_service(SERVICE, owner) {
        0 => Ok(()),
        _ => Err(DuplicateService),
    }
}
