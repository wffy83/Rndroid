// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RestrictedModeObserver's Global setting on the process-shared Settings resolver.
use native_framework::{
    native_content_runtime::{ContentError, ContentObserverRegistration, ContentObserverServiceEndpoint,
        ContentObserverTransport, ContentUri, NativeContentResolver},
    native_content_settings_client::{NativeSystemServerSettingsClient, SettingsNamespace},
    native_core_oj::native_decimal_parse,
};
use native_utf16::EncodeUtf16 as _;
use std::sync::Arc;

const SYSTEM_USER_ID: i32 = 0;

const NAME: &str = "restricted_networking_mode";

/// NetworkPolicy's view of its original Settings resolver and provider holder.
#[derive(Clone)]
pub struct NativeNetworkPolicySettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
}

impl NativeNetworkPolicySettingsClient {
    pub fn new(client: Arc<NativeSystemServerSettingsClient>) -> Self {
        Self { client }
    }

    /// Confirms the retained Settings holder belongs to this service's original Context.
    pub fn matches_resolver(&self, resolver: &NativeContentResolver) -> bool {
        self.client.resolver().same_instance(resolver)
    }
    /// Settings.Global.getInt(RESTRICTED_NETWORKING_MODE, 0) != 0.
    pub fn restricted_networking_mode(&self) -> Result<bool, ContentError> {
        Ok(self.global_int(NAME)? != 0)
    }

    /// Settings.Global.getInt(DEFAULT_RESTRICT_BACKGROUND_DATA, 0) == 1.
    pub fn default_restrict_background(&self) -> Result<bool, ContentError> {
        Ok(self.global_int("default_restrict_background_data")? == 1)
    }

    fn global_int(&self, name: &str) -> Result<i32, ContentError> {
        let value = self.client.string_for_user(SettingsNamespace::Global, name, SYSTEM_USER_ID)?;
        Ok(value.and_then(|value| native_decimal_parse::i32_from_utf16(
            &value.to_utf16_vec())).unwrap_or(0))
    }

    /// Original ContentObserver(null) registration: notifyForDescendants=false, same Context
    /// user and target SDK, with no eager callback synthesized by this projection.
    pub fn register_restricted_mode_observer(&self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        context_user: i32, target_sdk: i32,
    ) -> Result<Option<ContentObserverRegistration>, ContentError> {
        let uri = ContentUri::parse("content://settings/global/restricted_networking_mode")?;
        self.client.resolver().register_content_observer(service, &uri, false, observer,
            context_user, target_sdk)
    }
}
