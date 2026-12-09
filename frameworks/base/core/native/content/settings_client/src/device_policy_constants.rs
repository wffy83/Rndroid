// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DPMS's one live Settings.Global.DEVICE_POLICY_CONSTANTS read and observer URI.

use super::{ContentObserverRegistration, ContentObserverServiceEndpoint,
    ContentObserverTransport, ContentUri, NativeSystemServerSettingsClient,
    CALL_GET_GLOBAL, SYSTEM_USER_ID, USER_ALL};
use std::sync::Arc;

const NAME: &str = "device_policy_constants";
const URI: &str = "content://settings/global/device_policy_constants";

/// A typed view of the process's existing Settings resolver and Global holder.
#[derive(Clone)]
pub struct NativeDevicePolicyConstantsSettingsClient {
    pub(super) client: Arc<NativeSystemServerSettingsClient>,
}

impl NativeDevicePolicyConstantsSettingsClient {
    /// Retains the original DPMS attribution Context's resolver, without creating a holder.
    pub fn from_resolver(resolver: super::NativeContentResolver)
        -> Result<Self, super::ContentError> {
        Ok(Self { client: super::device_policy_settings_client(resolver)? })
    }

    /// Settings.Global.getString for the live DPMS constants, preserving null.
    pub fn get_string(&self) -> Result<Option<String>, String> {
        self.client.read_name_value(CALL_GET_GLOBAL, NAME, SYSTEM_USER_ID)
    }

    /// `ContentResolver.registerContentObserver(uri, false, observer, USER_ALL)`.
    /// The caller retains each returned registration; an original caught remote failure
    /// may leave it absent, rather than inventing a successful observer token.
    pub fn register_observer(&self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>, target_sdk: i32,
    ) -> Result<Option<ContentObserverRegistration>, String> {
        let uri = ContentUri::parse(URI).map_err(|error| error.to_string())?;
        self.client.resolver.register_content_observer(
            service, &uri, false, observer, USER_ALL, target_sdk)
            .map_err(|error| error.to_string())
    }
}
