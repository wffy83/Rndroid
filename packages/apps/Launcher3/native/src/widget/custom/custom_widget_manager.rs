// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CustomWidgetManager singleton and its strong PluginListener.
//! Actual release filtering precedes all plugin-connected instance callbacks.
use crate::{model::bg_data_model::PackageUserKey,
    uioverrides::plugins::plugin_manager_wrapper::PluginManagerWrapper,
    widget::launcher_app_widget_provider_info::LauncherAppWidgetProviderInfo};
use native_application_abi::SharedReference;
use native_application_client::InwardApplicationContext;
use native_component_name_sdk::ComponentName;
use native_handler_runtime::CallbackFailure;
use native_systemui_shared::plugins::{PluginListener, PluginListenerKey};
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard, atomic::AtomicI32}};

pub type WidgetRefreshCallback = Arc<dyn Fn(Option<PackageUserKey>) -> Result<(), CallbackFailure> + Send + Sync>;
struct Fields {
    auto_provider_id: i32,
    // The original manager owns the plugin objects, provider list and component IDs.
    plugins: BTreeMap<i32, SharedReference>,
    custom_widgets: Vec<Arc<LauncherAppWidgetProviderInfo>>,
    widget_id_map: BTreeMap<i32, ComponentName>,
    refresh: Option<WidgetRefreshCallback>,
}
pub struct CustomWidgetManager { identity_hash:AtomicI32, context: InwardApplicationContext, fields: Mutex<Fields> }
impl CustomWidgetManager {
    pub fn new(context: InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let plugins = BTreeMap::new();
        let custom_widgets=Vec::new();
        let widget_id_map = BTreeMap::new();
        let this = Arc::new(Self { identity_hash:AtomicI32::new(0), context: context.clone(), fields: Mutex::new(Fields {
            auto_provider_id: 0, plugins, custom_widgets, widget_id_map, refresh: None }) });
        PluginManagerWrapper::get(&context)?.add_custom_widget_listener(this.clone())?;
        Ok(this)
    }
    pub fn get(context: &InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        crate::image::class_fields()?.custom_widget_manager(context)
    }
    pub fn set_widget_refresh_callback(&self, callback: Option<WidgetRefreshCallback>) {
        let retired = std::mem::replace(&mut lock(&self.fields).refresh, callback);
        drop(retired);
    }
    pub fn collect_stream(&self) -> Result<Vec<Arc<LauncherAppWidgetProviderInfo>>, CallbackFailure> {
        // Actual stream terminal encounter order over the original list.
        Ok(lock(&self.fields).custom_widgets.clone())
    }
    pub fn close(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let _application = self.context.rooted()?;
        let listener: Arc<dyn PluginListener> = self.clone();
        PluginManagerWrapper::get(&self.context)?.remove_listener(&listener)
    }
}
impl PluginListener for CustomWidgetManager {
    fn listener_key(&self) -> Result<PluginListenerKey, CallbackFailure> {
        Ok(PluginListenerKey::custom_widget(std::ptr::from_ref(self) as usize,
            native_object_sdk::hash_code(&self.identity_hash)))
    }
}
fn lock<T>(field: &Mutex<T>) -> MutexGuard<'_, T> { field.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
