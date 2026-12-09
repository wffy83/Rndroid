// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/inputmethodservice/InputMethodService.java
// Copyright (C) 2007-2008 The Android Open Source Project

//! Original InputMethodService.SettingsObserver: same resolver, one original
//! Handler, mTransport generations and live SHOW_IME_WITH_HARD_KEYBOARD preference.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_abstract_input_method_service::service::{InputMethodService, InputMethodServiceCallbacks};
use crate::native_content_runtime::{ContentError, ContentObserverTransport, NativeContentObserverTransport};
use crate::native_content_settings_client::NativeAppContextSettingsClient;
use native_handler_runtime::{CallbackFailure, HandlerExecutor};
use std::sync::{Arc, Mutex, Weak};

struct ObserverFields { show_ime_with_hard_keyboard: Mutex<i32> }
pub(crate) struct SettingsObserver {
    service: Weak<InputMethodService>,
    // One allocating observer field object. The transport callback retains this
    // same object after a factory/register failure before mSettingsObserver assignment.
    fields: Arc<ObserverFields>,
    transport: Arc<NativeContentObserverTransport>,
}
impl SettingsObserver {
    pub(crate) fn create_and_register(service: &Arc<InputMethodService>)
        -> Result<Arc<Self>, CallbackFailure> {
        let callbacks = service.callbacks()?;
        let handler = callbacks.main_handler()?.create_handler(false, false);
        let fields = Arc::new(ObserverFields { show_ime_with_hard_keyboard: Mutex::new(0) });
        let weak = Arc::downgrade(service);
        let same_fields = fields.clone();
        let factory: Arc<crate::native_content_runtime::ContentObserverCallbackFactory> = Arc::new(move || {
            let service = weak.upgrade().ok_or_else(|| crate::native_abstract_input_method_service::service::unpaired(
                "SettingsObserver original Service root was lost before publication"))?;
            let (callbacks, _source) = service.active()?;
            let fields = same_fields.clone();
            let weak = Arc::downgrade(&service);
            // The resident factory keeps only inward edges. This returned
            // callback's original mTransport generation and every accepted
            // Handler turn hold the WHOLE Service/component/image reference.
            Ok(Arc::new(move |change: crate::native_content_runtime::ContentObserverChange| {
                for uri in change.uris {
                    let setting = NativeAppContextSettingsClient::show_ime_with_hard_keyboard_uri()
                        .map_err(ContentError::into_callback_failure)?;
                    if setting == uri {
                        let enabled = read_preference(callbacks.as_ref())?;
                        *fields.show_ime_with_hard_keyboard.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner) = if enabled { 2 } else { 1 };
                        let service = weak.upgrade().ok_or_else(|| crate::native_abstract_input_method_service::service::unpaired(
                            "active SettingsObserver generation lost its same Service"))?;
                        service.reset_state_for_configuration()?;
                    }
                }
                Ok(())
            }) as Arc<crate::native_content_runtime::FallibleContentObserverCallback>)
        });
        let transport = NativeContentObserverTransport::new_fallible_handler_rooted(
            crate::native_content_runtime::allocate_content_observer_id(), HandlerExecutor::new(&handler), factory)
            .map_err(ContentError::into_callback_failure)?;
        let observer = Arc::new(Self { service: Arc::downgrade(service), fields, transport });
        // Original receiver getContentResolver is evaluated before getUriFor;
        // same resolver Context user is read before the lazy ContentService lookup.
        let resolver = callbacks.content_resolver()?;
        let uri = NativeAppContextSettingsClient::show_ime_with_hard_keyboard_uri()
            .map_err(ContentError::into_callback_failure)?;
        let user = resolver.context_user_id();
        let target = callbacks.target_sdk_version()?;
        let endpoint = crate::native_content_adapter::framework_content_service()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let transport: Arc<dyn ContentObserverTransport> = observer.transport.clone();
        // No RAII registration: false or an exception does not perform the
        // original releaseContentObserver or revoke an already published Binder.
        crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeStartupDiag",
            &format!("DIAG tail phase=ime.settings_observer.register_call service_local={:p} observer_local={:p} user={user} target_sdk={target} payload=REDACTED",
                Arc::as_ptr(service), Arc::as_ptr(&observer)));
        let registered = resolver.register_retained_content_observer(
            &endpoint, &uri, false, transport, user, target);
        crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeStartupDiag",
            &format!("DIAG tail phase=ime.settings_observer.register_return service_local={:p} observer_local={:p} user={user} ok={} accepted={:?} payload=REDACTED",
                Arc::as_ptr(service), Arc::as_ptr(&observer), registered.is_ok(),
                registered.as_ref().ok().copied()));
        registered.map_err(ContentError::into_callback_failure)?;
        Ok(observer)
    }
    fn callbacks(&self) -> Result<Arc<dyn InputMethodServiceCallbacks>, CallbackFailure> {
        self.service.upgrade().ok_or_else(|| crate::native_abstract_input_method_service::service::unpaired(
            "SettingsObserver resident inward Service root is unavailable"))?.callbacks()
    }
    pub(crate) fn should_show_ime_with_hard_keyboard(&self) -> Result<bool, CallbackFailure> {
        if *self.fields.show_ime_with_hard_keyboard.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) == 0 {
            let enabled = read_preference(self.callbacks()?.as_ref())?;
            *self.fields.show_ime_with_hard_keyboard.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = if enabled { 2 } else { 1 };
        }
        let state = *self.fields.show_ime_with_hard_keyboard.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match state {
            2 => Ok(true), 1 => Ok(false),
            state => {
                native_log_println::println(6, &"InputMethodService".to_utf16_vec(),
                    &format!("Unexpected mShowImeWithHardKeyboard={state}").to_utf16_vec());
                Ok(false)
            }
        }
    }
    pub(crate) fn unregister(&self) -> Result<(), CallbackFailure> {
        let resolver = self.callbacks()?.content_resolver()?;
        let transport: Arc<dyn ContentObserverTransport> = self.transport.clone();
        resolver.unregister_retained_content_observer_with_service(&transport, ||
            crate::native_content_adapter::framework_content_service().map_err(|status|
                ContentError::Original(native_binder_failure_sdk::status_to_callback_failure(status))))
            .map_err(ContentError::into_callback_failure)
    }
}
fn read_preference(callbacks: &dyn InputMethodServiceCallbacks) -> Result<bool, CallbackFailure> {
    let resolver = callbacks.content_resolver()?;
    let user = resolver.context_user_id();
    NativeAppContextSettingsClient::new(resolver, user)
        .map_err(ContentError::into_callback_failure)?
        .secure_int("show_ime_with_hard_keyboard", 0).map(|value| value != 0)
        .map_err(ContentError::into_callback_failure)
}
