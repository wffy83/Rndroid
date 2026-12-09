// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayPolicy's two independent UiThread ContentObservers. Their posted
//! registrations and settings reads are not collapsed into one subscription.

use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentObserverRegistration, NativeContentObserverTransport,
    USER_CURRENT,
};
use native_framework::native_content_settings_client::{NativeWmDisplaySettingsClient, WmDisplayObservedSetting};
use native_framework::native_context_impl::NativeApplicationContext;
use native_device_config_read::{DeviceConfigInterface, NativeDeviceConfigListenerRegistration,
    NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_framework::native_system_resources_client::Resources;
use std::{
    error::Error,
    io,
    sync::{Arc, Mutex},
};

type AnyError = Box<dyn Error + Send + Sync>;
type OnChange = dyn Fn() -> Result<(), CallbackFailure> + Send + Sync;
type DeviceConfigListener =
    dyn Fn(NativeDeviceConfigProperties) -> Result<(), CallbackFailure> + Send + Sync;

#[allow(dead_code)]
pub(in crate::window_manager) struct GestureNavigationSettingsObserver {
    context: NativeApplicationContext,
    handler: Handler,
    settings: NativeWmDisplaySettingsClient,
    config: SystemServerDeviceConfig,
    on_change: Arc<OnChange>,
    transport: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    content_registration: Mutex<Option<ContentObserverRegistration>>,
    config_listener: Mutex<Option<Arc<DeviceConfigListener>>>,
    config_registration: Mutex<Option<NativeDeviceConfigListenerRegistration>>,
}

#[allow(dead_code)]
impl GestureNavigationSettingsObserver {
    /// Uses the caller's retained current-user Resources for both the raw dimension and
    /// DisplayMetrics density. Pixel-size rounding here would change gesture thresholds.
    fn sensitivity(&self, resources: &Resources, setting: WmDisplayObservedSetting)
        -> Result<i32, CallbackFailure> {
        let scale = self.settings.secure_float_for_user(setting, 1.0, USER_CURRENT)?;
        let density = resources.density().map_err(
            native_framework::native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let default_inset = resources.dimension_float(
            crate::window_manager::wms_instance::resources::CONFIG_BACKGESTUREINSET).map_err(
                native_framework::native_system_resources_client::ResourceReadError::into_callback_failure)? / density;
        let back_gesture_inset = if default_inset > 0.0 {
            self.config.get_float("systemui", "back_gesture_edge_width", default_inset)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
        } else {
            default_inset
        };
        Ok((back_gesture_inset * density * scale) as i32)
    }

    /// The original Secure FloatForUser left-scale path.
    pub(in crate::window_manager) fn left_sensitivity(&self, resources: &Resources) -> Result<i32, CallbackFailure> {
        self.sensitivity(resources, WmDisplayObservedSetting::BackGestureInsetScaleLeft)
    }

    /// The original Secure FloatForUser right-scale path.
    pub(in crate::window_manager) fn right_sensitivity(&self, resources: &Resources) -> Result<i32, CallbackFailure> {
        self.sensitivity(resources, WmDisplayObservedSetting::BackGestureInsetScaleRight)
    }

    pub(in crate::window_manager) fn new(
        context: NativeApplicationContext,
        handler: Handler,
        settings: NativeWmDisplaySettingsClient,
        config: SystemServerDeviceConfig,
        on_change: Arc<OnChange>,
    ) -> Arc<Self> {
        Arc::new(Self {
            context,
            handler,
            settings,
            config,
            on_change,
            transport: Mutex::new(None),
            content_registration: Mutex::new(None),
            config_listener: Mutex::new(None),
            config_registration: Mutex::new(None),
        })
    }

    /// Called by DisplayPolicy's posted Runnable, not synchronously in its constructor.
    pub(in crate::window_manager) fn register(self: &Arc<Self>) -> Result<(), AnyError> {
        let resolver = self
            .context
            .content_resolver()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        if !self.settings.matches_resolver(&resolver) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Gesture observer must use DisplayPolicy mContext resolver",
            )
            .into());
        }
        let target_sdk = self
            .context
            .application_target_sdk()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let weak = Arc::downgrade(self);
        let transport = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(),
            HandlerExecutor::new(&self.handler),
            Arc::new(move |_change| {
                let owner = weak.upgrade().ok_or_else(|| {
                    CallbackFailure::new(io::Error::new(
                        io::ErrorKind::Other,
                        "Gesture observer callback after DisplayPolicy release",
                    ))
                })?;
                (owner.on_change)()
            }),
        )?;
        *self
            .transport
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&transport));
        let service = native_framework::native_content_adapter::framework_content_service()?;
        for setting in WmDisplayObservedSetting::GESTURE_ORDER {
            let uri = self.settings.uri_for(setting)?;
            let next = self.settings.register_observer_uri(
                service.clone(),
                transport.clone(),
                &uri,
                target_sdk,
            )?;
            if let Some(next) = next {
                let mut slot = self
                    .content_registration
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *slot = Some(match slot.take() {
                    Some(previous) => ContentObserverRegistration::merge(previous, next),
                    None => next,
                });
            }
        }
        let on_change = Arc::clone(&self.on_change);
        let listener: Arc<DeviceConfigListener> = Arc::new(move |properties| {
            if properties.namespace == "systemui" {
                on_change()?;
            }
            Ok(())
        });
        *self
            .config_listener
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&listener));
        let registration = self.config.register_handler_namespace_listener(
            "systemui",
            HandlerExecutor::new(&self.handler),
            listener,
        )?;
        *self
            .config_registration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(registration);
        Ok(())
    }

    /// DisplayPolicy posts this at display removal; ContentResolver.unregister
    /// precedes DeviceConfig.removeOnPropertiesChangedListener in Java.
    pub(in crate::window_manager) fn unregister(&self) -> Result<(), AnyError> {
        if let Some(registration) = self
            .content_registration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            registration.unregister()?;
        }
        if let Some(registration) = self
            .config_registration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            registration.unregister()?;
        }
        Ok(())
    }
}

#[allow(dead_code)]
pub(in crate::window_manager) struct ForceShowNavBarSettingsObserver {
    context: NativeApplicationContext,
    handler: Handler,
    settings: NativeWmDisplaySettingsClient,
    on_change: Arc<OnChange>,
    transport: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    registration: Mutex<Option<ContentObserverRegistration>>,
}

#[allow(dead_code)]
impl ForceShowNavBarSettingsObserver {
    pub(in crate::window_manager) fn new(
        context: NativeApplicationContext,
        handler: Handler,
        settings: NativeWmDisplaySettingsClient,
        on_change: Arc<OnChange>,
    ) -> Arc<Self> {
        Arc::new(Self {
            context,
            handler,
            settings,
            on_change,
            transport: Mutex::new(None),
            registration: Mutex::new(None),
        })
    }

    /// DisplayPolicy calls this synchronously before posting `register`.
    pub(in crate::window_manager) fn is_enabled(&self) -> Result<bool, String> {
        Ok(self.settings.int_for_user(
            WmDisplayObservedSetting::NavBarForceVisible,
            0,
            USER_CURRENT,
        )? == 1)
    }

    pub(in crate::window_manager) fn register(self: &Arc<Self>) -> Result<(), AnyError> {
        let resolver = self
            .context
            .content_resolver()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        if !self.settings.matches_resolver(&resolver) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Force-nav observer must use DisplayPolicy mContext resolver",
            )
            .into());
        }
        let target_sdk = self
            .context
            .application_target_sdk()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let weak = Arc::downgrade(self);
        let transport = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(),
            HandlerExecutor::new(&self.handler),
            Arc::new(move |change| {
                if change.user_id
                    != native_framework::native_activity_manager_framework_client::current_user_id()
                        .map_err(CallbackFailure::new)?
                {
                    return Ok(());
                }
                let owner = weak.upgrade().ok_or_else(|| {
                    CallbackFailure::new(io::Error::new(
                        io::ErrorKind::Other,
                        "Force-nav observer callback after DisplayPolicy release",
                    ))
                })?;
                (owner.on_change)()
            }),
        )?;
        *self
            .transport
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&transport));
        let service = native_framework::native_content_adapter::framework_content_service()?;
        let uri = self
            .settings
            .uri_for(WmDisplayObservedSetting::NavBarForceVisible)?;
        let registration = self
            .settings
            .register_observer_uri(service, transport, &uri, target_sdk)?;
        *self
            .registration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = registration;
        Ok(())
    }

    pub(in crate::window_manager) fn unregister(&self) -> Result<(), AnyError> {
        if let Some(registration) = self
            .registration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            registration.unregister()?;
        }
        Ok(())
    }
}
