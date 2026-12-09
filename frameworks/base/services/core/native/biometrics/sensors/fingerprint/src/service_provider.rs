// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original fingerprint.ServiceProvider's selected subtype methods. Registry
//! and BiometricStateCallback preserve their original T generic, not a modality
//! test/downcast, second provider map or callback stored in the base interface.

use binder::Strong;
use crate::native_biometric_sensors::BiometricServiceProvider;
use native_framework::{native_biometric_interfaces::{properties::FingerprintSensorProperties,
    invalidation_callback::IInvalidationCallback}, native_handler_runtime::CallbackFailure};

/// Same original FingerprintService virtual provider contract.
pub trait ServiceProvider: BiometricServiceProvider<FingerprintSensorProperties> {
    /// Original scheduling into this provider's same sensor/Handler/scheduler.
    fn schedule_invalidate_authenticator_id(&self, sensor: i32, user: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallbackFailure>;
}

impl ServiceProvider for crate::fingerprint_provider::aidl::provider::FingerprintProvider {
    fn schedule_invalidate_authenticator_id(&self, sensor: i32, user: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallbackFailure> {
        self.schedule_invalidate_authenticator_id(sensor, user, callback)
    }
}
