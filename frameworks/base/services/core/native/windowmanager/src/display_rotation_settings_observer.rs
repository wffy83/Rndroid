// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayRotation's one Handler-backed SettingsObserver. It registers the
//! four original URIs in order, then performs the constructor's synchronous
//! updateSettings read. A later notification runs on the same UiThread Handler.

use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentObserverRegistration, NativeContentObserverTransport,
};
use native_framework::native_content_settings_client::{NativeWmDisplaySettingsClient, WmDisplayObservedSetting};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use std::{
    error::Error,
    io,
    sync::{Arc, Mutex},
};

type AnyError = Box<dyn Error + Send + Sync>;
type UpdateSettings = dyn Fn() -> Result<bool, CallbackFailure> + Send + Sync;
type UpdateRotation = dyn Fn() -> Result<(), CallbackFailure> + Send + Sync;

#[allow(dead_code)]
pub(in crate::window_manager) struct DisplayRotationSettingsObserver {
    context: NativeApplicationContext,
    settings: NativeWmDisplaySettingsClient,
    handler: Handler,
    update_settings: Arc<UpdateSettings>,
    update_rotation: Arc<UpdateRotation>,
    transport: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    registration: Mutex<Option<ContentObserverRegistration>>,
}

#[allow(dead_code)]
impl DisplayRotationSettingsObserver {
    pub(in crate::window_manager) fn new(
        context: NativeApplicationContext,
        settings: NativeWmDisplaySettingsClient,
        handler: Handler,
        update_settings: Arc<UpdateSettings>,
        update_rotation: Arc<UpdateRotation>,
    ) -> Arc<Self> {
        Arc::new(Self {
            context,
            settings,
            handler,
            update_settings,
            update_rotation,
            transport: Mutex::new(None),
            registration: Mutex::new(None),
        })
    }

    /// Same original onChange body for ContentObserver and onUserSwitch. The
    /// boolean argument is unused by Java; only a changed setting triggers rotation.
    pub(in crate::window_manager) fn on_change(&self) -> Result<(), CallbackFailure> {
        if (self.update_settings)()? {
            (self.update_rotation)()?;
        }
        Ok(())
    }

    /// `SettingsObserver.observe()`: each getUriFor is immediately followed by
    /// its registerContentObserver call. A later failure does not undo earlier
    /// registrations on this same observer Binder object.
    pub(in crate::window_manager) fn observe(self: &Arc<Self>) -> Result<(), AnyError> {
        let resolver = self
            .context
            .content_resolver()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        if !self.settings.matches_resolver(&resolver) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "DisplayRotation SettingsObserver must use WMS mContext resolver",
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
                        "DisplayRotation SettingsObserver callback after release",
                    ))
                })?;
                owner.on_change()
            }),
        )?;
        *self
            .transport
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&transport));
        let service = native_framework::native_content_adapter::framework_content_service()?;
        for setting in WmDisplayObservedSetting::ROTATION_ORDER {
            let uri = self.settings.uri_for(setting)?;
            let registration = self.settings.register_observer_uri(
                Arc::clone(&service),
                transport.clone(),
                &uri,
                target_sdk,
            )?;
            if let Some(registration) = registration {
                let mut slot = self
                    .registration
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *slot = Some(match slot.take() {
                    Some(previous) => ContentObserverRegistration::merge(previous, registration),
                    None => registration,
                });
            }
        }
        // The initial update return is intentionally ignored by Java observe().
        (self.update_settings)()?;
        Ok(())
    }
}
