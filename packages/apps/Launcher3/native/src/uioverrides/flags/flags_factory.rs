// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Quickstep FlagsFactory. DeviceConfig remains the shared API owner.
use crate::util::screen_on_tracker::ScreenOnListener;
use native_application_client::InwardApplicationContext;
use native_device_config_read::{HandlerListener, NativeDeviceConfigProperties};
use native_handler_runtime::CallbackFailure;
use std::{collections::HashSet, sync::{Arc, Mutex, MutexGuard}};

pub struct FlagsFactory {
    context: InwardApplicationContext,
    keys: Mutex<HashSet<String>>,
    restart_requested: Mutex<bool>,
}
impl FlagsFactory {
    pub fn new(context: &InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new(Self { context: context.clone(), keys: Mutex::new(HashSet::new()),
            restart_requested: Mutex::new(false) });
        let application = context.rooted()?;
        // Original constructor obtains UI_HELPER_EXECUTOR before listener registration.
        let helper = crate::image::class_fields()?.executors(context)?.ui_helper.clone();
        let callback_owner = owner.clone();
        let callback_context = context.clone();
        let listener: Arc<HandlerListener> = Arc::new(move |properties| {
            let application = callback_context.rooted()?;
            let source = application.shared_application_reference();
            let owner = callback_owner.clone();
            helper.execute(crate::util::looper_executor::Runnable::new(move || owner.on_properties_changed(&properties)), &source)
        });
        // The original DeviceConfig static registration retains this listener.
        // Its returned SDK token is NOT an RAII subscription or a new member field.
        native_device_config_read::register_current_namespace_listener("launcher", listener,
            &application.application_reference())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        // TEAMFOOD_FLAG follows INSTANCE's constructor in the original class.
        // IS_DEBUG_DEVICE is false in the actual src_build_config product.
        let _teamfood = owner.release_flag("LAUNCHER_TEAMFOOD", false)?;
        Ok(owner)
    }
    pub fn release_flag(&self, key: &str, default: bool) -> Result<bool, CallbackFailure> {
        {
            let mut keys = lock(&self.keys);
            if !keys.contains(key) {
                keys.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                let mut owned_key = String::new();
                owned_key.try_reserve_exact(key.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                owned_key.push_str(key);
                keys.insert(owned_key);
            }
        }
        native_device_config_read::get_boolean("launcher", key, default)
            .map_err(native_device_config_read::AppError::into_callback_failure)
    }
    fn on_properties_changed(self: &Arc<Self>, properties: &NativeDeviceConfigProperties)
        -> Result<(), CallbackFailure> {
        let intersects = {
            let keys = lock(&self.keys);
            properties.properties.keys().any(|key| keys.contains(key))
        };
        if !intersects || *lock(&self.restart_requested) { return Ok(()); }
        native_log_output::error_record(native_log_output::MAIN, "FlagsFactory", "Flag changed, scheduling restart");
        *lock(&self.restart_requested) = true;
        let tracker = crate::image::class_fields()?.screen_on_tracker(&self.context)?;
        if tracker.is_screen_on() { tracker.add_listener(Some(Arc::new(FactoryScreenListener(self.clone()))))?; Ok(()) }
        else { self.on_screen_on_changed(false) }
    }
    fn on_screen_on_changed(&self, on: bool) -> Result<(), CallbackFailure> {
        if !*lock(&self.restart_requested) || on { return Ok(()); }
        native_log_output::error_record(native_log_output::MAIN, "FlagsFactory", "Restart requested, killing process");
        // Same original native exit callback/terminal owner after this restart decision.
        native_runtime_shutdown_client::exit(0)
    }
}
// Each original this::onScreenOnChanged expression creates a distinct
// method-reference object retaining the same FlagsFactory receiver.
struct FactoryScreenListener(Arc<FlagsFactory>);
impl ScreenOnListener for FactoryScreenListener{
    fn on_screen_on_changed(&self,on:bool)->Result<(),CallbackFailure>{self.0.on_screen_on_changed(on)}
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
