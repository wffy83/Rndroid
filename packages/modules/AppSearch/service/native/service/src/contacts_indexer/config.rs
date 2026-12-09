// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FrameworkContactsIndexerConfig uncached DeviceConfig getters.
use native_device_config_read::DeviceConfigInterface;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_handler_runtime::CallbackFailure;
/// Original config object; Settings/DeviceConfig still own reads and parser state.
#[derive(Clone)]
pub struct ContactsIndexerConfig(SystemServerDeviceConfig);
impl ContactsIndexerConfig {
    /// Original stateless FrameworkContactsIndexerConfig over DeviceConfig's shared owner.
    pub fn new(properties: SystemServerDeviceConfig) -> Self {
        Self(properties)
    }
    /// Original default-true admission, evaluated after AppSearch onStart.
    pub fn enabled(&self) -> Result<bool, CallbackFailure> {
        self.0
            .get_boolean("appsearch", "contacts_indexer_enabled", true)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original first-run CP2 query limit, not a client-side truncation.
    pub fn first_run_limit(&self) -> Result<i32, CallbackFailure> {
        self.0
            .get_int("appsearch", "contacts_instant_indexing_limit", 1000)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original persisted maintenance interval, default thirty days.
    pub fn full_interval(&self) -> Result<i64, CallbackFailure> {
        self.0
            .get_long(
                "appsearch",
                "contacts_full_update_interval_millis",
                30 * 86_400_000,
            )
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original full-update CP2 query limit.
    pub fn full_limit(&self) -> Result<i32, CallbackFailure> {
        self.0
            .get_int("appsearch", "contacts_indexer_full_update_limit", 10_000)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original delta-update CP2 query limit.
    pub fn delta_limit(&self) -> Result<i32, CallbackFailure> {
        self.0
            .get_int("appsearch", "contacts_indexer_delta_update_limit", 1000)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original live Person schema flag, default false.
    pub fn index_names(&self) -> Result<bool, CallbackFailure> {
        self.0
            .get_boolean(
                "appsearch",
                "contacts_index_first_middle_and_last_names",
                false,
            )
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
}
