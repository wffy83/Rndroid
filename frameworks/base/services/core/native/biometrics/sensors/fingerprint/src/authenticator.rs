// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FingerprintAuthenticator's selected methods. The immutable sensor ID
//! and same IFingerprintService receiver are owned by this original authenticator.

use binder::Interface;
use binder::Strong;
use native_framework::native_biometric_interfaces::{CallFailure,
    authenticator::IBiometricAuthenticator, fingerprint_service::IFingerprintService};

/// Original FingerprintAuthenticator object registered with BiometricService.
pub struct FingerprintAuthenticator {
    fingerprint_service: Option<Strong<dyn IFingerprintService>>,
    sensor_id: i32,
}

impl FingerprintAuthenticator {
    /// Original constructor only assigns both fields. A null service is not rejected
    /// before the original later method dereference.
    pub fn new(fingerprint_service: Option<Strong<dyn IFingerprintService>>, sensor_id: i32) -> Self {
        Self { fingerprint_service, sensor_id }
    }
}

impl Interface for FingerprintAuthenticator {}

impl IBiometricAuthenticator for FingerprintAuthenticator {
    fn has_enrolled_templates(&self, user: i32, package: Option<&[u16]>)
        -> Result<bool, CallFailure> {
        self.fingerprint_service.as_ref().ok_or_else(|| CallFailure::local(
            native_framework::native_throwable_sdk::null_pointer_failure()))?
            .has_enrolled_fingerprints(self.sensor_id, user, package)
    }

    fn get_authenticator_id(&self, user: i32) -> Result<i64, CallFailure> {
        self.fingerprint_service.as_ref().ok_or_else(|| CallFailure::local(
            native_framework::native_throwable_sdk::null_pointer_failure()))?
            .get_authenticator_id(self.sensor_id, user)
    }
    fn invalidate_authenticator_id(&self, user: i32,
        callback: Option<Strong<dyn native_framework::native_biometric_interfaces::invalidation_callback::IInvalidationCallback>>)
        -> Result<(), CallFailure> {
        self.fingerprint_service.as_ref().ok_or_else(|| CallFailure::local(
            native_framework::native_throwable_sdk::null_pointer_failure()))?
            .invalidate_authenticator_id(self.sensor_id, user, callback)
    }
}
