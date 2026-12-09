// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/navigationbar/NavigationModeController.java
// Copyright (C) 2020 The Android Open Source Project

//! NavigationModeController's original overlay and current-user resource path.
use crate::{
    configuration_controller::{ConfigurationControllerImpl, ConfigurationListener},
    device_provisioned_controller::{DeviceProvisionedController, Listener as ProvisionedListener},
    dump_manager::{DumpManager, Dumpable},
};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{
    BroadcastDelivery, BroadcastPendingResult, Context, IntentFilter, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, ReceiverCallbackError, ReceiverRegistrationSpec,
};
use native_handler_runtime::{CallbackFailure, Handler};
use native_system_resources_client::ResourceReadError;
use native_thread_pool_executor_client::{SingleThreadExecutor, Task};
use native_throwable_sdk::null_pointer_failure;
use std::sync::{Arc, Mutex, PoisonError, Weak};

pub(crate) mod ids { include!(concat!(env!("OUT_DIR"), "/systemui_navigation_resource_ids.rs")); }

pub(crate) use ids::RECENTS_COMPONENT_NAME;

const NAME: &str = "NavigationModeController";
const OVERLAY_CHANGED: &str = "android.intent.action.OVERLAY_CHANGED";
const NAVIGATION_MODE: &str = "navigation_mode";
pub const THREE_BUTTON: i32 = 0;

pub trait ModeChangedListener: Send + Sync {
    fn on_navigation_mode_changed(&self, mode: i32) -> Result<(), CallbackFailure>;
}

struct Fields {
    current_user_context: Option<Context>,
    listeners: Vec<Arc<dyn ModeChangedListener>>,
    receiver: Option<NativeBroadcastReceiverObject>,
}

/// Same process-scoped original controller shared by NavigationBar and Overview.
pub struct NavigationModeController {
    context: InwardApplicationContext,
    provisioning: Arc<DeviceProvisionedController>,
    ui_background: Arc<SingleThreadExecutor>,
    fields: Mutex<Fields>,
    updater: Arc<ModeUpdate>,
    configuration: Weak<ConfigurationControllerImpl>,
    dump: Weak<DumpManager>,
}

struct ModeUpdate(Weak<NavigationModeController>);
struct OverlayReceiver(Weak<NavigationModeController>);

impl NavigationModeController {
    pub(crate) fn new(context: InwardApplicationContext, provisioning: Arc<DeviceProvisionedController>,
        configuration: &Arc<ConfigurationControllerImpl>, ui_background: Arc<SingleThreadExecutor>,
        dump: &Arc<DumpManager>, main: &Handler)
        -> Result<Arc<Self>, CallbackFailure> {
        let source = context.rooted()?;
        let base = Context::from_borrowed(source.as_abi());
        let value = Arc::new_cyclic(|same| Self {
            context, provisioning, ui_background,
            fields: Mutex::new(Fields {
                current_user_context: None, listeners: Vec::new(), receiver: None,
            }),
            updater: Arc::new(ModeUpdate(same.clone())),
            configuration: Arc::downgrade(configuration),
            dump: Arc::downgrade(dump),
        });
        dump.register_dumpable(NAME, value.clone())?;
        let receiver = NativeBroadcastReceiverObject::new_with_source(
            "com.android.systemui.navigationbar.NavigationModeController$2",
            Box::new(OverlayReceiver(Arc::downgrade(&value))),
            Some(&source.application_reference()),
        );
        let listener: Arc<dyn ProvisionedListener> = value.updater.clone();
        value.provisioning.add_callback(listener);
        let result = (|| {
            let mut filter = IntentFilter::default();
            filter.add_action(OVERLAY_CHANGED);
            filter.add_data_scheme("package");
            filter.add_literal_scheme_specific_part("android");
            base.register_receiver_ignoring_sticky(&receiver,
                ReceiverRegistrationSpec { filter, required_permission: None, flags: 0 }, Some(main), true)
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            value.fields.lock().unwrap_or_else(PoisonError::into_inner).receiver = Some(receiver);
            configuration.add_callback(value.updater.clone())?;
            value.update_current_interaction_mode(false)
        })();
        if let Err(error) = result {
            value.destroy()?;
            return Err(error);
        }
        Ok(value)
    }

    pub(crate) fn current_user_context(&self) -> Result<Context, CallbackFailure> {
        let context = self.fields.lock().unwrap_or_else(PoisonError::into_inner).current_user_context.clone();
        if let Some(context) = context {
            return Ok(context);
        }
        let source = self.context.rooted()?;
        Ok(Context::from_borrowed(source.as_abi()))
    }

    fn select_current_user_context(&self) -> Result<Context, CallbackFailure> {
        let root = self.context.rooted()?;
        let base = Context::from_borrowed(root.as_abi());
        let current = self.provisioning.current_user()?;
        if current == base.registration_user_id() {
            return Ok(base);
        }
        base.create_package_context_resource_only(&base.package_name(), current as u32)
            .map_err(native_context_sdk::Error::into_callback_failure)
    }

    pub fn interaction_mode(&self) -> Result<i32, CallbackFailure> {
        let context = self.current_user_context()?;
        let resources = context.context_resources().map_err(ResourceReadError::into_callback_failure)?
            .ok_or_else(null_pointer_failure)?;
        resources.integer(ids::NAV_BAR_INTERACTION_MODE).map_err(ResourceReadError::into_callback_failure)
    }

    pub fn ime_draws_ime_nav_bar(&self) -> Result<bool, CallbackFailure> {
        let context = self.current_user_context()?;
        let resources = context.context_resources().map_err(ResourceReadError::into_callback_failure)?
            .ok_or_else(null_pointer_failure)?;
        resources.boolean(ids::IME_DRAWS_IME_NAV_BAR).map_err(ResourceReadError::into_callback_failure)
    }

    pub fn add_listener(&self, listener: Arc<dyn ModeChangedListener>) -> Result<i32, CallbackFailure> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner).listeners.push(listener);
        self.interaction_mode()
    }

    pub fn remove_listener(&self, listener: &Arc<dyn ModeChangedListener>) {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            fields.listeners.iter().position(|old| Arc::ptr_eq(old, listener))
                .map(|index| fields.listeners.remove(index))
        };
        drop(retired);
    }

    fn update_current_interaction_mode(self: &Arc<Self>, notify: bool) -> Result<(), CallbackFailure> {
        let context = self.select_current_user_context()?;
        let root = self.context.rooted()?;
        let base = Context::from_borrowed(root.as_abi());
        let context = (context.registration_user_id() != base.registration_user_id()).then_some(context);
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut fields.current_user_context, context)
        };
        drop(retired);
        let mode = self.interaction_mode()?;
        let owner = self.clone();
        let task = Task::from_shared_runnable(&root.shared_application_reference(),
            move || owner.write_mode(mode));
        if let Err(error) = self.ui_background.execute(&task) {
            let message = error.to_string();
            return Err(match error.into_callback_failure() {
                Some(error) => error,
                None => CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe, message)),
            });
        }
        if notify {
            let mut index = 0;
            loop {
                let listener = self.fields.lock().unwrap_or_else(PoisonError::into_inner).listeners
                    .get(index).cloned();
                let Some(listener) = listener else { break; };
                listener.on_navigation_mode_changed(mode)?;
                index += 1;
            }
        }
        Ok(())
    }

    fn write_mode(&self, mode: i32) -> Result<(), CallbackFailure> {
        // The Runnable reads mCurrentUserContext when executed, while the
        // integer reported by this notification was captured before queueing.
        let context = self.current_user_context()?;
        let resolver = context.content_resolver().map_err(native_context_sdk::Error::into_callback_failure)?;
        native_settings_app_sdk::secure_put_int_for_user(
            &resolver.resolver_client(), NAVIGATION_MODE, mode, context.registration_user_id())?;
        Ok(())
    }

    pub fn destroy(&self) -> Result<(), CallbackFailure> {
        let listener: Arc<dyn ProvisionedListener> = self.updater.clone();
        self.provisioning.remove_callback(&listener);
        if let Some(configuration) = self.configuration.upgrade() {
            let listener: Arc<dyn ConfigurationListener> = self.updater.clone();
            configuration.remove_callback(&listener);
        }
        if let Some(dump) = self.dump.upgrade() { dump.unregister_dumpable(NAME); }
        let receiver = self.fields.lock().unwrap_or_else(PoisonError::into_inner).receiver.take();
        if let Some(receiver) = receiver {
            let source = self.context.rooted()?;
            Context::from_borrowed(source.as_abi()).unregister_receiver(&receiver)
                .map_err(native_context_sdk::Error::into_callback_failure)?;
        }
        Ok(())
    }
}

impl Dumpable for NavigationModeController {}

impl ModeUpdate {
    fn update(&self) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() { owner.update_current_interaction_mode(true)?; }
        Ok(())
    }
}

impl ProvisionedListener for ModeUpdate {
    fn on_user_switched(&self) -> Result<(), CallbackFailure> { self.update() }
}

impl ConfigurationListener for ModeUpdate {
    fn on_theme_changed(&self) -> Result<(), CallbackFailure> { self.update() }
}

impl NativeBroadcastReceiver for OverlayReceiver {
    fn on_receive(&self, _receiver: &NativeBroadcastReceiverObject, _delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult, _outer: &native_application_abi::Reference)
        -> Result<(), ReceiverCallbackError> {
        if let Some(owner) = self.0.upgrade() {
            owner.update_current_interaction_mode(true).map_err(ReceiverCallbackError::Original)?;
        }
        Ok(())
    }
}
