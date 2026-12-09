// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original persisted LauncherAppWidgetInfo fields; no Widget service is invented.
use super::item_info::ItemInfo;
use native_component_name_sdk::ComponentName;

pub const NO_ID: i32 = -1;
pub const CUSTOM_WIDGET_ID: i32 = -100;
pub struct LauncherAppWidgetInfo {
    pub info: ItemInfo,
    pub app_widget_id: i32,
    pub provider_name: Option<ComponentName>,
    pub restore_status: i32,
    pub install_progress: i32,
    pub bind_options: Option<native_bundle_object_client::Bundle>,
    pub options: i32,
    pub source_container: i32,
    pub(crate) widget_features: i32,
    pub(crate) notified_initial_size: bool,
}
impl LauncherAppWidgetInfo {
    pub fn new(process_user: i32, app_widget_id: i32,
        provider_name: Option<ComponentName>) -> Result<Self, native_handler_runtime::CallbackFailure> {
        let mut info = ItemInfo::new(process_user)?;
        info.item_type = if app_widget_id <= CUSTOM_WIDGET_ID {
            crate::launcher_settings::ITEM_TYPE_CUSTOM_APPWIDGET
        } else { crate::launcher_settings::ITEM_TYPE_APPWIDGET };
        info.span_x = -1;
        info.span_y = -1;
        Ok(Self { info, app_widget_id, provider_name, restore_status: 0, install_progress: -1,
            bind_options: None, options: 0, source_container: crate::launcher_settings::CONTAINER_UNKNOWN,
            widget_features: -1, notified_initial_size: false })
    }
}
