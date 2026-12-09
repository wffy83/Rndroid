// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BiometricStrengthController's DeviceConfig read and downgrade algorithm.
//! The listener is installed by its real service onStart; this module does not supply
//! a fake DeviceConfig, namespace cache or unrelated executor.

#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::biometric_service::service::BiometricService;
use native_device_config_read::DeviceConfigInterface;
use native_framework::native_handler_runtime::CallbackFailure;
use std::collections::HashMap;

pub(in crate::biometric_service) const KEY: &str = "biometric_strengths";
const TAG: &str = "BiometricStrengthController";

pub(in crate::biometric_service) fn start_listening(service: &std::sync::Arc<BiometricService>) -> Result<(), CallbackFailure> {
    let root = std::sync::Arc::clone(service);
    let listener: std::sync::Arc<native_device_config_read::HandlerListener> = std::sync::Arc::new(move |properties| {
        if properties.properties.contains_key(KEY) { update_strengths(&root)?; }
        Ok(())
    });
    // The controller's inward listener identity is weak. DeviceConfig's original
    // static table retains this actual outward callback/service; accepted Handler
    // work retains it too. Do not make service -> listener -> service a strong ring.
    let old = service.strength_listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .replace(std::sync::Arc::downgrade(&listener));
    drop(old);
    let executor = native_framework::native_background_thread::BackgroundThread::process_shared()
        .map_err(CallbackFailure::new)?.executor();
    let registration = service.device_config.register_handler_namespace_listener("biometrics", executor, listener)
        .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
    // This is an identity reference, not an RAII subscription. Original membership
    // and already accepted callbacks remain in DeviceConfig after this call returns.
    drop(registration);
    Ok(())
}

pub(in crate::biometric_service) fn update_strengths(service: &BiometricService) -> Result<(), CallbackFailure> {
    let flags = service.device_config.get_string("biometrics", KEY)
        .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?
        .unwrap_or_else(|| "null".to_owned());
    if flags == "null" || flags.is_empty() {
        service.for_each_sensor(|sensor| {
            crate::biometric_service::log(3, TAG, &format!("updateStrengths: revert sensorId={} to oemStrength={}",
                sensor.id, sensor.oem_strength))?;
            sensor.update_strength(sensor.oem_strength)
        })
    } else {
        let Some(overrides) = id_to_strength_map(&flags) else {
            crate::biometric_service::log(6, TAG, &format!("Can't parse flag: {flags}"))?;
            return Ok(());
        };
        service.for_each_sensor(|sensor| {
            if let Some(strength) = overrides.get(&sensor.id) {
                crate::biometric_service::log(3, TAG, &format!("updateStrengths: update sensorId={} to newStrength={strength}", sensor.id))?;
                sensor.update_strength(*strength)?;
            }
            Ok(())
        })
    }
}

fn java_split(value: &str, separator: char) -> Vec<&str> {
    let mut values: Vec<_> = value.split(separator).collect();
    // String.split(regex) uses limit=0: trailing empty items are discarded. Leading
    // or interior empty items are not skipped, and integer operands are not trimmed.
    while values.last() == Some(&"") { values.pop(); }
    values
}

fn id_to_strength_map(flags: &str) -> Option<HashMap<i32, i32>> {
    let mut result = HashMap::new();
    for item in java_split(flags, ',') {
        let fields = java_split(item, ':');
        let id = native_decimal_parse::i32_from_utf16(&fields.first()?.to_utf16_vec())?;
        let strength = native_decimal_parse::i32_from_utf16(&fields.get(1)?.to_utf16_vec())?;
        // Original only consumes elems[0/1]; extra fields are ignored and the later
        // duplicate ID replaces its earlier value in the same temporary HashMap.
        result.insert(id, strength);
    }
    Some(result)
}
