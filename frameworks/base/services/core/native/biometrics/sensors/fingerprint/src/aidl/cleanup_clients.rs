// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original concrete Fingerprint internal cleanup/enum/removal monitors. The
//! inherited template state stays in biometric sensors; only actual HAL calls
//! and FingerprintUtils subclass overrides live in the fingerprint package.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{session::AidlSession, user_clients::AuthenticatorIds};
use crate::fingerprint_provider::utils::FingerprintUtils;
use crate::native_biometric_context_provider::{BiometricContextProvider, logger::BiometricLogger};
use crate::native_biometric_sensors::{base_monitor::{BaseClientState, HalClientState},
    client_monitor::{BaseClientMonitor, AuthenticationClient, EnrollmentModifier, ClientMonitorCallback},
    operation::{SchedulerClient, HalOperation, ErrorConsumer},
    template_clients::{BiometricUtils, InternalEnumerateState, RemovalState,
        InternalEnumeration, InternalRemoval, InternalCleanupState, CleanupMonitor, CleanupCompletion}};
use native_framework::{native_context_impl::NativeApplicationContext,
    native_biometric_interfaces::fingerprint::Fingerprint, native_handler_runtime::CallbackFailure,
    native_binder_death, native_log_output as log, native_throwable_sdk};
use std::sync::{Arc, Weak};
type LazySession = Arc<dyn Fn() -> Result<Option<Arc<AidlSession>>, CallbackFailure> + Send + Sync>;

impl BiometricUtils<Fingerprint> for FingerprintUtils {
    fn biometrics(&self, context: &Arc<NativeApplicationContext>, user: i32)
        -> Result<Vec<Arc<Fingerprint>>, CallbackFailure> { FingerprintUtils::biometrics(self, context, user) }
    fn remove(&self, context: &Arc<NativeApplicationContext>, user: i32, id: i32)
        -> Result<(), CallbackFailure> { FingerprintUtils::remove(self, context, user, id) }
}

macro_rules! monitor_prefix {
    ($class:ty, $simple:literal, $full:literal, $proto:literal) => {
        impl BaseClientMonitor for $class {
            fn simple_class_name(&self) -> &'static str { $simple }
            fn java_string(&self) -> Vec<u16> { self.hal().base().java_string($full, $proto) }
            fn authentication_client(&self) -> Option<&dyn AuthenticationClient> { None }
            fn is_enrollment_client(&self) -> bool { false }
            fn enrollment_modifier(&self) -> Option<&dyn EnrollmentModifier> { self.enrollment_view() }
            fn target_user_id(&self) -> i32 { self.hal().base().user() }
            fn sensor_id(&self) -> i32 { self.hal().base().sensor() }
        }
    };
}

struct FingerprintInternalEnumerateClient {
    state: InternalEnumerateState<Fingerprint, Arc<AidlSession>>,
}
impl FingerprintInternalEnumerateClient {
    #[allow(clippy::too_many_arguments)]
    fn new(context: Arc<NativeApplicationContext>, lazy: LazySession, user: i32,
        owner: Arc<[u16]>, enrolled: Vec<Arc<Fingerprint>>, utils: Arc<FingerprintUtils>, sensor: i32,
        logger: Arc<BiometricLogger>, bio: Arc<BiometricContextProvider>) -> Result<Arc<Self>, CallbackFailure> {
        // Cleanup's getToken is truly null; no substitute token is issued here.
        let base = BaseClientState::new(context, None, user, owner, 0, sensor, logger, bio,
            "com.android.server.biometrics.sensors.fingerprint.aidl.FingerprintInternalEnumerateClient", 6)?;
        Ok(Arc::new(Self { state: InternalEnumerateState::new(HalClientState::new(base, lazy), enrolled, utils) }))
    }
    fn hal(&self) -> &HalClientState<Arc<AidlSession>> { self.state.hal() }
    fn enrollment_view(&self) -> Option<&dyn EnrollmentModifier> { None }
}
monitor_prefix!(FingerprintInternalEnumerateClient, "FingerprintInternalEnumerateClient",
    "com.android.server.biometrics.sensors.fingerprint.aidl.FingerprintInternalEnumerateClient", 6);
impl InternalEnumeration<Fingerprint> for FingerprintInternalEnumerateClient {
    fn base_view(&self) -> &dyn BaseClientMonitor { self }
    fn start(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure> {
        self.hal().base().start(self, callback)?;
        let result = (|| self.hal().fresh_daemon()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .session().enumerate_enrollments())();
        match result {
            Err(error) if native_binder_death::is_remote_callback_failure(&error) => {
                remote_log("FingerprintInternalEnumerateClient", "Remote exception when requesting enumerate", &error)?;
                self.hal().base().callback().on_client_finished(Some(self), false)
            }
            other => other,
        }
    }
    fn on_enumeration_result(&self, identifier: Option<Arc<Fingerprint>>, remaining: i32) -> Result<(), CallbackFailure> {
        self.state.on_enumeration_result(self, identifier, remaining)
    }
    fn unknown(&self) -> Vec<Arc<Fingerprint>> { self.state.unknown() }
}

struct FingerprintRemovalClient {
    state: RemovalState<Fingerprint, Arc<AidlSession>>, biometric_ids: Vec<i32>,
}
impl FingerprintRemovalClient {
    #[allow(clippy::too_many_arguments)]
    fn new(context: Arc<NativeApplicationContext>, lazy: LazySession, id: i32, user: i32,
        owner: Arc<[u16]>, utils: Arc<FingerprintUtils>, sensor: i32, logger: Arc<BiometricLogger>,
        bio: Arc<BiometricContextProvider>, ids: AuthenticatorIds) -> Result<Arc<Self>, CallbackFailure> {
        let base = BaseClientState::new(context, None, user, owner, 0, sensor, logger, bio,
            "com.android.server.biometrics.sensors.fingerprint.aidl.FingerprintRemovalClient", 4)?;
        let state = RemovalState::new(HalClientState::new(base, lazy), utils, ids)?;
        // FingerprintInternalCleanup constructs its original one-element array.
        Ok(Arc::new(Self { state, biometric_ids: vec![id] }))
    }
    fn hal(&self) -> &HalClientState<Arc<AidlSession>> { self.state.hal() }
    fn enrollment_view(&self) -> Option<&dyn EnrollmentModifier> { Some(self) }
}
monitor_prefix!(FingerprintRemovalClient, "FingerprintRemovalClient",
    "com.android.server.biometrics.sensors.fingerprint.aidl.FingerprintRemovalClient", 4);
impl EnrollmentModifier for FingerprintRemovalClient {
    fn has_enrollment_state_changed(&self) -> Result<bool, CallbackFailure> { self.state.has_enrollment_state_changed() }
    fn has_enrollments(&self) -> Result<bool, CallbackFailure> { self.state.has_enrollments() }
}
impl InternalRemoval<Fingerprint> for FingerprintRemovalClient {
    fn base_view(&self) -> &dyn BaseClientMonitor { self }
    fn start(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure> {
        self.hal().base().start(self, callback)?;
        let result = (|| self.hal().fresh_daemon()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .session().remove_enrollments(Some(&self.biometric_ids)))();
        match result {
            Err(error) if native_binder_death::is_remote_callback_failure(&error) => {
                remote_log("FingerprintRemovalClient", "Remote exception when requesting remove", &error)?;
                self.hal().base().callback().on_client_finished(Some(self), false)
            }
            other => other,
        }
    }
    fn on_removed(&self, identifier: Option<Arc<Fingerprint>>, remaining: i32) -> Result<(), CallbackFailure> {
        self.state.on_removed(self, identifier, remaining)
    }
}

/// Actual queued parent monitor. Its currentTask is not itself scheduled a second
/// time, and its inner callbacks never own a strong parent cycle.
pub struct FingerprintInternalCleanupClient {
    hal: HalClientState<Arc<AidlSession>>, state: InternalCleanupState<Fingerprint>,
    utils: Arc<FingerprintUtils>, ids: AuthenticatorIds, weak_self: Weak<Self>,
}
impl FingerprintInternalCleanupClient {
    /// Original constructor including its enrollment snapshot after HalClient.
    #[allow(clippy::too_many_arguments)]
    pub fn new(context: Arc<NativeApplicationContext>, lazy: LazySession, user: i32,
        owner: Arc<[u16]>, sensor: i32, logger: Arc<BiometricLogger>, bio: Arc<BiometricContextProvider>,
        utils: Arc<FingerprintUtils>, ids: AuthenticatorIds) -> Result<Arc<Self>, CallbackFailure> {
        let base = BaseClientState::new(Arc::clone(&context), None, user, owner, 0, sensor, Arc::clone(&logger), bio,
            "com.android.server.biometrics.sensors.fingerprint.aidl.FingerprintInternalCleanupClient", 7)?;
        let hal = HalClientState::new(base, lazy);
        let state = InternalCleanupState::new(utils.clone(), context, user, logger)?;
        Ok(Arc::new_cyclic(|weak| Self { hal, state, utils, ids, weak_self: weak.clone() }))
    }
    fn hal(&self) -> &HalClientState<Arc<AidlSession>> { &self.hal }
    fn enrollment_view(&self) -> Option<&dyn EnrollmentModifier> { Some(self) }
    /// Original forwarding target when this parent is the scheduler's current client.
    pub fn on_enumeration_result(&self, identifier: Option<Arc<Fingerprint>>, remaining: i32) -> Result<(), CallbackFailure> {
        self.state.on_enumeration_result(identifier, remaining)
    }
    /// Original RemovalConsumer on this same cleanup parent.
    pub fn on_removed(&self, identifier: Option<Arc<Fingerprint>>, remaining: i32) -> Result<(), CallbackFailure> {
        self.state.on_removed(identifier, remaining)
    }
    /// Original explicit test/debug policy; normal startup does not call it.
    pub fn set_favor_hal_enrollments(&self) { self.state.set_favor_hal_enrollments(); }
}
monitor_prefix!(FingerprintInternalCleanupClient, "FingerprintInternalCleanupClient",
    "com.android.server.biometrics.sensors.fingerprint.aidl.FingerprintInternalCleanupClient", 7);
impl EnrollmentModifier for FingerprintInternalCleanupClient {
    fn has_enrollment_state_changed(&self) -> Result<bool, CallbackFailure> { self.state.has_enrollment_state_changed() }
    fn has_enrollments(&self) -> Result<bool, CallbackFailure> { self.state.has_enrollments() }
}
impl CleanupCompletion for FingerprintInternalCleanupClient {
    fn lifecycle_callback(&self) -> Arc<dyn ClientMonitorCallback> { self.hal.base().callback() }
}
impl CleanupMonitor<Fingerprint> for FingerprintInternalCleanupClient {
    fn state(&self) -> &InternalCleanupState<Fingerprint> { &self.state }
    fn base_view(&self) -> &dyn BaseClientMonitor { self }
    fn enumerate_client(&self, enrolled: Vec<Arc<Fingerprint>>)
        -> Result<Arc<dyn InternalEnumeration<Fingerprint>>, CallbackFailure> {
        let base = self.hal.base();
        Ok(FingerprintInternalEnumerateClient::new(Arc::clone(base.context()), self.hal.lazy_daemon(),
            base.user(), Arc::clone(base.owner()), enrolled, Arc::clone(&self.utils), base.sensor(),
            base.logger().swap_action(base.context(), 3)?, Arc::clone(base.biometric_context()))?)
    }
    fn removal_client(&self, id: i32, user: i32, owner: Arc<[u16]>)
        -> Result<Arc<dyn InternalRemoval<Fingerprint>>, CallbackFailure> {
        let base = self.hal.base();
        Ok(FingerprintRemovalClient::new(Arc::clone(base.context()), self.hal.lazy_daemon(), id, user,
            owner, Arc::clone(&self.utils), base.sensor(), base.logger().swap_action(base.context(), 4)?,
            Arc::clone(base.biometric_context()), Arc::clone(&self.ids))?)
    }
    fn add_unknown(&self, _user: i32, identifier: Arc<Fingerprint>) -> Result<(), CallbackFailure> {
        // Original override deliberately uses getTargetUserId rather than its argument.
        FingerprintUtils::get_instance(self.sensor_id()).add(self.hal.base().context(), self.target_user_id(), identifier)
    }
}
impl HalOperation for FingerprintInternalCleanupClient {
    fn has_fresh_daemon(&self) -> Result<bool, CallbackFailure> { Ok(self.hal.fresh_daemon()?.is_some()) }
    fn unable_to_start(&self) -> Result<(), CallbackFailure> { Ok(()) } // original empty override
}
impl SchedulerClient for FingerprintInternalCleanupClient {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn base_view(&self) -> &dyn BaseClientMonitor { self }
    fn cookie(&self) -> i32 { self.hal.base().cookie() }
    fn proto_enum(&self) -> i32 { 7 }
    fn is_interruptable(&self) -> bool { false }
    fn interrupts_preceding_clients(&self) -> bool { false }
    fn is_acquisition_client(&self) -> bool { false }
    fn hal_operation(&self) -> Option<&dyn HalOperation> { Some(self) }
    fn error_consumer(&self) -> Option<&dyn ErrorConsumer> { None }
    fn wait_for_cookie(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure> {
        self.hal.base().wait_for_cookie(callback); Ok(())
    }
    fn start(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure> {
        self.hal.base().start(self, callback)?;
        let owner = self.weak_self.upgrade().ok_or_else(|| boundary("Fingerprint cleanup has no live enclosing monitor"))?;
        self.state.start(owner)
    }
    fn cancel_without_starting(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure> {
        self.hal.base().cancel_without_starting(self, callback)
    }
    fn cancel(&self) -> Result<(), CallbackFailure> { self.hal.base().cancel(self) }
    fn destroy(&self) -> Result<(), CallbackFailure> { self.hal.destroy() }
}
fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
fn boundary(value: &str) -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, value.to_owned())) }
fn remote_log(tag: &str, message: &str, cause: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::borrowed_readout(cause).ok_or_else(|| cause.clone())?;
    unsafe { log::write_exception_utf16(log::SYSTEM, 6, &units(tag), &units(message), readout)
        .map(|_| ()).map_err(log::LogPrintFailure::into_callback_failure) }
}
