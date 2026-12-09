// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BiometricSensor's registration/strength/SID fields. Authentication transitions
//! remain unselected; none is inferred from enrollment or the HAL's availability.

use binder::Strong;
use native_framework::native_biometric_interfaces::authenticator::IBiometricAuthenticator;
use std::sync::atomic::{AtomicI32, Ordering};

/// Same sensor object issued by BiometricService.registerAuthenticator.
pub(in crate::biometric_service) struct BiometricSensor {
    pub(in crate::biometric_service) id: i32,
    pub(in crate::biometric_service) modality: i32,
    pub(in crate::biometric_service) oem_strength: i32,
    pub(in crate::biometric_service) implementation: Strong<dyn IBiometricAuthenticator>,
    updated_strength: AtomicI32,
    // Original goToStateUnknown() initializer; no authentication is started here.
    sensor_state: AtomicI32,
    cookie: AtomicI32,
}

impl BiometricSensor {
    pub(in crate::biometric_service) fn new(id: i32, modality: i32, strength: i32,
        implementation: Strong<dyn IBiometricAuthenticator>) -> Self {
        Self { id, modality, oem_strength: strength, implementation,
            updated_strength: AtomicI32::new(strength), sensor_state: AtomicI32::new(0),
            cookie: AtomicI32::new(0) }
    }

    pub(in crate::biometric_service) fn current_strength(&self) -> i32 {
        self.oem_strength | self.updated_strength.load(Ordering::Relaxed)
    }

    pub(in crate::biometric_service) fn update_strength(&self, strength: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let before = self.description();
        self.updated_strength.store(strength, Ordering::Relaxed);
        let message = format!("updateStrength: Before({before}) After({})", self.description());
        crate::biometric_service::log(3, "BiometricService/Sensor", &message)
    }

    pub(in crate::biometric_service) fn description(&self) -> String {
        format!("ID({}), oemStrength: {}, updatedStrength: {}, modality {}, state: {}, cookie: {}",
            self.id, self.oem_strength, self.updated_strength.load(Ordering::Relaxed),
            self.modality, self.sensor_state.load(Ordering::Relaxed), self.cookie.load(Ordering::Relaxed))
    }
}
