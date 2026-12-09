// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WMS SettingsObserver's one DisplayThread Handler/ContentObserver and thirteen registrations.

use crate::window_manager::wms_instance::WindowManagerService;
use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentObserverChange, ContentObserverRegistration, ContentUri,
    NativeContentObserverTransport,
};
use native_framework::native_content_settings_client::{
    NativeSettingsIntClient, NativeWindowManagerSettingsClient, WindowManagerObservedSetting,
};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use std::error::Error;
use std::io;
use std::sync::{Arc, Mutex, Weak};

type AnyError = Box<dyn Error + Send + Sync>;

pub(in crate::window_manager) struct SettingsObserver {
    owner: Weak<WindowManagerService>,
    context: NativeApplicationContext,
    settings: NativeWindowManagerSettingsClient,
    scalar_settings: NativeSettingsIntClient,
    // Java's `super(new Handler())` creates this distinct synchronous Handler before URI fields.
    _handler: Handler,
    uris: Vec<(WindowManagerObservedSetting, ContentUri)>,
    transport: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    registration: Mutex<Option<ContentObserverRegistration>>,
}

impl SettingsObserver {
    /// Original systemReady UiThread Runnable, distinct from this observer's H.
    pub(in crate::window_manager) fn load_settings(&self) -> Result<(), CallbackFailure> {
        let owner = self.owner.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::BrokenPipe, "WMS released before SettingsObserver.loadSettings")))?;
        owner.update_system_ui_settings(&self.scalar_settings, false)?;
        owner.update_pointer_location_from_settings(&self.scalar_settings)?;
        owner.update_maximum_obscuring_opacity_for_touch(&self.scalar_settings)
    }

    /// Original observer method called directly by WMS.onUserSwitched; no
    /// observer registration, synthetic URI change or additional Handler post.
    pub(in crate::window_manager) fn update_system_ui_settings(&self, handle_change: bool)
        -> Result<(), CallbackFailure> {
        let owner = self.owner.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::BrokenPipe, "WMS released before SettingsObserver.updateSystemUiSettings")))?;
        owner.update_system_ui_settings(&self.scalar_settings, handle_change)
    }
    pub(in crate::window_manager) fn new(
        owner: &Arc<WindowManagerService>,
        context: NativeApplicationContext,
        scalar_settings: NativeSettingsIntClient,
    ) -> Result<Arc<Self>, AnyError> {
        let handler = owner.new_settings_observer_handler();
        let settings = scalar_settings.window_manager_observers();
        // Original field initializers compute all thirteen Settings.getUriFor values before
        // the constructor body begins any ContentResolver registration.
        let uris = WindowManagerObservedSetting::ORDER
            .iter()
            .copied()
            .map(|setting| settings.uri_for(setting).map(|uri| (setting, uri)))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Arc::new(Self {
            owner: Arc::downgrade(owner),
            context,
            settings,
            scalar_settings,
            _handler: handler,
            uris,
            transport: Mutex::new(None),
            registration: Mutex::new(None),
        }))
    }

    pub(in crate::window_manager) fn register(self: &Arc<Self>) -> Result<(), AnyError> {
        let resolver = self
            .context
            .content_resolver()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        if !self.settings.matches_resolver(&resolver) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "WMS SettingsObserver must use mContext's ContentResolver",
            )
            .into());
        }
        let target_sdk = self
            .context
            .application_target_sdk()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let owner = Arc::downgrade(self);
        let observer = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(),
            HandlerExecutor::new(&self._handler),
            Arc::new(move |change| {
                let observer = owner.upgrade().ok_or_else(|| {
                    CallbackFailure::new(io::Error::new(
                        io::ErrorKind::Other,
                        "WMS SettingsObserver callback after its owner was released",
                    ))
                })?;
                observer.on_change(change)
            }),
        )?;
        *self
            .transport
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(observer.clone());
        let service = native_framework::native_content_adapter::framework_content_service()?;
        // The same transport Binder is passed to each call. Retain each successful registration
        // before the next Binder call, including when a later call fails mid-constructor.
        for (_, uri) in &self.uris {
            let next = self.settings.register_observer_uri(
                service.clone(),
                observer.clone(),
                uri,
                target_sdk,
            )?;
            if let Some(next) = next {
                let mut slot = self
                    .registration
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *slot = Some(match slot.take() {
                    Some(previous) => ContentObserverRegistration::merge(previous, next),
                    None => next,
                });
            }
        }
        Ok(())
    }

    fn on_change(&self, change: ContentObserverChange) -> Result<(), CallbackFailure> {
        // An empty URI list is the original onChange(selfChange, null) return.
        for uri in change.uris {
            let Some((setting, _)) = self.uris.iter().find(|entry| entry.1 == uri)
            else { continue; }; // Java ignores unrecognized changed URIs.
            let owner = self.owner.upgrade().ok_or_else(|| {
                CallbackFailure::new(io::Error::new(
                    io::ErrorKind::Other,
                    "WMS SettingsObserver callback after WMS release",
                ))
            })?;
            match setting {
                WindowManagerObservedSetting::ImmersiveModeConfirmations
                | WindowManagerObservedSetting::PolicyControl =>
                    owner.update_system_ui_settings(&self.scalar_settings, true)?,
                WindowManagerObservedSetting::MaximumObscuringOpacityForTouch =>
                    owner.update_maximum_obscuring_opacity_for_touch(&self.scalar_settings)?,
                WindowManagerObservedSetting::WindowAnimationScale =>
                    owner.post_update_animation_scale(0)?,
                WindowManagerObservedSetting::TransitionAnimationScale =>
                    owner.post_update_animation_scale(1)?,
                WindowManagerObservedSetting::AnimatorDurationScale =>
                    owner.post_update_animation_scale(2)?,
                _ => return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                    format!("WMS SettingsObserver {setting:?} live DisplayContent/ATMS consumer unfinished")))),
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn scalar_settings(&self) -> &NativeSettingsIntClient {
        &self.scalar_settings
    }
}
