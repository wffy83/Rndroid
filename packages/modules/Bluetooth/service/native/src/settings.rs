// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

//! BluetoothManagerService.java's persisted startup state and radio mode settings.

use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_log_output::{debug_record, MAIN};
use native_framework::native_system_properties;

const TAG: &str = "BluetoothManagerService";
const BLUETOOTH_ON: &str = "bluetooth_on";
const BLUETOOTH_OFF: i32 = 0;
const BLUETOOTH_ON_BLUETOOTH: i32 = 1;
const BLUETOOTH_ON_AIRPLANE: i32 = 2;
const SYSTEM_USER: i32 = 0;
const BLUETOOTH_NAME: &str = "bluetooth_name";
const BLUETOOTH_ADDRESS: &str = "bluetooth_address";
const BLUETOOTH_ADDR_VALID: &str = "bluetooth_addr_valid";
pub(super) const SATELLITE_MODE_RADIOS: &str = "satellite_mode_radios";
pub(super) const SATELLITE_MODE_ENABLED: &str = "satellite_mode_enabled";

/// Retains the Bluetooth manager's original system Context Settings resolver.
/// The manager serializes writes to its adapter identity fields.
pub struct BluetoothSettings(NativeSettingsIntClient);

impl BluetoothSettings {
    /// Use the same resolver for each lookup and write in the original manager.
    pub fn new(settings: NativeSettingsIntClient) -> Self {
        Self(settings)
    }

    /// The persisted value of the original global airplane-mode setting.
    pub fn airplane_mode_on(&self) -> Result<bool, CallbackFailure> {
        Ok(self.0.global("airplane_mode_on", 0)? == 1)
    }

    /// Whether the original constructor creates a Bluetooth airplane-mode listener.
    pub fn observe_airplane_mode(&self) -> Result<bool, CallbackFailure> {
        Ok(self
            .0
            .global_string("airplane_mode_radios")?
            .is_none_or(|radios| radios.contains("bluetooth")))
    }

    /// Satellite mode affects Bluetooth only when its configured radios include Bluetooth.
    pub fn satellite_mode_on(&self) -> Result<bool, CallbackFailure> {
        let radios = self.0.global_string(SATELLITE_MODE_RADIOS)?;
        Ok(radios.is_some_and(|radios| radios.contains("bluetooth"))
            && self.0.global(SATELLITE_MODE_ENABLED, 0)? == 1)
    }

    /// The original APM enhancement setting, loaded from the Bluetooth package overlay.
    pub fn apm_enhancement_on(&self) -> Result<bool, CallbackFailure> {
        Ok(self.0.global("apm_enhancement_enabled", 0)? == 1)
    }

    /// Restore the manager's external enable preference during construction.
    pub fn persisted_on(&self) -> Result<bool, CallbackFailure> {
        let Some(state) = self.persisted_state(-1)? else {
            return Ok(false);
        };
        debug_record(MAIN, TAG, &format!("Bluetooth persisted state: {state}"));
        Ok(state != BLUETOOTH_OFF)
    }

    /// Whether Bluetooth was enabled before entering airplane mode.
    pub fn persisted_on_airplane(&self) -> Result<bool, CallbackFailure> {
        let Some(state) = self.persisted_state(-1)? else {
            return Ok(false);
        };
        debug_record(MAIN, TAG, &format!("Bluetooth persisted state: {state}"));
        Ok(state == BLUETOOTH_ON_AIRPLANE)
    }

    /// Distinguish the saved active Bluetooth state from its airplane-mode variant.
    pub fn persisted_on_bluetooth(&self) -> Result<bool, CallbackFailure> {
        Ok(self.persisted_state(BLUETOOTH_ON_BLUETOOTH)? == Some(BLUETOOTH_ON_BLUETOOTH))
    }

    fn persisted_state(&self, fallback: i32) -> Result<Option<i32>, CallbackFailure> {
        if bluetooth_property("bluetooth.framework.support_persisted_state", true)? {
            self.0.global(BLUETOOTH_ON, fallback).map(Some)
        } else {
            Ok(None)
        }
    }

    /// Save an on/off transition under the manager's identity and restore the caller.
    pub fn persist_bluetooth_setting(&self, value: i32) -> Result<(), CallbackFailure> {
        debug_record(MAIN, TAG, &format!("Persisting Bluetooth Setting: {value}"));
        let _identity = BinderCallingIdentity::clear();
        self.0.global_put_int(BLUETOOTH_ON, value)?;
        Ok(())
    }

    /// Apply the original persisted and radio-mode checks in their original order.
    pub fn should_bluetooth_be_on(&self) -> Result<bool, CallbackFailure> {
        if !self.persisted_on()? {
            debug_record(MAIN, TAG, "shouldBluetoothBeOn: User want BT off.");
            return Ok(false);
        }
        if self.satellite_mode_on()? {
            debug_record(
                MAIN,
                TAG,
                "shouldBluetoothBeOn: BT should be off as satellite mode is on.",
            );
            return Ok(false);
        }
        if self.airplane_mode_on()? && self.persisted_on_airplane()? {
            debug_record(MAIN, TAG, "shouldBluetoothBeOn: BT should be off as airplaneMode is on.");
            return Ok(false);
        }
        debug_record(MAIN, TAG, "shouldBluetoothBeOn: BT should be on.");
        Ok(true)
    }

    /// The public BLE scan-always decision uses the manager's live enable state.
    pub fn ble_scan_always_available(&self, enabled: bool) -> Result<bool, CallbackFailure> {
        if self.airplane_mode_on()? && !enabled {
            return Ok(false);
        }
        // The original catches Settings.SettingNotFoundException, including an invalid integer.
        Ok(self.0.global("ble_scan_always_enabled", 0)? != 0)
    }
}

fn bluetooth_property(key: &str, fallback: bool) -> Result<bool, CallbackFailure> {
    // BluetoothProperties' generated Boolean sysprop accepts the four Java spellings.
    let value = native_system_properties::get(key)
        .map_err(|error| CallbackFailure::from_boxed(Box::new(error)))?;
    Ok(match value.to_ascii_lowercase().as_str() {
        "1" | "true" => true,
        "0" | "false" => false,
        _ => fallback,
    })
}

/// The original manager's cached adapter name and address.
#[derive(Default)]
pub struct AdapterIdentity {
    /// Adapter name from Settings or the adapter's name update.
    pub name: Option<String>,
    /// Adapter address from Settings or the adapter's address update.
    pub address: Option<String>,
}

impl AdapterIdentity {
    /// Whether both retained identity fields are nonempty.
    pub fn is_set(&self) -> bool {
        self.name.as_ref().is_some_and(|name| !name.is_empty())
            && self.address.as_ref().is_some_and(|address| !address.is_empty())
    }

    /// Load the user-0 Settings values if the vendor's address-validation policy admits them.
    pub fn load(&mut self, settings: &BluetoothSettings) -> Result<(), CallbackFailure> {
        debug_record(MAIN, TAG, "Loading stored name and address");
        if bluetooth_property("bluetooth.framework.adapter_address_validation", false)?
            && settings.0.secure_for_user(BLUETOOTH_ADDR_VALID, 0, SYSTEM_USER)? == 0
        {
            debug_record(MAIN, TAG, "invalid bluetooth name and address stored");
            return Ok(());
        }
        self.name = settings.0.secure_string_for_user(BLUETOOTH_NAME, SYSTEM_USER)?;
        self.address = settings.0.secure_string_for_user(BLUETOOTH_ADDRESS, SYSTEM_USER)?;
        debug_record(
            MAIN,
            TAG,
            &format!(
                "Stored bluetooth Name={},Address={}",
                self.name.as_deref().unwrap_or("null"),
                self.address.as_deref().unwrap_or("null"),
            ),
        );
        Ok(())
    }

    /// Store the supplied identity fields in the original order, validating a complete pair.
    pub fn store(
        &mut self,
        settings: &BluetoothSettings,
        name: Option<String>,
        address: Option<String>,
    ) -> Result<(), CallbackFailure> {
        let complete = name.is_some() && address.is_some();
        if let Some(name) = name {
            settings.0.secure_put_string_for_user(BLUETOOTH_NAME, Some(&name), SYSTEM_USER)?;
            self.name = Some(name);
            let value = settings.0.secure_string_for_user(BLUETOOTH_NAME, SYSTEM_USER)?;
            debug_record(
                MAIN,
                TAG,
                &format!("Stored Bluetooth name: {}", value.as_deref().unwrap_or("null")),
            );
        }
        if let Some(address) = address {
            settings.0.secure_put_string_for_user(
                BLUETOOTH_ADDRESS,
                Some(&address),
                SYSTEM_USER,
            )?;
            self.address = Some(address);
            let value = settings.0.secure_string_for_user(BLUETOOTH_ADDRESS, SYSTEM_USER)?;
            debug_record(
                MAIN,
                TAG,
                &format!("Stored Bluetoothaddress: {}", value.as_deref().unwrap_or("null")),
            );
        }
        if complete {
            settings.0.secure_put_int_for_user(BLUETOOTH_ADDR_VALID, 1, SYSTEM_USER)?;
        }
        Ok(())
    }
}
