// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Fingerprint StartUser/StopUser/GetAuthenticatorId monitors. Their
//! class views, callbacks, nullable HAL dereferences and Remote-only catches remain
//! on the same concrete monitor and original Handler, not a parallel lifecycle.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{hal::{FingerprintHal, FingerprintSession}, session::AidlSession,
    sensor::HalSessionCallback};
use crate::native_biometric_context_provider::{BiometricContextProvider, logger::BiometricLogger};
use crate::native_biometric_sensors::{base_monitor::{BaseClientState, HalClientState, LocalMonitorToken},
    client_monitor::{BaseClientMonitor, ClientMonitorCallback, AuthenticationClient, EnrollmentModifier},
    operation::{SchedulerClient, HalOperation, ErrorConsumer}, scheduler::StopUserOperation};
use native_framework::{native_context_impl::NativeApplicationContext,
    native_handler_runtime::CallbackFailure, native_binder_death,
    native_log_output as log, native_throwable_sdk};
use std::{collections::HashMap, sync::{Arc, Mutex}};

pub(super) type Supplier<T> = Arc<dyn Fn() -> Result<Option<T>, CallbackFailure> + Send + Sync>;
/// Same per-Sensor map filled by actual ID callbacks, never used as a replacement HAL.
pub type AuthenticatorIds = Arc<Mutex<HashMap<i32, i64>>>;
/// Original UserStartedCallback; Sensor commits AidlSession before client completion.
pub type UserStarted = Arc<dyn Fn(i32, Arc<FingerprintSession>, i32)
    -> Result<(), CallbackFailure> + Send + Sync>;
/// Original UserStoppedCallback clears that Sensor's current session first.
pub type UserStopped = Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>;

// All three actual classes inherit these exact BaseClientMonitor defaults. This
// mechanical inheritance projection does not infer a class from a diagnostic.
macro_rules! inherited_monitor {
    ($class:ty, $simple:literal, $full:literal, $proto:literal) => {
        impl BaseClientMonitor for $class {
            fn simple_class_name(&self) -> &'static str { $simple }
            fn java_string(&self) -> Vec<u16> { self.hal.base().java_string($full, $proto) }
            fn authentication_client(&self) -> Option<&dyn AuthenticationClient> { None }
            fn is_enrollment_client(&self) -> bool { false }
            fn enrollment_modifier(&self) -> Option<&dyn EnrollmentModifier> { None }
            fn target_user_id(&self) -> i32 { self.hal.base().user() }
            fn sensor_id(&self) -> i32 { self.hal.base().sensor() }
        }
        impl HalOperation for $class {
            fn has_fresh_daemon(&self) -> Result<bool, CallbackFailure> {
                Ok(self.hal.fresh_daemon()?.is_some())
            }
            fn unable_to_start(&self) -> Result<(), CallbackFailure> { Ok(()) }
        }
        impl SchedulerClient for $class {
            fn as_any(&self) -> &dyn std::any::Any { self }
            fn base_view(&self) -> &dyn BaseClientMonitor { self }
            fn cookie(&self) -> i32 { self.hal.base().cookie() }
            fn proto_enum(&self) -> i32 { $proto }
            fn is_interruptable(&self) -> bool { false }
            fn interrupts_preceding_clients(&self) -> bool { false }
            fn is_acquisition_client(&self) -> bool { false }
            fn hal_operation(&self) -> Option<&dyn HalOperation> { Some(self) }
            fn error_consumer(&self) -> Option<&dyn ErrorConsumer> { None }
            fn wait_for_cookie(&self, callback: Arc<dyn ClientMonitorCallback>)
                -> Result<(), CallbackFailure> {
                self.hal.base().wait_for_cookie(callback); Ok(())
            }
            fn start(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure> {
                self.start_client(callback)
            }
            fn cancel_without_starting(&self, callback: Arc<dyn ClientMonitorCallback>)
                -> Result<(), CallbackFailure> { self.hal.base().cancel_without_starting(self, callback) }
            fn cancel(&self) -> Result<(), CallbackFailure> { self.hal.base().cancel(self) }
            fn destroy(&self) -> Result<(), CallbackFailure> { self.hal.destroy() }
        }
    };
}

/// Actual StartUser allocation with the real Sensor token and callback Stub.
pub struct FingerprintStartUserClient {
    hal: HalClientState<Arc<FingerprintHal>>,
    session_callback: Arc<HalSessionCallback>,
    user_started: UserStarted,
}
impl FingerprintStartUserClient {
    /// Evaluates Context.getOpPackageName before the original Base constructor.
    #[allow(clippy::too_many_arguments)]
    pub fn new(context: Arc<NativeApplicationContext>, lazy: Supplier<Arc<FingerprintHal>>,
        token: LocalMonitorToken, user: i32, sensor: i32, logger: Arc<BiometricLogger>,
        biometric_context: Arc<BiometricContextProvider>, session_callback: Arc<HalSessionCallback>,
        user_started: UserStarted) -> Result<Arc<Self>, CallbackFailure> {
        let owner = context.op_package_name().map_err(
            native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        let base = BaseClientState::new(context, Some(token), user, units(&owner).into(),
            0, sensor, logger, biometric_context,
            "com.android.server.biometrics.sensors.fingerprint.aidl.FingerprintStartUserClient", 17)?;
        Ok(Arc::new(Self { hal: HalClientState::new(base, lazy), session_callback, user_started }))
    }
    fn start_client(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure> {
        self.hal.base().start(self, callback)?;
        let outcome = (|| {
            let hal = self.hal.fresh_daemon()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let version = hal.interface_version()?;
            // Logical callback fields do not retain the Binder's outward Sensor
            // root. Acquire that same callback's endpoint only for actual emission;
            // the request/HAL owns the accepted root, never this inward field.
            let callback_binder = self.session_callback.binder()?;
            let session = hal.create_session(self.sensor_id(), self.target_user_id(), &callback_binder)?;
            // Original nullable newSession fails at asBinder, not inside the AIDL reader.
            let session = session.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            native_framework::native_framework_binder_client::allow_blocking(session.binder());
            (self.user_started)(self.target_user_id(), session, version)?;
            self.hal.base().callback().on_client_finished(Some(self), true)
        })();
        match outcome {
            Err(error) if native_binder_death::is_remote_callback_failure(&error) => {
                remote_log("FingerprintStartUserClient", "Remote exception", &error)?;
                self.hal.base().callback().on_client_finished(Some(self), false)
            }
            other => other,
        }
    }
}
inherited_monitor!(FingerprintStartUserClient, "FingerprintStartUserClient",
    "com.android.server.biometrics.sensors.fingerprint.aidl.FingerprintStartUserClient", 17);

/// Actual StopUser monitor. close acceptance does not report user-stopped.
pub struct FingerprintStopUserClient {
    hal: HalClientState<Arc<AidlSession>>,
    user_stopped: UserStopped,
}
impl FingerprintStopUserClient {
    /// Same original local token and Context owner getter as StartUser.
    #[allow(clippy::too_many_arguments)]
    pub fn new(context: Arc<NativeApplicationContext>, lazy: Supplier<Arc<AidlSession>>,
        token: LocalMonitorToken, user: i32, sensor: i32, logger: Arc<BiometricLogger>,
        biometric_context: Arc<BiometricContextProvider>, user_stopped: UserStopped)
        -> Result<Arc<Self>, CallbackFailure> {
        let owner = context.op_package_name().map_err(
            native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        let base = BaseClientState::new(context, Some(token), user, units(&owner).into(),
            0, sensor, logger, biometric_context,
            "com.android.server.biometrics.sensors.fingerprint.aidl.FingerprintStopUserClient", 16)?;
        Ok(Arc::new(Self { hal: HalClientState::new(base, lazy), user_stopped }))
    }
    fn start_client(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure> {
        self.hal.base().start(self, callback)?;
        let outcome = (|| {
            self.hal.fresh_daemon()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .session().close()
        })();
        match outcome {
            Err(error) if native_binder_death::is_remote_callback_failure(&error) => {
                remote_log("FingerprintStopUserClient", "Remote exception", &error)?;
                self.hal.base().callback().on_client_finished(Some(self), false)
            }
            other => other,
        }
    }
}
inherited_monitor!(FingerprintStopUserClient, "FingerprintStopUserClient",
    "com.android.server.biometrics.sensors.fingerprint.aidl.FingerprintStopUserClient", 16);
impl StopUserOperation for FingerprintStopUserClient {
    fn scheduler_client(self: Arc<Self>) -> Arc<dyn SchedulerClient> { self }
    fn on_user_stopped(&self) -> Result<(), CallbackFailure> {
        (self.user_stopped)()?;
        self.hal.base().callback().on_client_finished(Some(self), true)
    }
}

/// Actual initial-ID monitor, with the original null token/listener.
pub struct FingerprintGetAuthenticatorIdClient {
    hal: HalClientState<Arc<AidlSession>>,
    authenticator_ids: AuthenticatorIds,
}
impl FingerprintGetAuthenticatorIdClient {
    /// Provider supplies the original owner String and Sensor's same map.
    #[allow(clippy::too_many_arguments)]
    pub fn new(context: Arc<NativeApplicationContext>, lazy: Supplier<Arc<AidlSession>>,
        user: i32, owner: Arc<[u16]>, sensor: i32, logger: Arc<BiometricLogger>,
        biometric_context: Arc<BiometricContextProvider>, authenticator_ids: AuthenticatorIds)
        -> Result<Arc<Self>, CallbackFailure> {
        let base = BaseClientState::new(context, None, user, owner, 0, sensor, logger,
            biometric_context,
            "com.android.server.biometrics.sensors.fingerprint.aidl.FingerprintGetAuthenticatorIdClient", 5)?;
        Ok(Arc::new(Self { hal: HalClientState::new(base, lazy), authenticator_ids }))
    }
    fn start_client(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure> {
        self.hal.base().start(self, callback)?;
        let outcome = (|| {
            self.hal.fresh_daemon()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .session().get_authenticator_id()
        })();
        match outcome {
            Err(error) if native_binder_death::is_remote_callback_failure(&error) =>
                // Original catches/logs but deliberately does NOT finish(false).
                remote_log("FingerprintGetAuthenticatorIdClient", "Remote exception", &error),
            other => other,
        }
    }
    /// Invoked by the real queued HAL callback; map commit precedes finish.
    pub fn on_authenticator_id_retrieved(&self, id: i64) -> Result<(), CallbackFailure> {
        self.authenticator_ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(self.target_user_id(), id);
        self.hal.base().callback().on_client_finished(Some(self), true)
    }
}
inherited_monitor!(FingerprintGetAuthenticatorIdClient, "FingerprintGetAuthenticatorIdClient",
    "com.android.server.biometrics.sensors.fingerprint.aidl.FingerprintGetAuthenticatorIdClient", 5);

fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
fn remote_log(tag: &str, message: &str, cause: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::borrowed_readout(cause).ok_or_else(|| cause.clone())?;
    unsafe { log::write_exception_utf16(log::SYSTEM, 6, &units(tag), &units(message), readout)
        .map(|_| ()).map_err(log::LogPrintFailure::into_callback_failure) }
}
