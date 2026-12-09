// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TelephonyManager facts reached by PermissionPolicy's API-34 phase-520 path.

#[cfg(native_framework_libcore)]
use crate::{native_framework_resources, native_telephony_properties};
use native_framework_resources::FrameworkResources;
use std::sync::Arc;
mod phone;
mod modem_activity;
pub use modem_activity::{request_modem_activity_info_direct, ModemActivityInfoException,
    ModemActivityRequestError};
pub use phone::{phone_service, carrier_service_package_for_logical_slot,
    check_carrier_privileges_for_package_any_phone,
    sim_state_for_slot, subscriber_id_for_subscription, PhoneQueryError};

mod ids { include!(concat!(env!("OUT_DIR"), "/telephony_modem_resource_ids.rs")); }

enum Capability { Voice, Sms, Data }

/// TelephonyManager.getDefault has no Context: its voice-capability query returns true,
/// so the single-SIM branch never consults Resources or the other capability getters.
pub fn default_active_modem_count() -> Result<i32, String> {
    active_modem_count(|_| Ok(true))
}

fn active_modem_count(mut capability: impl FnMut(Capability) -> Result<bool, String>)
    -> Result<i32, String> {
    match native_telephony_properties::multi_sim_config()?.unwrap_or_default().as_str() {
        "dsds" | "dsda" => Ok(2), "tsts" => Ok(3),
        // All three are Resources reads in this tree (TelephonyManager6621/6637/13847).
        // Keep Java's short circuit: later reads/errors must not occur after a true result.
        _ => Ok(i32::from(capability(Capability::Voice)? || capability(Capability::Sms)?
            || capability(Capability::Data)?)),
    }
}

/// Reached getSupportedModemCount against the caller's real Context Resources. The counting
/// operation has no mutable manager state; no SubscriptionManager/Binder lookup is required.
pub fn supported_modem_count_for_resources(mut read: impl FnMut(u32) -> Result<bool, String>)
    -> Result<i32, String> {
    // Optional.orElse evaluates getActiveModemCount even when max_active_modems is present,
    // but only after reading the optional property. Do not replace this with or_else.
    let maximum = native_telephony_properties::max_active_modems()?;
    let active = active_modem_count_for_resources(&mut read)?;
    Ok(maximum.unwrap_or(active))
}

/// Same original getActiveModemCount calculation, reading the constructor-selected Context.
pub fn active_modem_count_for_resources(mut read: impl FnMut(u32) -> Result<bool, String>)
    -> Result<i32, String> {
    active_modem_count(|kind| read(match kind {
        Capability::Voice => ids::CONFIG_VOICE_CAPABLE,
        Capability::Sms => ids::CONFIG_SMS_CAPABLE,
        Capability::Data => ids::CONFIG_MOBILE_DATA_CAPABLE,
    }))
}

/// The framework TelephonyManager client view used to size carrier callback registration.
pub struct NativeTelephonyManagerCurrentPath {
    resources: Arc<FrameworkResources>,
}

impl NativeTelephonyManagerCurrentPath {
    /// Original API-34 phone-service query; slot validation belongs to PhoneInterfaceManager.
    pub fn carrier_service_package_for_logical_slot(&self, slot: i32)
        -> Result<Option<String>, PhoneQueryError> {
        phone::carrier_service_package_for_logical_slot(slot)
    }

    /// Retains the same RRO-resolved framework resource generation already owned by Resources.
    pub fn new(resources: Arc<FrameworkResources>) -> Self {
        // DEFAULT_PREFERRED_NETWORK_MODE belongs to its actual value consumers, not to
        // modem-count queries or this resource view. Java class initialization is not a
        // Native dependency on the otherwise unrelated RIL preferred-network field.
        Self { resources }
    }

    /// API-34 `TelephonyManager.getActiveModemCount`.
    ///
    /// Multi-SIM mode is read on every call, as in the Java owner. Unknown property values use
    /// the single-SIM branch, which returns zero only when voice, SMS, and mobile data resources
    /// are all false.
    pub fn active_modem_count(&self) -> Result<i32, String> {
        active_modem_count(|kind| match kind {
            Capability::Voice => self.resources.voice_capable()
                .map_err(|error| format!("resolve config_voice_capable: {error}")),
            Capability::Sms => self.resources.sms_capable()
                .map_err(|error| format!("resolve config_sms_capable: {error}")),
            Capability::Data => self.resources.mobile_data_capable()
                .map_err(|error| format!("resolve config_mobile_data_capable: {error}")),
        })
    }
}
