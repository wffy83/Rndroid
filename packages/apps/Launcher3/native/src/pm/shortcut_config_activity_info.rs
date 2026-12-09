// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ShortcutConfigActivityInfoVO. Discovery retains the SAME
//! LauncherActivityInfo and its received nested ApplicationInfo/PackageManager.
use crate::{icons::icon_cache::IconCache, model::bg_data_model::PackageUserKey};
use native_application_client::InwardApplicationContext;
use native_component_name_sdk::ComponentName;
use native_context_sdk::{Context, LauncherActivityInfo, PackageManager};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

pub struct ShortcutConfigActivityInfo {
    component: ComponentName,
    user: i32,
    info: LauncherActivityInfo,
}
impl ShortcutConfigActivityInfo {
    pub fn new(info: LauncherActivityInfo) -> Arc<Self> {
        Arc::new(Self { component: info.component_name(), user: info.user(), info })
    }
    pub fn component(&self) -> ComponentName { self.component.clone() }
    pub fn user(&self) -> i32 { self.user }
    /// Same received LauncherActivityInfoInternal.mUser, not a second of(id).
    pub fn user_object(&self) -> native_user_handle_sdk::UserHandle { self.info.user_object() }
    pub fn item_type(&self) -> i32 { crate::launcher_settings::ITEM_TYPE_SHORTCUT }
    pub fn is_persistable(&self) -> bool { true }
    pub fn label(&self, _manager: Option<&PackageManager>) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.info.label()
    }
    pub fn full_res_icon(&self, cache: &IconCache)
        -> Result<Option<native_drawable_client::Drawable>, CallbackFailure> {
        cache.full_res_icon(&self.info)
    }
    pub fn query_list(context: &InwardApplicationContext, package: Option<&PackageUserKey>)
        -> Result<Vec<Arc<Self>>, CallbackFailure> {
        let mut result = Vec::new();
        let (users, package) = match package {
            None => (crate::image::class_fields()?.user_cache(context)?.user_profiles()?, None),
            Some(package) => (vec![package.user], Some(package.package_name.as_slice())),
        };
        let application = context.rooted()?;
        let launcher_apps = Context::from(&application).launcher_apps()?;
        for user in users {
            for activity in launcher_apps.shortcut_config_activity_list(package, Some(user))? {
                // Original getApplicationInfo is on THIS received activity,
                // not a second PackageManager lookup or a renderer-side filter.
                if activity.application_info().target_sdk_version() >= 26 {
                    result.push(Self::new(activity));
                }
            }
        }
        Ok(result)
    }
}
