// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ComponentWithLabel / ComponentWithLabelAndIcon interfaces. The
//! finite enum represents the actual two metadata classes, not another PM DTO.
use super::icon_cache::IconCache;
use crate::{pm::shortcut_config_activity_info::ShortcutConfigActivityInfo,
    widget::launcher_app_widget_provider_info::LauncherAppWidgetProviderInfo};
use native_component_name_sdk::ComponentName;
use native_context_sdk::PackageManager;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

pub trait ComponentWithLabel: Send + Sync {
    fn component(&self) -> Result<Option<ComponentName>, CallbackFailure>;
    fn user(&self) -> Result<i32, CallbackFailure>;
    fn label(&self, manager: Option<&PackageManager>) -> Result<Option<Vec<u16>>, CallbackFailure>;
}
#[derive(Clone)]
pub enum ComponentWithLabelAndIcon {
    Widget(Arc<LauncherAppWidgetProviderInfo>),
    Shortcut(Arc<ShortcutConfigActivityInfo>),
}
impl ComponentWithLabel for ComponentWithLabelAndIcon {
    fn component(&self) -> Result<Option<ComponentName>, CallbackFailure> {
        match self { Self::Widget(value) => value.component(), Self::Shortcut(value) => Ok(Some(value.component())) }
    }
    fn user(&self) -> Result<i32, CallbackFailure> {
        match self { Self::Widget(value) => value.user(), Self::Shortcut(value) => Ok(value.user()) }
    }
    fn label(&self, manager: Option<&PackageManager>) -> Result<Option<Vec<u16>>, CallbackFailure> {
        match self { Self::Widget(value) => value.label(manager), Self::Shortcut(value) => value.label(manager) }
    }
}
impl ComponentWithLabelAndIcon {
    pub fn full_res_icon(&self, cache: &IconCache)
        -> Result<Option<native_drawable_client::Drawable>, CallbackFailure> {
        match self {
            Self::Widget(value) => {
                let component = value.component()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                cache.full_res_icon_for_package(&component.package_name()?, value.base.icon()?)
            }
            Self::Shortcut(value) => value.full_res_icon(cache),
        }
    }
}
/// Original ComponentCachingLogic fields followed by its icon-loading override.
pub struct ComponentWithIconCachingLogic { manager: Option<PackageManager>, add_to_memory: bool }
impl ComponentWithIconCachingLogic {
    pub fn new(context: &native_application_client::InwardApplicationContext, add_to_memory: bool)
        -> Result<Self, CallbackFailure> {
        let application = context.rooted()?;
        let manager = native_context_sdk::Context::from(&application).package_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        Ok(Self { manager, add_to_memory })
    }
}
impl super::caching_logic::CachingLogic<ComponentWithLabelAndIcon> for ComponentWithIconCachingLogic {
    fn component(&self, object: &ComponentWithLabelAndIcon) -> Result<ComponentName, CallbackFailure> {
        object.component()?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn user(&self, object: &ComponentWithLabelAndIcon) -> Result<i32, CallbackFailure> { object.user() }
    fn label(&self, object: &ComponentWithLabelAndIcon) -> Result<Option<Vec<u16>>, CallbackFailure> {
        object.label(self.manager.as_ref())
    }
    fn load_icon(&self, context: &native_application_client::InwardApplicationContext,
        object: &ComponentWithLabelAndIcon) -> Result<Arc<super::bitmap_info::BitmapInfo>, CallbackFailure> {
        let app = crate::launcher_app_state::LauncherAppState::get(context)?;
        let drawable = object.full_res_icon(&app.icon_cache())?;
        let Some(drawable) = drawable else { return super::bitmap_info::BitmapInfo::low_res_info(); };
        let factory = super::launcher_icons::LauncherIcons::obtain(context)?;
        let result = (|| {
            let options = super::base_icon_factory::IconOptions::default().with_user(Some(object.user()?));
            unsafe { factory.create_badged_icon_bitmap(Some(&drawable), Some(&options)) }
        })();
        factory.close();
        result
    }
    fn add_to_memory_cache(&self) -> bool { self.add_to_memory }
    fn class_name(&self) -> &'static str {
        "com.android.launcher3.icons.ComponentWithLabelAndIcon$ComponentWithIconCachingLogic"
    }
}
