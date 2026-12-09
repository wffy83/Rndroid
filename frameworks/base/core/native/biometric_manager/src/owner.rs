// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/hardware/biometrics/BiometricManager.java
// Copyright (C) 2018 The Android Open Source Project

//! Original Context-cached BiometricManager and its constructor-selected IAuthService.
use crate::native_biometric_interfaces::{
    auth_service, invalidation_callback::IInvalidationCallback, CallFailure,
};
use crate::native_context_impl::ManagerOuterContext;
use binder::{SpIBinder, Strong};
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16 as _;
use std::sync::Arc;

pub(crate) struct BiometricManager {
    _context: Arc<ManagerOuterContext>,
    service: Option<SpIBinder>,
}

impl BiometricManager {
    pub(crate) fn new(context: Arc<ManagerOuterContext>, service: Option<SpIBinder>) -> Arc<Self> {
        Arc::new(Self { _context: context, service })
    }

    /// The recovery method uses the same IAuthService and treats a null service as a no-op.
    pub(crate) fn invalidate_authenticator_ids(
        &self,
        user: i32,
        sensor: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>,
    ) -> Result<(), CallbackFailure> {
        if let Some(service) = &self.service {
            auth_service::from_binder(service.clone())
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?
                .invalidate_authenticator_ids(user, sensor, callback)
                .map_err(public_failure)?;
        }
        Ok(())
    }

    /// A missing service logs and returns an empty array. A null remote result remains null.
    pub(crate) fn get_authenticator_ids(&self, user: i32) -> Result<Option<Vec<i64>>, CallbackFailure> {
        if let Some(service) = &self.service {
            return auth_service::from_binder(service.clone())
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?
                .get_authenticator_ids(user)
                .map_err(public_failure);
        }
        crate::native_log_output::warning_nullable(
            crate::native_log_output::SYSTEM,
            Some(&"BiometricManager".to_utf16_vec()),
            Some(&"getAuthenticatorIds(): Service not connected".to_utf16_vec()),
        )?;
        Ok(Some(Vec::new()))
    }
}

fn public_failure(error: CallFailure) -> CallbackFailure {
    if error.remote_exception {
        native_binder_failure_sdk::rethrow_callback_failure_from_system_server(error.original)
    } else {
        error.original
    }
}
