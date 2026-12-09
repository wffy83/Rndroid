// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Secure Settings operations used by the framework-internal accessibility shortcut controller.
//! The handle borrows the process's existing resolver and Secure provider holder.

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;

const SETUP_COMPLETE: &str = "user_setup_complete";
const TARGET: &str = "accessibility_shortcut_target_service";
const ON_LOCK_SCREEN: &str = "accessibility_shortcut_on_lock_screen";
const DIALOG_SHOWN: &str = "accessibility_shortcut_dialog_shown";

#[derive(Clone)]
pub struct NativeAccessibilityShortcutSettingsClient {
    pub(super) client: Arc<NativeSystemServerSettingsClient>,
}

impl NativeAccessibilityShortcutSettingsClient {
    /// Check that the handle and Policy Context retain the same ContentResolver object.
    pub fn matches_resolver(&self, resolver: &NativeContentResolver) -> bool {
        self.client.resolver.same_instance(resolver)
    }

    /// Settings.Secure.getIntForUser(USER_SETUP_COMPLETE, 0, userId) == 1.
    pub fn user_setup_complete(&self, user_id: i32) -> Result<bool, String> {
        self.secure_int_or(SETUP_COMPLETE, 0, user_id)
            .map(|value| value == 1)
    }

    /// Settings.Secure.getStringForUser(ACCESSIBILITY_SHORTCUT_TARGET_SERVICE, userId).
    pub fn target(&self, user_id: i32) -> Result<Option<String>, String> {
        self.client
            .read_name_value(CALL_GET_SECURE, TARGET, user_id)
    }

    /// Settings.Secure.getIntForUser(ACCESSIBILITY_SHORTCUT_DIALOG_SHOWN, NOT_SHOWN, userId).
    pub fn dialog_shown(&self, user_id: i32) -> Result<i32, String> {
        self.secure_int_or(DIALOG_SHOWN, 0, user_id)
    }

    /// Settings.Secure.getIntForUser(ACCESSIBILITY_SHORTCUT_ON_LOCK_SCREEN, dialog, userId).
    pub fn on_lock_screen(&self, user_id: i32, dialog: i32) -> Result<i32, String> {
        self.secure_int_or(ON_LOCK_SCREEN, dialog, user_id)
    }

    /// Original setup observer has its own Binder identity and registers for only this user.
    pub fn register_setup_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        user_id: i32,
        target_sdk: i32,
    ) -> Result<Option<ContentObserverRegistration>, String> {
        self.register(service, observer, SETUP_COMPLETE, user_id, target_sdk)
    }

    /// Register the same shortcut-settings observer for three Secure URIs, in Java order,
    /// with USER_ALL. A swallowed remote registration failure does not skip later URIs.
    pub fn register_shortcut_observers(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32,
    ) -> Result<Option<ContentObserverRegistration>, String> {
        let mut registrations: Option<ContentObserverRegistration> = None;
        for key in [TARGET, ON_LOCK_SCREEN, DIALOG_SHOWN] {
            let next =
                self.register(service.clone(), observer.clone(), key, USER_ALL, target_sdk)?;
            registrations = match (registrations, next) {
                (Some(first), Some(second)) => {
                    Some(ContentObserverRegistration::merge(first, second))
                }
                (Some(first), None) => Some(first),
                (None, Some(second)) => Some(second),
                (None, None) => None,
            };
        }
        Ok(registrations)
    }

    /// Settings.Secure.putStringForUser(target, "", userId); caller ignores its bool result.
    pub fn clear_target(&self, user_id: i32) -> Result<bool, String> {
        self.client
            .write_secure_string_for_user(TARGET, "", user_id)
            .map_err(|error| error.to_string())
    }

    fn secure_int_or(&self, key: &str, fallback: i32, user_id: i32) -> Result<i32, String> {
        self.client
            .read_name_value(CALL_GET_SECURE, key, user_id)
            .map(|value| {
                value
                    .and_then(|text| {
                        native_decimal_parse::i32_from_utf16(
                            &text.to_utf16_vec(),
                        )
                    })
                    .unwrap_or(fallback)
            })
    }

    fn register(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        key: &str,
        user_id: i32,
        target_sdk: i32,
    ) -> Result<Option<ContentObserverRegistration>, String> {
        let uri = ContentUri::parse(format!("content://settings/secure/{key}"))
            .map_err(|error| error.to_string())?;
        self.client
            .resolver
            .register_content_observer(service, &uri, false, observer, user_id, target_sdk)
            .map_err(|error| error.to_string())
    }
}
