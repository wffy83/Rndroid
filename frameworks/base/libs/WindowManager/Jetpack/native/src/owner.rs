// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! WindowExtensionsProvider/WindowExtensionsImpl's original process singleton and lazy fields.
use crate::{folding::{DeviceStateFoldingFeatureProducer, DeviceStateRegistration, RawFoldingFeatureProducer},
    layout::WindowLayoutComponent, split::SplitController};
use native_framework::{native_application_activity_facet, native_application_client::Application,
    native_activity_thread_package_manager, native_handler_runtime::CallbackFailure,
    native_monitor_client::Monitor, native_throwable_sdk};
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex};

/// Original OEM singleton. Its three fields publish only after their constructors finish.
pub struct WindowExtensions {
    monitor: Monitor,
    folding: Mutex<Option<Arc<DeviceStateFoldingFeatureProducer>>>,
    layout: Mutex<Option<Arc<WindowLayoutComponent>>>,
    split: Mutex<Option<Arc<SplitController>>>,
}
static EXTENSIONS: Lazy<Arc<WindowExtensions>> = Lazy::new(|| Arc::new(WindowExtensions {
    monitor: Monitor::new(), folding: Mutex::new(None), layout: Mutex::new(None), split: Mutex::new(None) }));

/// WindowExtensionsProvider's one original sWindowExtensions, not an APP-local implementation.
pub fn extensions() -> Arc<WindowExtensions> { EXTENSIONS.clone() }

pub(crate) fn current_application() -> Result<Application, CallbackFailure> {
    let application = native_activity_thread_package_manager::current_application_lease()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.application_object();
    let application = native_application_activity_facet::activity_application_from_owner(application.owner())?;
    Ok(Application::from(application.application_reference()))
}

struct Registration(Application);
impl DeviceStateRegistration for Registration {
    fn register(&self, callback: Arc<DeviceStateFoldingFeatureProducer>) -> Result<(), CallbackFailure> {
        // The original inherited getSystemService and getMainExecutor use this actual
        // ContextWrapper base. as_any is the allocating Context's explicit typed facet;
        // neither an SDK payload nor a foreign Reference.data is reinterpreted.
        let base = native_framework::native_application::attached_base_context(&self.0)?;
        let context = base.as_any().downcast_ref::<
            native_framework::native_activity_thread_runtime::NativeApplicationContext>()
            .ok_or_else(|| boundary("Window original Application Context owner is not paired"))?;
        let manager = context.device_state_manager()?;
        let executor = base.main_executor()?;
        manager.register_callback(callback, executor.as_ref().clone()).map_err(boundary)
    }
}
pub(crate) fn boundary(message: impl Into<String>) -> CallbackFailure {
    // Existing Native producer diagnostics remain protocol failures; they are not
    // invented Android Throwable types or an availability fallback.
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message.into()))
}

impl WindowExtensions {
    /// Original constant version of this OEM implementation, independent of device properties.
    pub fn vendor_api_level(&self) -> i32 { 3 }
    fn folding(&self) -> Result<Arc<DeviceStateFoldingFeatureProducer>, CallbackFailure> {
        if let Some(value) = self.folding.lock().unwrap_or_else(|e| e.into_inner()).clone() { return Ok(value); }
        let _monitor = self.monitor.enter();
        if let Some(value) = self.folding.lock().unwrap_or_else(|e| e.into_inner()).clone() { return Ok(value); }
        let application = current_application()?;
        let context = native_framework::native_application::application_context_reference(&application)?;
        let raw = RawFoldingFeatureProducer::new(&application, &context)?;
        // DeviceState's constructor performs its own second getResources read after
        // the entire RawFoldingFeatureProducer constructor, not a shared early read.
        let resources = application.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value = DeviceStateFoldingFeatureProducer::new(raw, &resources, &Registration(application))?;
        *self.folding.lock().unwrap_or_else(|e| e.into_inner()) = Some(value.clone());
        Ok(value)
    }
    fn layout(&self) -> Result<Arc<WindowLayoutComponent>, CallbackFailure> {
        if let Some(value) = self.layout.lock().unwrap_or_else(|e| e.into_inner()).clone() { return Ok(value); }
        let _monitor = self.monitor.enter();
        if let Some(value) = self.layout.lock().unwrap_or_else(|e| e.into_inner()).clone() { return Ok(value); }
        let application = current_application()?;
        let folding = self.folding()?;
        let value = WindowLayoutComponent::new(&application, folding)?;
        *self.layout.lock().unwrap_or_else(|e| e.into_inner()) = Some(value.clone());
        Ok(value)
    }
    /// Actual embedding component constructor; previous successful folding/layout publication
    /// and escaped callbacks remain on a later failure, exactly like the original lazy fields.
    pub fn activity_embedding_component(&self) -> Result<Arc<SplitController>, CallbackFailure> {
        if let Some(value) = self.split.lock().unwrap_or_else(|e| e.into_inner()).clone() { return Ok(value); }
        let _monitor = self.monitor.enter();
        if let Some(value) = self.split.lock().unwrap_or_else(|e| e.into_inner()).clone() { return Ok(value); }
        crate::split::initialize_class();
        let layout = self.layout()?;
        let folding = self.folding()?;
        let value = SplitController::new(layout, folding)?;
        *self.split.lock().unwrap_or_else(|e| e.into_inner()) = Some(value.clone());
        Ok(value)
    }
}
