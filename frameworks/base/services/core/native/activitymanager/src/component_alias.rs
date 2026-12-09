// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 ComponentAliasResolver's reached systemReady/DeviceConfig path.
//! The original source unconditionally disables alias resolution; no metadata scan or
//! PackageMonitor operation is reached from this version's update method.

use binder::SpIBinder;
use native_framework::native_handler_runtime::CallbackFailure;
use std::collections::BTreeMap;
use std::sync::Mutex;

struct State {
    platform_compat: Option<SpIBinder>,
    #[allow(dead_code)] // Original resolver dump/resolve state, currently always false in A14.
    enabled: bool,
    #[allow(dead_code)] // Original dump/config state, retained even when alias resolution is off.
    enabled_by_device_config: bool,
    #[allow(dead_code)] // Original dump/config state; not discarded to suppress unpaired readers.
    overrides: String,
    from_to: BTreeMap<native_framework::native_intent::ComponentName,
        native_framework::native_intent::ComponentName>,
}

pub(crate) struct ComponentAliasResolver(Mutex<State>);
impl ComponentAliasResolver {
    pub(crate) fn new() -> Self {
        Self(Mutex::new(State { platform_compat: None, enabled: false,
            enabled_by_device_config: false, overrides: String::new(),
            from_to: BTreeMap::new() }))
    }

    pub(crate) fn on_system_ready(&self, enabled_by_device_config: bool, overrides: String)
        -> Result<(), CallbackFailure> {
        {
            let mut state = self.0.lock().unwrap_or_else(|error| error.into_inner());
            let service = native_framework::native_framework_service_manager::get_service(
                "platform_compat").map_err(CallbackFailure::new)?;
            if let Some(service) = &service {
                // The original casts the actual locally published PlatformCompat Binder.
                // Use that same publisher's local interface, not a publication boolean,
                // copied authority or an opaque Binder data/layout cast.
                if native_framework::native_framework_binder_client::LocalInterface::query(
                    service, native_framework::native_compat_changes_client::DESCRIPTOR).is_none() {
                    return Err(CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "ComponentAliasResolver non-PlatformCompat local Binder is unpaired")));
                }
            }
            state.platform_compat = service;
        }
        native_framework::native_log_output::debug(
            native_framework::native_log_output::SYSTEM, "ComponentAliasResolver",
            "Compat listener set.");
        self.update(enabled_by_device_config, overrides);
        Ok(())
    }

    pub(crate) fn update(&self, enabled_by_device_config: bool, overrides: String) {
        let mut state = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if state.platform_compat.is_none() { return; }
        // Android 14 ComponentAliasResolver.update: "Never enable it." Initial false
        // never changes, so neither the FgThread PackageMonitor post nor refresh is reached.
        state.enabled = false;
        state.enabled_by_device_config = enabled_by_device_config;
        state.overrides = overrides;
        state.from_to.clear();
    }
}
