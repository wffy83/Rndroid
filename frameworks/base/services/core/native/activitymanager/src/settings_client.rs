// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AMS's original Settings.Global reads and ContentResolver observer registration.
use native_framework::{
    native_content_runtime::{ContentError, ContentObserverRegistration, ContentObserverServiceEndpoint,
        ContentObserverTransport, ContentUri},
    native_content_settings_client::{NativeSystemServerSettingsClient, SettingsNamespace},
    native_core_oj::native_decimal_parse,
    native_handler_runtime,
};
use native_utf16::EncodeUtf16 as _;
use std::sync::Arc;

const SYSTEM_USER_ID: i32 = 0;

/// AMS's Settings reads and observers on the original system Context.
#[derive(Clone)]
pub struct NativeActivityManagerSettingsClient { client: Arc<NativeSystemServerSettingsClient> }
impl NativeActivityManagerSettingsClient {
    pub fn new(client: Arc<NativeSystemServerSettingsClient>) -> Self {
        Self { client }
    }

    /// CoreSettingsObserver's same resolver, cache and original explicit user.
    /// The finite table discriminants are the existing Settings scalar family:
    /// 0 System, 1 Secure, 2 Global. No settings are interpreted in AMS.
    pub fn core_setting_string(&self, table: u8, name: &str)
        -> Result<Option<String>, native_handler_runtime::CallbackFailure> {
        let namespace = match table {
            0 => SettingsNamespace::System,
            1 => SettingsNamespace::Secure,
            2 => SettingsNamespace::Global,
            _ => unreachable!("original three Settings namespaces"),
        };
        let user = if table == 2 { SYSTEM_USER_ID } else { self.client.resolver().context_user_id() };
        self.client.string_for_user(namespace, name, user).map_err(ContentError::into_callback_failure)
    }
    /// The observer is owned by Android registration, not a scoped Native
    /// subscription. A later constructor failure must not unregister its prefix.
    pub fn register_core_setting_observer(&self, service: &Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>, table: u8, name: &str, target_sdk: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let table = match table { 0 => "system", 1 => "secure", 2 => "global",
            _ => unreachable!("original three Settings namespaces") };
        let uri = ContentUri::parse(format!("content://settings/{table}/{name}"))
            .map_err(ContentError::into_callback_failure)?;
        self.client.resolver().register_retained_content_observer(service, &uri, false,
            observer, self.client.resolver().context_user_id(), target_sdk)
            .map(|_| ()).map_err(ContentError::into_callback_failure)
    }
    /// CachedAppOptimizer's live nullable Settings.Global string on AMS's same resolver.
    pub fn cached_apps_freezer_enabled(&self)
        -> Result<Option<String>, native_handler_runtime::CallbackFailure> {
        self.client.string_for_user(SettingsNamespace::Global,
            "cached_apps_freezer", SYSTEM_USER_ID).map_err(ContentError::into_callback_failure)
    }

    /// Original SettingsContentObserver registration; the ContentResolver's caught
    /// RemoteException is still a missing registration, not a readiness substitute.
    pub fn register_cached_apps_freezer_observer(&self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>, target_sdk: i32,
    ) -> Result<Option<ContentObserverRegistration>, native_handler_runtime::CallbackFailure> {
        let uri = ContentUri::parse("content://settings/global/cached_apps_freezer")
            .map_err(ContentError::into_callback_failure)?;
        self.client.resolver().register_content_observer(service, &uri, false,
            observer, SYSTEM_USER_ID, target_sdk).map_err(ContentError::into_callback_failure)
    }

    /// The raw value consumed by the one ActivityManagerConstants KeyValueListParser instance.
    pub fn constants_raw(&self) -> Result<Option<String>, native_handler_runtime::CallbackFailure> {
        self.core_setting_string(2,"activity_manager_constants")
    }

    /// Settings.Global.getInt for Constants' two startup logging flags and conditional heap
    /// dump setting; this reads the same retained ContentResolver as observer registration.
    pub fn constants_global_int(&self, name: &str, default: i32) -> Result<i32, native_handler_runtime::CallbackFailure> {
        if !matches!(name, "activity_starts_logging_enabled"
            | "foreground_service_starts_logging_enabled"
            | "enable_automatic_system_server_heap_dumps") {
            return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,format!("unknown ActivityManagerConstants integer setting: {name}"))));
        }
        self.core_setting_string(2,name).map(|value|value.and_then(|value|
            native_decimal_parse::i32_from_utf16(&value.to_utf16_vec())).unwrap_or(default))
    }

    /// ActivityManagerConstants.start registers its one ContentObserver Binder against four
    /// original Global setting URIs (the heap-dump URI only when the resource gate is true).
    /// The caller reuses the same observer object and merges successful registrations.
    pub fn register_constants_observer(&self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>, name: &str, target_sdk: i32,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        if !matches!(name, "activity_manager_constants"
            | "activity_starts_logging_enabled"
            | "foreground_service_starts_logging_enabled"
            | "enable_automatic_system_server_heap_dumps") {
            return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,format!("unknown ActivityManagerConstants Global setting: {name}"))));
        }
        self.register_core_setting_observer(&service,observer,2,name,target_sdk)
    }

    /// AMS.addErrorToDropBox's live Global getInt for the per-tag logcat line count.
    pub fn dropbox_logcat_lines(&self, tag: &str) -> Result<i32, String> {
        self.global_int_or(&format!("logcat_for_{tag}"), 0)
    }

    /// AMS.addErrorToDropBox's live Global getInt for its per-tag data-file byte limit.
    pub fn dropbox_max_error_bytes(&self, tag: &str) -> Result<i32, String> {
        self.global_int_or(&format!("max_error_bytes_for_{tag}"), 192 * 1024)
    }
    pub fn debug_app(&self) -> Result<Option<String>, String> {
        self.client.global_string("debug_app")
    }
    pub fn wait_for_debugger(&self) -> Result<bool, String> {
        self.global_int("wait_for_debugger").map(|value| value != 0)
    }
    pub fn always_finish_activities(&self) -> Result<bool, String> {
        self.global_int("always_finish_activities").map(|value| value != 0)
    }
    fn global_int(&self, name: &str) -> Result<i32, String> {
        self.global_int_or(name, 0)
    }
    fn global_int_or(&self, name: &str, fallback: i32) -> Result<i32, String> {
        self.client.global_string(name)
            .map(|value| value.and_then(|value| native_decimal_parse::i32_from_utf16(
                &value.to_utf16_vec())).unwrap_or(fallback))
    }
    pub fn device_provisioned(&self) -> Result<bool, String> {
        self.client.global_string("device_provisioned")
            .map(|value| value.and_then(|value| native_decimal_parse::i32_from_utf16(
                &value.to_utf16_vec())).unwrap_or(0) != 0)
    }
    pub fn register_device_provisioned_observer(&self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>, target_sdk: i32,
    ) -> Result<Option<ContentObserverRegistration>, String> {
        let uri = ContentUri::parse("content://settings/global/device_provisioned")
            .map_err(|error| error.to_string())?;
        // ContentResolver's caught RemoteException can return no registration. Do not invent
        // a successful token or change that original void-call failure into a readiness gate.
        self.client.resolver().register_content_observer(
            service, &uri, false, observer, SYSTEM_USER_ID, target_sdk)
            .map_err(|error| error.to_string())
    }
}
