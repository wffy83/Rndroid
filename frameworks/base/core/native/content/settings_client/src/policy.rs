// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PhoneWindowManager's System/Secure/Global Settings over the already attached resolver.
//! This is a typed view of the existing provider holders, not another Settings cache.

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;

#[derive(Clone)]
pub struct NativePolicySettingsClient {
    pub(super) client: Arc<NativeSystemServerSettingsClient>,
}


impl NativePolicySettingsClient {
    /// Same NameValueCache read, retaining its original Throwable for Policy's new callbacks.
    pub fn int_for_user_original(&self, namespace: SettingsNamespace, name: &str,
        fallback: i32, user: i32) -> Result<i32, native_handler_runtime::CallbackFailure> {
        self.client.read_name_value_typed(namespace.method(), name, user)
            .map(|value| value.and_then(|text| native_decimal_parse::i32_from_utf16(
                &text.to_utf16_vec())).unwrap_or(fallback))
            .map_err(ContentError::into_callback_failure)
    }
    /// Original Global current-system-user read on the same resolver/cache.
    pub fn global_int_original(&self, name: &str, fallback: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        self.int_for_user_original(SettingsNamespace::Global, name, fallback, SYSTEM_USER_ID)
    }
    /// Original Global.putInt on this same resolver, preserving the provider failure.
    pub fn global_put_int_original(&self, name: &str, value: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.client.write_global_string(name, &value.to_string())
            .map_err(ContentError::into_callback_failure)
    }
    /// Same Global long parsing/fallback and original provider failure carrier.
    pub fn global_long_original(&self, name: &str, fallback: i64)
        -> Result<i64, native_handler_runtime::CallbackFailure> {
        self.client.read_name_value_typed(CALL_GET_GLOBAL, name, SYSTEM_USER_ID)
            .map(|value| value.and_then(|text| native_decimal_parse::i64_from_utf16(
                &text.to_utf16_vec())).unwrap_or(fallback))
            .map_err(ContentError::into_callback_failure)
    }
    /// Same nullable Settings.Secure value and requested-user resolution.
    pub fn secure_string_for_user_original(&self, name: &str, user: i32)
        -> Result<Option<String>, native_handler_runtime::CallbackFailure> {
        self.client.read_name_value_typed(CALL_GET_SECURE, name, user)
            .map_err(ContentError::into_callback_failure)
    }
    pub fn matches_resolver(&self, resolver: &NativeContentResolver) -> bool {
        self.client.resolver.same_instance(resolver)
    }
    /// Register one of the original SettingsObserver's fourteen URIs. The caller retains
    /// each successful registration before attempting the next, preserving partial effects.
    pub fn register_observer_uri(&self, service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>, namespace: SettingsNamespace,
        name: &str, target_sdk: i32) -> Result<Option<ContentObserverRegistration>, native_handler_runtime::CallbackFailure> {
        let uri = ContentUri::parse(format!("{}{name}", namespace.uri_prefix()))
            .map_err(ContentError::into_callback_failure)?;
        self.client.resolver.register_content_observer(service, &uri, false, observer,
            USER_ALL, target_sdk).map_err(ContentError::into_callback_failure)
    }
    pub fn int_for_user(&self, namespace: SettingsNamespace, name: &str,
        fallback: i32, user_id: i32) -> Result<i32, String> {
        self.client.read_name_value(namespace.method(), name, user_id)
            .map(|value| value.and_then(|text| native_decimal_parse::i32_from_utf16(
                &text.to_utf16_vec())).unwrap_or(fallback))
    }
    pub fn global_int(&self, name: &str, fallback: i32) -> Result<i32, String> {
        self.int_for_user(SettingsNamespace::Global, name, fallback, SYSTEM_USER_ID)
    }
    pub fn global_long(&self, name: &str, fallback: i64) -> Result<i64, String> {
        self.client.read_name_value(CALL_GET_GLOBAL, name, SYSTEM_USER_ID)
            .map(|value| value.and_then(|text| native_decimal_parse::i64_from_utf16(
                &text.to_utf16_vec())).unwrap_or(fallback))
    }
    pub fn secure_string_for_user(&self, name: &str, user_id: i32)
        -> Result<Option<String>, String> {
        self.client.read_name_value(CALL_GET_SECURE, name, user_id)
    }
}
