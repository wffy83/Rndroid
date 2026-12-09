// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ServiceConfigAccessor's AUTO_TIME access over the existing Settings owner.
use native_framework::{
    native_content_runtime::{ContentError, ContentObserverRegistration, ContentObserverServiceEndpoint,
        ContentObserverTransport, ContentUri},
    native_content_settings_client::{NativeSystemServerSettingsClient, SettingsNamespace},
    native_core_oj::native_decimal_parse,
};
use native_utf16::EncodeUtf16 as _;
use std::sync::Arc;

const SYSTEM_USER_ID: i32 = 0;

/// TimeDetector's view of the existing system Context and Global provider holder.
#[derive(Clone)]
pub struct NativeTimeDetectorSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

impl NativeTimeDetectorSettingsClient {
    pub fn new(client: Arc<NativeSystemServerSettingsClient>) -> Self {
        Self { client }
    }

    /// Settings.Global.getInt(AUTO_TIME, 1) > 0; malformed and absent values use the default.
    pub fn get_auto_time_enabled(&self) -> Result<bool, ContentError> {
        let value =
            self.client
                .string_for_user(SettingsNamespace::Global, "auto_time", SYSTEM_USER_ID)?;
        Ok(value
            .and_then(|value| {
                native_decimal_parse::i32_from_utf16(&value.to_utf16_vec())
            })
            .unwrap_or(1)
            > 0)
    }

    /// Original putInt result. The accessor owns the preceding reread/comparison and deliberately
    /// ignores false, rather than treating a caught remote write failure as service readiness.
    pub fn put_auto_time_enabled(&self, enabled: bool) -> Result<bool, ContentError> {
        self.client
            .write_global_int("auto_time", i32::from(enabled))
    }

    /// The accessor supplies its same ContentObserver on the Context main Handler. Preserve
    /// notifyForDescendants=true and the registering Context's user, not USER_ALL.
    pub fn register_auto_time_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        context_user: i32,
        target_sdk: i32,
    ) -> Result<Option<ContentObserverRegistration>, ContentError> {
        let uri = ContentUri::parse("content://settings/global/auto_time")?;
        self.client.resolver().register_content_observer(
            service,
            &uri,
            true,
            observer,
            context_user,
            target_sdk,
        )
    }
}
