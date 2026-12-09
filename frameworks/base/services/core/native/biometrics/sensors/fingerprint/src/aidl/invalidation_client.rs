// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/biometrics/sensors/InvalidationClient.java
// Copyright (C) 2021 The Android Open Source Project

//! Original FingerprintInvalidationClient concrete HAL override. Shared inherited
//! map/callback state remains in the original biometric-sensors InvalidationClient.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{session::AidlSession, user_clients::Supplier};
use crate::fingerprint_provider::utils::FingerprintUtils;
use crate::native_biometric_sensors::{base_monitor::{BaseClientState, HalClientState},
    client_monitor::{BaseClientMonitor, AuthenticationClient, EnrollmentModifier, ClientMonitorCallback},
    operation::{SchedulerClient, HalOperation, ErrorConsumer}, template_clients::AuthenticatorIds,
    invalidation::{InvalidationState, InvalidationUtils}};
use crate::native_biometric_context_provider::{BiometricContextProvider, logger::BiometricLogger};
use native_framework::{native_context_impl::NativeApplicationContext,
    native_biometric_interfaces::invalidation_callback::IInvalidationCallback,
    native_handler_runtime::CallbackFailure, native_throwable_sdk, native_binder_death};
use std::sync::Arc;

impl InvalidationUtils for FingerprintUtils {
    fn set_invalidation(&self, context: &Arc<NativeApplicationContext>, user: i32, flag: bool)
        -> Result<(), CallbackFailure> { FingerprintUtils::set_invalidation(self, context, user, flag) }
}
/// Same concrete monitor scheduled by the Provider's invalidateAuthenticatorId.
pub struct FingerprintInvalidationClient { state: InvalidationState<Arc<AidlSession>> }
impl FingerprintInvalidationClient {
    /// Original Context owner getter and Base/Hal constructor, then IDs/callback.
    #[allow(clippy::too_many_arguments)]
    pub fn new(context: Arc<NativeApplicationContext>, lazy: Supplier<Arc<AidlSession>>,
        user: i32, sensor: i32, logger: Arc<BiometricLogger>, bio: Arc<BiometricContextProvider>,
        ids: AuthenticatorIds, callback: Option<binder::Strong<dyn IInvalidationCallback>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let owner = context.op_package_name().map_err(
            native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        let base = BaseClientState::new(context, None, user, owner.to_utf16_vec().into(),
            0, sensor, logger, bio,
            "com.android.server.biometrics.sensors.fingerprint.aidl.FingerprintInvalidationClient", 15)?;
        Ok(Arc::new(Self { state: InvalidationState::new(HalClientState::new(base, lazy), ids, callback) }))
    }
    fn hal(&self) -> &HalClientState<Arc<AidlSession>> { self.state.hal() }
    /// Actual HAL onAuthenticatorIdInvalidated dispatch on this same monitor.
    pub fn on_authenticator_id_invalidated(&self, id: i64) -> Result<(), CallbackFailure> {
        self.state.on_invalidated(self, id)
    }
}
impl BaseClientMonitor for FingerprintInvalidationClient {
    fn simple_class_name(&self) -> &'static str { "FingerprintInvalidationClient" }
    fn java_string(&self) -> Vec<u16> {
        self.hal().base().java_string("com.android.server.biometrics.sensors.fingerprint.aidl.FingerprintInvalidationClient", 15)
    }
    fn authentication_client(&self) -> Option<&dyn AuthenticationClient> { None }
    fn is_enrollment_client(&self) -> bool { false }
    fn enrollment_modifier(&self) -> Option<&dyn EnrollmentModifier> { None }
    fn target_user_id(&self) -> i32 { self.hal().base().user() }
    fn sensor_id(&self) -> i32 { self.hal().base().sensor() }
}
impl HalOperation for FingerprintInvalidationClient {
    fn has_fresh_daemon(&self) -> Result<bool, CallbackFailure> { Ok(self.hal().fresh_daemon()?.is_some()) }
    fn unable_to_start(&self) -> Result<(), CallbackFailure> { Ok(()) }
}
impl SchedulerClient for FingerprintInvalidationClient {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn base_view(&self) -> &dyn BaseClientMonitor { self }
    fn cookie(&self) -> i32 { self.hal().base().cookie() }
    fn proto_enum(&self) -> i32 { 15 }
    fn is_interruptable(&self) -> bool { false }
    fn interrupts_preceding_clients(&self) -> bool { false }
    fn is_acquisition_client(&self) -> bool { false }
    fn hal_operation(&self) -> Option<&dyn HalOperation> { Some(self) }
    fn error_consumer(&self) -> Option<&dyn ErrorConsumer> { None }
    fn wait_for_cookie(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure> {
        self.hal().base().wait_for_cookie(callback); Ok(())
    }
    fn start(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure> {
        self.hal().base().start(self, callback)?;
        let outcome = (|| self.hal().fresh_daemon()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .session().invalidate_authenticator_id())();
        match outcome {
            Err(error) if native_binder_death::is_remote_callback_failure(&error) => {
                crate::native_biometric_sensors::log_remote("FingerprintInvalidationClient", "Remote exception", &error)?;
                self.hal().base().callback().on_client_finished(Some(self), false)
            }
            other => other,
        }
    }
    fn cancel_without_starting(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure> {
        self.hal().base().cancel_without_starting(self, callback)
    }
    fn cancel(&self) -> Result<(), CallbackFailure> { self.hal().base().cancel(self) }
    fn destroy(&self) -> Result<(), CallbackFailure> { self.hal().destroy() }
}
