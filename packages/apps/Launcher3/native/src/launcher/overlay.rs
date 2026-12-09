// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Launcher default overlay and the SAME Launcher's PluginListener
//! facet. Resident metadata is not an additional Android listener identity.
use super::Launcher;
use native_application_abi::SharedReference;
use native_systemui_shared::plugins::PluginListenerKey;
use native_view_client::MainLocalValue;
use native_handler_runtime::CallbackFailure;
use std::{rc::Rc, sync::Arc};
/// Original Quickstep setupViews lambda; its allocation itself, not a View or
/// wrapper proxy, is stored in Workspace's same LauncherOverlayCallbacks list.
pub(crate) struct TaskbarOverlay { activity: super::lifecycle::ActivityCapture }
impl TaskbarOverlay{
    fn new(activity: &Launcher) -> Result<Rc<Self>, CallbackFailure> {
        Ok(Rc::new(Self { activity: super::lifecycle::ActivityCapture::new(activity)? }))
    }
    pub fn progress(&self,value:f32)->Result<(),CallbackFailure>{self.activity.call(|activity|
        activity.on_taskbar_in_app_display_progress_update(value,0))}
}

/// Launcher.getDefaultOverlay's original anonymous instance. Its inherited
/// LauncherOverlayManager lifecycle methods have the original empty bodies.
/// A connected plugin is not represented by this default instance.
pub(super) struct DefaultOverlayManager;
impl DefaultOverlayManager{
    pub fn on_device_profile_changed(&self){}
    pub fn on_started(&self,_activity:&Launcher){}
    pub fn on_resumed(&self,_activity:&Launcher){}
    pub fn on_paused(&self,_activity:&Launcher){}
    pub fn on_stopped(&self,_activity:&Launcher){}
    pub fn hide_overlay(&self, _animate: bool) {}
    pub fn on_activity_save_instance_state(&self, _activity: &Launcher,
        _state: &native_bundle_object_client::Bundle) {}
    pub fn on_destroyed(&self,_activity:&Launcher){}
}

/// The registry directly owns the same Launcher data through the existing
/// MAIN carrier. Launcher holds this interface facet weakly; queued work
/// independently captures its actual Activity at the original enqueue point.
pub(super) struct OverlayPluginListener { local: MainLocalValue<Launcher> }
impl OverlayPluginListener {
    fn new(activity: &Rc<Launcher>) -> Result<Arc<Self>, CallbackFailure> {
        let factory = crate::image::class_fields()?.main_value_factory();
        let local = factory.create_typed(activity.clone())?;
        Ok(Arc::new(Self { local }))
    }
}
impl native_systemui_shared::plugins::PluginListener for OverlayPluginListener {
    fn listener_key(&self) -> Result<PluginListenerKey, CallbackFailure> {
        self.local.with(|launcher| Ok(PluginListenerKey::overlay(
            std::ptr::from_ref(launcher) as usize, launcher.object_hash_code())))
    }

    fn outward_reference(&self) -> Result<Option<SharedReference>, CallbackFailure> {
        self.local.with(|launcher| launcher.activity_source()?.rooted_shared().map(Some))
    }
}
impl Launcher{
    pub(crate) fn on_taskbar_in_app_display_progress_update(&self,_progress:f32,_index:i32)->Result<(),CallbackFailure>{
        if self.taskbar_manager.borrow().is_some(){return Err(crate::boundary("Quickstep bound Taskbar progress receiver is not paired"));}Ok(())
    }
    pub(crate) fn install_taskbar_overlay_callback(&self) -> Result<(), CallbackFailure> {
        let callback = TaskbarOverlay::new(self)?;
        self.workspace()?.acquire_on_owner()?.fields().add_taskbar_overlay_callback(&callback)
    }
    /// Original Object.hashCode of the whole actual Quickstep allocation.
    /// Never an API envelope, inherited Activity base or interface-facet hash.
    pub(crate) fn object_hash_code(&self)->i32{native_object_sdk::hash_code(&self.object_hash)}
    pub(crate) fn object_to_string_units(&self)->Result<Vec<u16>,CallbackFailure>{
        native_object_sdk::default_to_string("com.android.launcher3.uioverrides.QuickstepLauncher",self.object_hash_code())
    }
    pub(crate) fn initialize_default_overlay(&self)->Result<(),CallbackFailure>{
        let retired=self.overlay_manager.replace(Some(Rc::new(DefaultOverlayManager)));drop(retired);
        let listener=self.overlay_listener()?;
        crate::uioverrides::plugins::plugin_manager_wrapper::PluginManagerWrapper::get(self.application_context())?
            .add_launcher_overlay_listener(listener)
    }
    fn overlay_listener(&self)->Result<Arc<OverlayPluginListener>,CallbackFailure>{
        if let Some(listener)=self.overlay_plugin_listener.borrow().upgrade(){return Ok(listener);}
        let listener=OverlayPluginListener::new(&self.same_instance()?)?;
        let retired=self.overlay_plugin_listener.replace(Arc::downgrade(&listener));drop(retired);Ok(listener)
    }
    pub(crate) fn unregister_overlay_plugin(&self)->Result<(),CallbackFailure>{
        let listener:Arc<dyn native_systemui_shared::plugins::PluginListener>=self.overlay_listener()?;
        crate::uioverrides::plugins::plugin_manager_wrapper::PluginManagerWrapper::get(self.application_context())?
            .remove_listener(&listener)
    }
    pub(crate) fn dispatch_device_profile_changed(&self)->Result<(),CallbackFailure>{
        self.dispatch_base_device_profile_changed()?;
        self.overlay_manager.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .on_device_profile_changed();Ok(())
    }
}
