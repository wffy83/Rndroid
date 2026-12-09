// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FingerprintServiceRegistry subclass. Background work and callback
//! membership remain in the same BiometricServiceRegistry base object.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::fingerprint_provider::authenticator::FingerprintAuthenticator;
use binder::{BinderFeatures, Strong, Weak};
use crate::native_biometric_sensors::{Properties, registry::{BiometricServiceRegistry,
    BiometricServiceSupplier, RegistryMethods}};
use native_framework::native_biometric_interfaces::{CallFailure,
    authenticator::BnBiometricAuthenticator,
    authenticators_callback::IFingerprintAuthenticatorsRegisteredCallback,
    biometric_service::IBiometricService, fingerprint_service::IFingerprintService,
    properties::FingerprintSensorProperties};
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original FingerprintServiceRegistry specialization; no second provider registry.
pub type FingerprintServiceRegistry = BiometricServiceRegistry<FingerprintSensorProperties,
    dyn IFingerprintAuthenticatorsRegisteredCallback, dyn crate::fingerprint_provider::service_provider::ServiceProvider>;

struct FingerprintRegistryMethods {
    // The SystemService lifecycle record owns its mServiceWrapper. This inward field
    // retains its original identity weakly to avoid registry -> Stub -> service ->
    // registry. Every registration runnable retains that actual outer service; every
    // issued authenticator then holds the same Stub strongly until its own release.
    // Thus no accepted operation tries to resurrect a retired service generation.
    service: Option<Weak<dyn IFingerprintService>>,
}

/// Same original super-constructor then mService assignment. The caller must retain
/// the constructor's original service-wrapper root in its SystemService lifecycle
/// record before this registry is installed or any registerAll runnable is issued.
pub fn new(service: Option<&Strong<dyn IFingerprintService>>,
    biometric_supplier: Option<BiometricServiceSupplier>) -> Arc<FingerprintServiceRegistry> {
    BiometricServiceRegistry::new(biometric_supplier, Arc::new(FingerprintRegistryMethods {
        service: service.map(Strong::downgrade),
    }))
}

fn property_strength_to_authenticator_strength(strength: i32) -> Result<i32, CallbackFailure> {
    match strength {
        0 => Ok(0x0fff),
        1 => Ok(0x00ff),
        2 => Ok(0x000f),
        _ => Err(native_framework::native_throwable_sdk::illegal_argument_message(Some(
            &format!("Unknown strength: {strength}").to_utf16_vec()))),
    }
}

impl RegistryMethods<FingerprintSensorProperties, dyn IFingerprintAuthenticatorsRegisteredCallback>
    for FingerprintRegistryMethods {
    fn register_service(&self, service: &Strong<dyn IBiometricService>,
        property: &Arc<FingerprintSensorProperties>) -> Result<(), CallbackFailure> {
        let strength = property_strength_to_authenticator_strength(property.sensor_strength)?;
        let fingerprint_service = self.service.as_ref().map(Weak::upgrade).transpose()
            .map_err(|status| native_framework::native_binder_failure_sdk::
                status_to_callback_failure(status.into()))?;
        let authenticator = BnBiometricAuthenticator::new_binder(
            FingerprintAuthenticator::new(fingerprint_service, property.sensor_id), BinderFeatures::default());
        match service.register_authenticator(property.sensor_id, 2, strength, Some(authenticator)) {
            Ok(()) => Ok(()),
            // Original catch intentionally logs no Throwable argument. It does not
            // roll back already registered sensors or block the registry's finish.
            Err(CallFailure { remote_exception: true, .. }) => {
                native_framework::native_log_output::error_nullable(3,
                    Some(&"FingerprintServiceRegistry".to_utf16_vec()),
                    Some(&format!("Remote exception when registering sensorId: {}", property.sensor_id)
                        .to_utf16_vec()))?;
                Ok(())
            },
            Err(error) => Err(error.original),
        }
    }

    fn invoke_registered_callback(&self,
        callback: &Strong<dyn IFingerprintAuthenticatorsRegisteredCallback>,
        properties: Option<Properties<FingerprintSensorProperties>>) -> Result<(), CallFailure> {
        callback.on_all_authenticators_registered(properties)
    }
}
