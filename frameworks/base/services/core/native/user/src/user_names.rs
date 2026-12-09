// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UserManagerService's owner-name cache and userWithName value completion. The original User
//! constructor and its configuration-change receiver must retain this same instance; this
//! component does not register a substitute receiver or publish a User service.

#[cfg(not(native_services_image))]
extern crate self as native_user_names;

use native_framework::native_configuration::Configuration;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_framework_resources::{typed_value, SystemResourceAssets};
use crate::native_user_state::UserRecord;
use std::sync::{Arc, Mutex};

mod ids { include!(concat!(env!("OUT_DIR"), "/user_name_resource_ids.rs")); }

struct ConfigurationState {
    last: Configuration,
    owner_changing_configurations: u32,
}

/// The original mOwnerName, mOwnerNameTypedValue change mask and mLastConfiguration.
/// Configuration work remains on User's constructor/main Handler, never on a new worker.
pub struct UserNames {
    resources: SystemResourceAssets,
    owner_name: Mutex<Option<Arc<str>>>,
    configuration: Mutex<ConfigurationState>,
}
impl UserNames {
    /// Forces the original resource read before User's persistent-state construction. The
    /// supplied assets must be the original system Context's shared Resources, not a new graph.
    pub fn new(resources: SystemResourceAssets) -> Result<Self, String> {
        let state = Self { resources, owner_name: Mutex::new(None),
            configuration: Mutex::new(ConfigurationState { last: Configuration::default(),
                owner_changing_configurations: 0 }) };
        state.invalidate(true)?;
        Ok(state)
    }

    /// Original mConfigurationChangeReceiver filter; unrelated broadcasts do not read Resources.
    /// Call on User's existing main Handler after the original broadcast delivery.
    pub fn on_configuration_broadcast(&self, action: Option<&str>) -> Result<(), String> {
        if action == Some("android.intent.action.CONFIGURATION_CHANGED") {
            self.invalidate(false)?;
        }
        Ok(())
    }

    fn invalidate(&self, force: bool) -> Result<(), String> {
        let current = native_framework::native_system_resources::configuration()?;
        let mut state = self.configuration.lock().unwrap_or_else(|e| e.into_inner());
        // User is a system process. Preserve updateFrom's mutations before any resource error.
        let changes = state.last.update_from(&current, true)?;
        if force || changes & state.owner_changing_configurations != 0 {
            let value = self.resources.resolve_resource(ids::OWNER_NAME, 0, true)
                .map_err(|error| error.to_string())?;
            state.owner_changing_configurations =
                native_framework::native_activity_info_config::from_native(value.changing_configurations());
            let name = if value.data_type() == 3 {
                value.string_value().map(str::to_owned)
            } else {
                typed_value::coerce_to_string(value.data_type(), value.data())
                    .map_err(|error| format!("User owner-name TypedValue: {error:?}"))?
            };
            *self.owner_name.lock().unwrap_or_else(|e| e.into_inner()) = name.map(Arc::from);
        }
        Ok(())
    }

    /// userWithName fills only a returned UserInfo value, never the persistent registry record.
    /// Existing names (including empty) win; user 0/main precede guest, and guest is read live.
    pub fn user_with_name(&self, original: &UserRecord) -> Result<UserRecord, CallbackFailure> {
        let mut value = original.clone();
        if original.name.is_some() { return Ok(value); }
        let name = if original.id == 0 || original.is_main() {
            self.owner_name.lock().unwrap_or_else(|e| e.into_inner())
                .as_ref().map(|name| name.to_string())
        } else if original.is_guest() {
            Some(self.resources.string(ids::GUEST_NAME).map_err(|error| {
                let failure = native_framework::native_system_resources::preload_read_failure(error);
                // SAFETY: both this guard's SystemResourceAssets destructor and
                // Runtime capture/release code reside in Framework, outside any
                // APP image. Clone retains the same Resources graph until the
                // original failure's readout/final destruction has returned.
                failure
            })?)
        } else { None };
        if name.is_some() { value.name = name; }
        Ok(value)
    }
}
