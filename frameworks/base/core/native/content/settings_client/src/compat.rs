// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PlatformCompat's Settings.Global observer uses the same Context resolver and provider holder.
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;

const KEY: &str = "force_non_debuggable_final_build_for_compat";
#[derive(Clone)]
pub struct NativeCompatSettingsClient { pub(super) client: Arc<NativeSystemServerSettingsClient> }
impl NativeCompatSettingsClient {
    pub fn force_non_debuggable_final_build(&self) -> Result<bool, String> {
        self.client.read_name_value(CALL_GET_GLOBAL, KEY, SYSTEM_USER_ID)
            .map(|value| value.and_then(|value| native_decimal_parse::i32_from_utf16(
                &value.to_utf16_vec())).unwrap_or(0) == 1)
    }
    pub fn register_observer(&self, service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>, target_sdk: i32,
    ) -> Result<Option<ContentObserverRegistration>, String> {
        let uri = ContentUri::parse(format!("content://settings/global/{KEY}"))
            .map_err(|error| error.to_string())?;
        self.client.resolver.register_content_observer(service, &uri, false, observer,
            SYSTEM_USER_ID, target_sdk).map_err(|error| error.to_string())
    }
}
