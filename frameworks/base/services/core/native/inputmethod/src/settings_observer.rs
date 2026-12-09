// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/vr/SettingsObserver.java
// Copyright (C) 2016 The Android Open Source Project

//! SettingsObserver's real constructor fields. Its five actual resolver registrations run
//! later from the same service's systemRunning, not from this constructor.
#[cfg(target_os = "android")]
use native_framework::{native_handler_runtime, native_content_runtime, native_content_adapter};
use native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_content_runtime::{ContentError, ContentObserverTransport, ContentUri,
    NativeContentObserverTransport, allocate_content_observer_id};
use crate::input_method::service::InputMethodManagerService;
use std::sync::{Arc, Mutex};

pub(super) struct SettingsObserver {
    pub(super) handler: Handler,
    pub(super) fields: Mutex<Fields>,
    transport: Mutex<Option<Arc<dyn ContentObserverTransport>>>,
}
pub(super) struct Fields {
    pub(super) user_id: i32,
    pub(super) registered: bool,
    pub(super) last_enabled: String,
}
impl SettingsObserver {
    pub(super) fn new(handler: &Handler) -> Self {
        Self { handler: handler.clone(), fields: Mutex::new(Fields {
            user_id: 0, registered: false, last_enabled: String::new(),
        }), transport: Mutex::new(None) }
    }

    fn transport(&self, service: &Arc<InputMethodManagerService>)
        -> Result<Arc<dyn ContentObserverTransport>, CallbackFailure> {
        if let Some(transport) = self.transport.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            return Ok(transport);
        }
        // Lazy ContentObserver.mTransport creation. The service's inward member callback
        // does not own the service; actual LocalServices publication and the registered
        // InputManager/WMS listener are its external roots before these registrations run.
        // Dispatch promotes one same-service root across all actual onChange calls.
        let binding = Arc::downgrade(service);
        let transport = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(), HandlerExecutor::new(&self.handler),
            Arc::new(move |change| {
                let service = binding.upgrade()
                    .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
                for uri in change.uris { service.on_settings_changed(&uri)?; }
                Ok(())
            })).map_err(ContentError::into_callback_failure)?;
        let previous = self.transport.lock().unwrap_or_else(|e| e.into_inner())
            .replace(transport.clone());
        drop(previous);
        Ok(transport)
    }

    pub(super) fn register_content_observer_locked(&self,
        service: &Arc<InputMethodManagerService>, user: i32) -> Result<(), CallbackFailure> {
        let (registered, current) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.registered, fields.user_id)
        };
        if registered && current == user { return Ok(()); }
        let resolver = service.context.content_resolver().map_err(|error| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported, error)))?;
        if registered {
            // Original second getContentResolver evaluation and releaseContentObserver
            // precede unregister. A failure must not roll back that release or flags.
            let resolver = service.context.content_resolver().map_err(|error| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported, error)))?;
            let transport = self.transport(service)?;
            resolver.unregister_retained_content_observer_with_service(&transport,
                || native_content_adapter::framework_content_service().map_err(|status|
                    ContentError::Original(native_binder_failure_sdk::status_to_callback_failure(status))))
                .map_err(ContentError::into_callback_failure)?;
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).registered = false;
        }
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.user_id != user { fields.last_enabled.clear(); fields.user_id = user; }
        }
        let target = service.context.application_target_sdk().map_err(|error| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported, error)))?;
        for name in ["default_input_method", "enabled_input_methods", "selected_input_method_subtype",
            "show_ime_with_hard_keyboard", "accessibility_soft_keyboard_mode"] {
            let uri = ContentUri::parse(format!("content://settings/secure/{name}"))
                .map_err(ContentError::into_callback_failure)?;
            let transport = self.transport(service)?;
            let endpoint = native_content_adapter::framework_content_service()
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            // Retained registration preserves the original successful partial prefix;
            // a construction stack's Drop is not an unregister/extra rollback.
            let _ = resolver.register_retained_content_observer(&endpoint, &uri, false,
                transport, user, target).map_err(ContentError::into_callback_failure)?;
        }
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).registered = true;
        Ok(())
    }
}
