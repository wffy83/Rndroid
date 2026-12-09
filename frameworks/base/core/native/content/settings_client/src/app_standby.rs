// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppStandby's two live Settings.Global gates over the retained system Context resolver.
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;

const APP_STANDBY_ENABLED: &str = "app_standby_enabled";
const ADAPTIVE_BATTERY_MANAGEMENT_ENABLED: &str = "adaptive_battery_management_enabled";

#[derive(Clone)]
pub struct NativeAppStandbySettingsClient {
    pub(super) client: Arc<NativeSystemServerSettingsClient>,
}

impl NativeAppStandbySettingsClient {
    /// registerContentObserver(Global.getUriFor(APP_STANDBY_ENABLED), false, observer).
    pub fn register_app_standby_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        self.register_global_observer(service, observer, APP_STANDBY_ENABLED, target_sdk)
    }

    /// The same observer is registered a second time; this separate handle preserves the
    /// first registration if the second registration throws, as in the original constructor.
    pub fn register_adaptive_battery_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        self.register_global_observer(
            service,
            observer,
            ADAPTIVE_BATTERY_MANAGEMENT_ENABLED,
            target_sdk,
        )
    }

    /// Settings.Global.getInt(APP_STANDBY_ENABLED, 1) == 1. AppStandby's Java
    /// `runtimeFlag` initializer reads this even when its separately computed
    /// `config_enableAutoPowerModes` build flag is false.
    pub fn app_standby_enabled(&self) -> Result<bool, String> {
        self.global_enabled(APP_STANDBY_ENABLED)
    }

    /// Settings.Global.getInt(ADAPTIVE_BATTERY_MANAGEMENT_ENABLED, 1) == 1.
    /// The caller must preserve Java's short circuit after APP_STANDBY_ENABLED.
    pub fn adaptive_battery_management_enabled(&self) -> Result<bool, String> {
        self.global_enabled(ADAPTIVE_BATTERY_MANAGEMENT_ENABLED)
    }

    fn register_global_observer(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        name: &str,
        target_sdk: i32,
    ) -> Result<ContentObserverRegistration, String> {
        let uri = ContentUri::parse(format!("content://settings/global/{name}"))
            .map_err(|error| format!("parsing AppStandby Global URI: {error}"))?;
        self.client
            .resolver
            .register_content_observer(service, &uri, false, observer, SYSTEM_USER_ID, target_sdk)
            .map_err(|error| format!("registering AppStandby {name} observer: {error}"))?
            .ok_or_else(|| format!("ContentService ignored AppStandby {name} observer"))
    }

    fn global_enabled(&self, name: &str) -> Result<bool, String> {
        self.client
            .read_name_value(CALL_GET_GLOBAL, name, SYSTEM_USER_ID)
            .map(|value| {
                value
                    .and_then(|text| {
                        native_decimal_parse::i32_from_utf16(
                            &text.to_utf16_vec(),
                        )
                    })
                    .unwrap_or(1)
                    == 1
            })
    }
}
