// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BiometricService.SettingObserver. The same shared Secure holder and
//! actual Context resolver supply values; no biometric-local Settings cache is added.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::{native_content_runtime::{allocate_content_observer_id,
    ContentObserverChange, ContentObserverTransport, ContentUri, NativeContentResolver,
    NativeContentObserverTransport, ContentError},
    native_content_settings_client::NativeAppContextSettingsClient,
    native_context_impl::NativeApplicationContext,
    native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor}, native_throwable_sdk};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const NAMES: [&str; 5] = ["face_unlock_keyguard_enabled", "face_unlock_app_enabled",
    "face_unlock_always_require_confirmation", "biometric_keyguard_enabled", "biometric_app_enabled"];

/// Original EnabledOnKeyguardCallback virtual method. Its Binder registration,
/// link/death and actual nullable callback must be paired when that API is selected;
/// this constructor does not issue a fake registration or insert a placeholder.
pub(in crate::biometric_service) trait EnabledOnKeyguardCallback: Send + Sync {
    fn notify(&self, enabled: bool, user: i32) -> Result<(), CallbackFailure>;
}
pub(in crate::biometric_service) type EnabledCallbacks = Arc<Mutex<Vec<Arc<dyn EnabledOnKeyguardCallback>>>>;
#[derive(Default)]
struct Values {
    keyguard: HashMap<i32, bool>, apps: HashMap<i32, bool>, confirmation: HashMap<i32, bool>,
}

pub(in crate::biometric_service) struct SettingObserver {
    resolver: NativeContentResolver,
    settings: NativeAppContextSettingsClient,
    callbacks: EnabledCallbacks,
    uris: [ContentUri; 5],
    legacy_face_only: bool,
    target_sdk: i32,
    transport: once_cell::sync::OnceCell<Arc<NativeContentObserverTransport>>,
    values: Mutex<Values>,
}

impl SettingObserver {
    pub(in crate::biometric_service) fn new(context: &NativeApplicationContext, handler: &Handler,
        callbacks: EnabledCallbacks) -> Result<Arc<Self>, CallbackFailure> {
        // These original URI instance initializers run before the constructor's
        // getContentResolver, and keep their declared order.
        let mut uris = Vec::new();
        for name in NAMES {
            let uri = NativeAppContextSettingsClient::secure_uri_for_unmoved_name(
                &name.to_utf16_vec());
            uris.push(ContentUri::parse(String::from_utf16_lossy(&uri.spelling()))
                .map_err(ContentError::into_callback_failure)?);
        }
        let resolver = context.content_resolver().map_err(boundary)?;
        let settings = NativeAppContextSettingsClient::new(resolver.clone(), context.user_id() as i32)
            .map_err(ContentError::into_callback_failure)?;
        let package = context.package_manager().map_err(status_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let has_fingerprint = package.has_system_feature(Some("android.hardware.fingerprint"), 0)
            .map_err(status_failure)?;
        let package = context.package_manager().map_err(status_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let has_face = package.has_system_feature(Some("android.hardware.biometrics.face"), 0)
            .map_err(status_failure)?;
        let legacy_face_only = native_framework::native_build_time_owner::device_initial_sdk_int()? <= 29 && has_face && !has_fingerprint;
        let observer = Arc::new(Self { resolver, settings, callbacks,
            uris: uris.try_into().unwrap_or_else(|_| unreachable!("five original URI fields")),
            legacy_face_only, target_sdk: context.application_target_sdk().map_err(boundary)?,
            transport: once_cell::sync::OnceCell::new(), values: Mutex::new(Values::default()) });
        let inward = Arc::downgrade(&observer);
        let factory = Arc::new(move || {
            let owner = inward.upgrade().ok_or_else(|| boundary("Biometric SettingObserver issuer retired".to_owned()))?;
            let callback: Arc<native_framework::native_content_runtime::FallibleContentObserverCallback> =
                Arc::new(move |change| owner.changed(change));
            Ok(callback)
        });
        let transport = NativeContentObserverTransport::new_fallible_handler_rooted(
            allocate_content_observer_id(), HandlerExecutor::new(handler), factory)
            .map_err(ContentError::into_callback_failure)?;
        observer.transport.set(transport).unwrap_or_else(|_| unreachable!("one original transport"));
        observer.update_content_observer()?;
        Ok(observer)
    }

    pub(in crate::biometric_service) fn update_content_observer(&self) -> Result<(), CallbackFailure> {
        let transport: Arc<dyn ContentObserverTransport> = self.transport.get()
            .ok_or_else(|| boundary("Biometric SettingObserver transport is absent".to_owned()))?.clone();
        self.resolver.unregister_retained_content_observer_with_service(&transport, || {
            native_framework::native_content_adapter::framework_content_service()
                .map_err(status_failure).map_err(ContentError::Original)
        }).map_err(ContentError::into_callback_failure)?;
        let first = if self.legacy_face_only { 0 } else { 3 };
        for index in [first, first + 1, 2] {
            // Original unregister detaches its old generation first. Each register
            // then obtains the same process-cached ContentService, and accepted
            // registrations persist if a later call throws. No RAII unregister.
            let service = native_framework::native_content_adapter::framework_content_service()
                .map_err(status_failure)?;
            self.resolver.register_retained_content_observer(&service, &self.uris[index],
                false, Arc::clone(&transport), -1, self.target_sdk)
                .map_err(ContentError::into_callback_failure)?;
        }
        Ok(())
    }

    fn changed(&self, change: ContentObserverChange) -> Result<(), CallbackFailure> {
        // ContentObserver's collection overload calls the three-argument onChange
        // once for every URI, preserving wire order and the same user ID.
        for uri in change.uris { self.on_change(change.self_change, &uri, change.user_id)?; }
        Ok(())
    }
    fn on_change(&self, self_change: bool, uri: &ContentUri, user: i32)
        -> Result<(), CallbackFailure> {
        let Some(index) = self.uris.iter().position(|candidate| candidate == uri) else { return Ok(()); };
        let default = i32::from(index != 2);
        let value = self.settings.secure_int_for_user(NAMES[index], default, user)
            .map_err(ContentError::into_callback_failure)? != 0;
        {
            let mut fields = self.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match index {
                0 | 3 => { fields.keyguard.insert(user, value); },
                1 | 4 => { fields.apps.insert(user, value); },
                2 => { fields.confirmation.insert(user, value); },
                _ => unreachable!("five original URI fields"),
            }
        }
        if index == 0 || index == 3 {
            // Original current-user query is before !selfChange, even on the
            // lazy getter's selfChange=true call. Keep that failure/identity order.
            if user == native_framework::native_activity_manager_framework_client::current_user_id()
                .map_err(status_failure)? && !self_change {
                self.notify_enabled_on_keyguard_callbacks(user)?;
            }
        }
        Ok(())
    }
    pub(in crate::biometric_service) fn notify_enabled_on_keyguard_callbacks(&self, user: i32) -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let callback = self.callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned();
            let Some(callback) = callback else { return Ok(()); };
            let enabled = self.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .keyguard.get(&user).copied().unwrap_or(true);
            callback.notify(enabled, user)?;
            index += 1;
        }
    }
    // Authentication/Keyguard registration queries select these original methods
    // later. They are retained, not considered exercised by service construction.
    #[allow(dead_code)]
    pub(in crate::biometric_service) fn enabled_on_keyguard(&self, user: i32) -> Result<bool, CallbackFailure> {
        if !self.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keyguard.contains_key(&user) {
            self.on_change(true, &self.uris[if self.legacy_face_only { 0 } else { 3 }], user)?;
        }
        self.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keyguard.get(&user).copied().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}
fn status_failure(status: binder::Status) -> CallbackFailure {
    native_framework::native_binder_failure_sdk::status_to_callback_failure(status)
}
fn boundary(message: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
