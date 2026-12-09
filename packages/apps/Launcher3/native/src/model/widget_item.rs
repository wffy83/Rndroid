// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WidgetItem metadata wrapper; labels/icons are loaded by the same
//! Launcher IconCache and canonical Framework provider/activity objects.
use crate::{icons::{component_with_label_and_icon::ComponentWithLabelAndIcon, icon_cache::IconCache},
    invariant_device_profile::InvariantDeviceProfile, pm::shortcut_config_activity_info::ShortcutConfigActivityInfo,
    util::component_key::ComponentKey, widget::launcher_app_widget_provider_info::LauncherAppWidgetProviderInfo};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, PackageManager};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

pub struct WidgetItem {
    pub key: ComponentKey,
    // Original ComponentKey.user object plus its immutable existing key projection.
    pub original_user: super::data::item_info::ItemUser,
    pub widget_info: Option<Arc<LauncherAppWidgetProviderInfo>>,
    pub activity_info: Option<Arc<ShortcutConfigActivityInfo>>,
    pub label: Vec<u16>,
    pub description: Option<Vec<u16>>,
    pub span_x: i32,
    pub span_y: i32,
}
impl WidgetItem {
    pub fn from_widget(info: Arc<LauncherAppWidgetProviderInfo>, idp: &InvariantDeviceProfile,
        cache: &IconCache, context: &InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let component=info.component()?;
        let original_user=super::data::item_info::ItemUser::new(info.user_object()?)?;
        let key = ComponentKey::new(component, Some(original_user.identifier()))?;
        let label = cache.get_title_no_cache(&ComponentWithLabelAndIcon::Widget(info.clone()))?;
        let description = if crate::utilities::Utilities::get()?.atleast_s {
            let application = context.rooted()?;
            info.base.load_description(&Context::from(&application))?
        } else { None };
        let span_x = info.spans().span_x.min(idp.fields().num_columns);
        let span_y = info.spans().span_y.min(idp.fields().num_rows);
        Ok(Arc::new(Self { key, original_user, widget_info: Some(info), activity_info: None,
            label, description, span_x, span_y }))
    }
    pub fn from_shortcut(info: Arc<ShortcutConfigActivityInfo>, cache: &IconCache,
        manager: Option<&PackageManager>) -> Result<Arc<Self>, CallbackFailure> {
        let component=info.component();
        let original_user=super::data::item_info::ItemUser::new(info.user_object())?;
        let key = ComponentKey::new(Some(component), Some(original_user.identifier()))?;
        let label = if info.is_persistable() {
            cache.get_title_no_cache(&ComponentWithLabelAndIcon::Shortcut(info.clone()))?
        } else { crate::utilities::Utilities::trim(info.label(manager)?.as_deref())? };
        Ok(Arc::new(Self { key, original_user, widget_info: None, activity_info: Some(info), label,
            description: None, span_x: 1, span_y: 1 }))
    }
    pub fn has_same_type(&self, other: &Self) -> bool {
        (self.widget_info.is_some() && other.widget_info.is_some())
            || (self.activity_info.is_some() && other.activity_info.is_some())
    }
    pub fn is_shortcut(&self) -> bool { self.activity_info.is_some() }
}
