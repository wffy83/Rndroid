// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original per-Provider Sensor and Sensor.HalSessionCallback. Inward issuer
//! references are weak; the actual HAL Binder and admitted Handler messages hold
//! the same Sensor and enclosing Provider until dispatch/destruction returns.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{cleanup_clients::FingerprintInternalCleanupClient, hal::FingerprintHal,
    invalidation_client::FingerprintInvalidationClient,
    session::AidlSession, user_clients::{FingerprintStartUserClient, FingerprintStopUserClient,
        FingerprintGetAuthenticatorIdClient, Supplier}};
use crate::fingerprint_provider::utils::FingerprintUtils;
use binder::{SpIBinder, WpIBinder};
use crate::native_biometric_context_provider::{BiometricContextProvider, logger::BiometricLogger};
use crate::native_biometric_sensors::{base_monitor::LocalMonitorToken,
    lockout_cache::LockoutCache, lockout_reset_dispatcher::LockoutResetDispatcher,
    operation::{boundary, SchedulerClient}, scheduler::{GestureAvailability,
        UserAwareBiometricScheduler, UserSwitchCallback, StopUserOperation},
    template_clients::AuthenticatorIds};
use native_framework::{native_biometric_interfaces::{fingerprint::Fingerprint,
        properties::FingerprintSensorProperties, biometric_service::{self, IBiometricService}},
    native_context_impl::NativeApplicationContext,
    native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor, Looper},
    native_log_output as log, native_throwable_sdk};
use native_monitor_client::Monitor;
use android_hardware_keymaster::aidl::android::hardware::keymaster::HardwareAuthToken::HardwareAuthToken;
use std::{collections::HashMap, sync::{Arc, Mutex, Weak}};

/// Original FingerprintProvider calls needed by this Sensor, supplied by the
/// real enclosing Provider. The Sensor does not own a second HAL cache.
pub trait SensorProvider: Send + Sync {
    /// Original enclosing Provider and callback field owners, acquired before
    /// exposing this Sensor's Binder/message outside its inward ownership graph.
    fn enclosing_root(&self) -> Result<Arc<dyn Send + Sync>, CallbackFailure>;
    /// Original synchronized getHalInstance (lookup, link, initial scheduling).
    fn get_hal_instance(&self) -> Result<Option<Arc<FingerprintHal>>, CallbackFailure>;
    /// Original persisted unfinished-invalidation recovery scheduling.
    fn schedule_invalidation_request(&self, sensor: i32, user: i32) -> Result<(), CallbackFailure>;
}

/// Same original Sensor allocation and fields. Session updates and callback
/// dispatch execute on the Provider's original main Handler.
pub struct Sensor {
    tag: String, provider: Weak<dyn SensorProvider>, context: Arc<NativeApplicationContext>,
    token: LocalMonitorToken, handler: Handler, properties: Arc<FingerprintSensorProperties>,
    lockout: Arc<LockoutCache>, scheduler: Arc<UserAwareBiometricScheduler>,
    authenticator_ids: AuthenticatorIds, current_session: Mutex<Option<Arc<AidlSession>>>,
    reset_dispatcher: Arc<LockoutResetDispatcher>, bio_context: Arc<BiometricContextProvider>,
}
impl Sensor {
    /// Constructor field order matches Sensor.java: token, lockout, scheduler,
    /// ID map and initial session. The scheduler creates its own Handler on the
    /// same main Looper; it does not reuse the Provider Handler's identity.
    #[allow(clippy::too_many_arguments)]
    pub fn new(tag: String, provider: &Arc<dyn SensorProvider>, context: Arc<NativeApplicationContext>,
        handler: Handler, properties: Arc<FingerprintSensorProperties>,
        reset_dispatcher: Arc<LockoutResetDispatcher>, gesture: Option<Arc<dyn GestureAvailability>>,
        bio_context: Arc<BiometricContextProvider>) -> Result<Arc<Self>, CallbackFailure> {
        let token = LocalMonitorToken::new()?;
        let lockout = Arc::new(LockoutCache::default());
        let scheduler_handler = Looper::main_handler().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let biometric_service = get_biometric_service()?;
        Ok(Arc::new_cyclic(|weak| {
            let user_switch = Arc::new(SensorUserSwitch(weak.clone()));
            let scheduler = UserAwareBiometricScheduler::new(&tag, scheduler_handler, gesture,
                biometric_service, user_switch);
            Self { tag, provider: Arc::downgrade(provider), context, token, handler, properties,
                lockout, scheduler, authenticator_ids: Arc::new(Mutex::new(HashMap::new())),
                current_session: Mutex::new(None), reset_dispatcher, bio_context }
        }))
    }
    /// Same scheduler, not an independently issued client queue.
    pub fn scheduler(&self) -> &Arc<UserAwareBiometricScheduler> { &self.scheduler }
    /// Same registered immutable sensor properties.
    pub fn properties(&self) -> &Arc<FingerprintSensorProperties> { &self.properties }
    /// Same Sensor-owned authenticator-ID map used by load, remove and query.
    pub fn authenticator_ids(&self) -> &AuthenticatorIds { &self.authenticator_ids }
    /// Original session for this exact user; a different live user returns null.
    pub fn session_for_user(&self, user: i32) -> Option<Arc<AidlSession>> {
        self.session().filter(|session| session.user_id() == user)
    }
    fn session(&self) -> Option<Arc<AidlSession>> {
        self.current_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn set_session(&self, session: Option<Arc<AidlSession>>) {
        let old = std::mem::replace(&mut *self.current_session.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), session);
        drop(old);
    }
    fn roots(self: &Arc<Self>) -> Result<Arc<CallbackRoots>, CallbackFailure> {
        let provider = self.provider.upgrade().ok_or_else(|| boundary("FingerprintProvider issuer retired"))?;
        let enclosing = provider.enclosing_root()?;
        Ok(Arc::new(CallbackRoots { sensor: Arc::clone(self),
            provider, enclosing }))
    }
    /// Original lazy-session supplier. It reads the actual current field at each
    /// use; retirement is a Native lifecycle failure, never USER_NULL/session-null.
    pub fn lazy_session(self: &Arc<Self>) -> Supplier<Arc<AidlSession>> {
        let weak = Arc::downgrade(self);
        Arc::new(move || Ok(upgrade(&weak)?.session()))
    }
    /// Original Sensor.onBinderDied after Provider commits mDaemon=null. An
    /// unchecked failure stops before the following crash/reset/session commits.
    pub fn on_binder_died(&self) -> Result<(), CallbackFailure> {
        if let Some(client) = self.scheduler.current_client() {
            if let Some(consumer) = client.error_consumer() {
                let mut message = units("Sending ERROR_HW_UNAVAILABLE for client: ");
                message.extend(client.java_string());
                log::error_nullable(log::SYSTEM, Some(&units(&self.tag)), Some(&message))?;
                consumer.on_error(1, 0)?;
                native_framework::native_framework_stats_log_job_client::biometric_system_health_issue_detected(1, 1, -1);
            } else { client.cancel()?; }
        }
        self.scheduler.record_crash_state()?;
        self.scheduler.reset()?;
        self.set_session(None);
        Ok(())
    }
    fn debug(&self, message: &str) -> Result<(), CallbackFailure> {
        log::debug_nullable(log::SYSTEM, Some(&units(&self.tag)), Some(&units(message))).map(|_| ())
    }
    fn warning(&self, message: &str) -> Result<(), CallbackFailure> {
        log::warning_nullable(log::SYSTEM, Some(&units(&self.tag)), Some(&units(message))).map(|_| ())
    }
    fn error(&self, message: &str) -> Result<(), CallbackFailure> {
        log::error_nullable(log::SYSTEM, Some(&units(&self.tag)), Some(&units(message))).map(|_| ())
    }
}
struct CallbackRoots { sensor: Arc<Sensor>, provider: Arc<dyn SensorProvider>, enclosing: Arc<dyn Send + Sync> }
struct SensorUserSwitch(Weak<Sensor>);
impl UserSwitchCallback for SensorUserSwitch {
    fn current_user_id(&self) -> Result<i32, CallbackFailure> {
        Ok(upgrade(&self.0)?.session().map_or(-10000, |session| session.user_id()))
    }
    fn enclosing_root(&self) -> Result<Arc<dyn Send + Sync>, CallbackFailure> {
        Ok(upgrade(&self.0)?.roots()?)
    }
    fn stop_user_client(&self, user: i32) -> Result<Arc<dyn StopUserOperation>, CallbackFailure> {
        let sensor = upgrade(&self.0)?;
        let logger = BiometricLogger::of_unknown(&sensor.context)?;
        let weak = self.0.clone();
        FingerprintStopUserClient::new(Arc::clone(&sensor.context), sensor.lazy_session(), sensor.token.clone(),
            user, sensor.properties.sensor_id, logger, Arc::clone(&sensor.bio_context),
            Arc::new(move || { upgrade(&weak)?.set_session(None); Ok(()) }))
            .map(|client| client as Arc<dyn StopUserOperation>)
    }
    fn start_user_client(&self, user: i32) -> Result<Arc<dyn SchedulerClient>, CallbackFailure> {
        let sensor = upgrade(&self.0)?;
        let result_controller = Arc::new(HalSessionCallback { sensor: self.0.clone(), user,
            binder_monitor: Monitor::new(), binder: Mutex::new(None) });
        let weak = self.0.clone();
        let callback = Arc::clone(&result_controller);
        let started = Arc::new(move |started_user, session, version| {
            let sensor = upgrade(&weak)?;
            sensor.debug(&format!("New session created for user: {started_user} with hal version: {version}"))?;
            sensor.set_session(Some(AidlSession::new(version, session, started_user, Arc::clone(&callback))));
            if FingerprintUtils::get_instance(sensor.properties.sensor_id)
                .invalidation_in_progress(&sensor.context, started_user)? {
                sensor.warning(&format!("Scheduling unfinished invalidation request for sensor: {}, user: {started_user}",
                    sensor.properties.sensor_id))?;
                sensor.provider.upgrade().ok_or_else(|| boundary("FingerprintProvider issuer retired"))?
                    .schedule_invalidation_request(sensor.properties.sensor_id, started_user)?;
            }
            Ok(())
        });
        let provider = sensor.provider.clone();
        let lazy = Arc::new(move || provider.upgrade().ok_or_else(|| boundary("FingerprintProvider issuer retired"))?
            .get_hal_instance());
        let logger = BiometricLogger::of_unknown(&sensor.context)?;
        FingerprintStartUserClient::new(Arc::clone(&sensor.context), lazy, sensor.token.clone(), user,
            sensor.properties.sensor_id, logger, Arc::clone(&sensor.bio_context), result_controller, started)
            .map(|client| client as Arc<dyn SchedulerClient>)
    }
}

/// Original frozen callback arguments, preserved until the admitted Runnable
/// returns. Nullable arrays/HAT are not repaired at the Binder decode point.
pub enum HalEvent {
    /// onChallengeGenerated.
    ChallengeGenerated(i64),
    /// onChallengeRevoked.
    ChallengeRevoked(i64),
    /// Original signed byte plus vendorCode.
    Acquired(i8, i32),
    /// Original signed error byte plus vendorCode.
    Error(i8, i32),
    /// enrollmentId and remaining.
    EnrollmentProgress(i32, i32),
    /// Actual nullable typed token.
    AuthenticationSucceeded(i32, Option<HardwareAuthToken>),
    /// onAuthenticationFailed.
    AuthenticationFailed,
    /// Original durationMillis.
    LockoutTimed(i64),
    /// onLockoutPermanent.
    LockoutPermanent,
    /// onLockoutCleared.
    LockoutCleared,
    /// onInteractionDetected.
    InteractionDetected,
    /// Original nullable int[].
    Enumerated(Option<Vec<i32>>),
    /// Original nullable int[].
    Removed(Option<Vec<i32>>),
    /// Original SID result.
    AuthenticatorId(i64),
    /// Original invalidated SID.
    AuthenticatorIdInvalidated(i64),
    /// Original asynchronous stop completion.
    SessionClosed,
}
/// Logical original Stub. It never strongly caches its Binder or the enclosing
/// Sensor: only external Binder references/admitted Runnables own those roots.
pub struct HalSessionCallback {
    sensor: Weak<Sensor>, user: i32, binder_monitor: Monitor,
    binder: Mutex<Option<WpIBinder>>,
}
impl HalSessionCallback {
    /// Emits the same canonical Binder while live, with original vendor stability.
    pub fn binder(self: &Arc<Self>) -> Result<SpIBinder, CallbackFailure> {
        let _monitor = self.binder_monitor.enter();
        let weak = self.binder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(binder) = weak.and_then(|weak| weak.promote()) { return Ok(binder); }
        let roots = upgrade(&self.sensor)?.roots()?;
        let mut binder = super::hal_callback::new_binder(Arc::clone(self), Arc::clone(&roots.sensor),
            Arc::clone(&roots.provider), Arc::clone(&roots.enclosing));
        let old = self.binder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(binder.downgrade());
        drop(old);
        Ok(binder)
    }
    /// Original Handler.post: acquires both actual ancestors before admission,
    /// ignores only the original false/closed result, and transports callback CF.
    pub fn post(self: &Arc<Self>, event: HalEvent) -> Result<(), CallbackFailure> {
        let roots = upgrade(&self.sensor)?.roots()?;
        let executor = HandlerExecutor::new(&roots.sensor.handler);
        let callback = Arc::clone(self);
        match executor.execute_fallible(move || {
            // Both roots stay alive until all callback/monitor code has returned.
            callback.dispatch(&roots.sensor, event)
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(original)) => Err(original),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn dispatch(&self, sensor: &Sensor, event: HalEvent) -> Result<(), CallbackFailure> {
        if matches!(&event, HalEvent::SessionClosed) { return sensor.scheduler.on_user_stopped(); }
        let client = sensor.scheduler.current_client();
        let name = client.as_ref().map_or_else(|| "null".to_owned(), |client| client.simple_class_name().to_owned());
        let wrong = |message: &str| sensor.error(&format!("{message}{name}"));
        let removing = matches!(&event, HalEvent::Removed(_));
        match event {
            HalEvent::Enumerated(ids) | HalEvent::Removed(ids) => {
                let cleanup = client.as_ref().and_then(|client| client.as_any().downcast_ref::<FingerprintInternalCleanupClient>());
                let Some(cleanup) = cleanup else {
                    return wrong(if removing { "onRemoved for non-removal consumer: " }
                        else { "onEnrollmentsEnumerated for non-enumerate consumer: " });
                };
                // Original instanceof precedes enrollmentIds.length and its NPE.
                let ids = ids.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if ids.is_empty() {
                    return if removing { cleanup.on_removed(None, 0) }
                        else { cleanup.on_enumeration_result(None, 0) };
                }
                for (index, id) in ids.iter().enumerate() {
                    let fingerprint = Fingerprint::new(Some(Arc::from([])), 0, *id, i64::from(sensor.properties.sensor_id));
                    let remaining = (ids.len() - index - 1) as i32;
                    if removing { cleanup.on_removed(Some(fingerprint), remaining)?; }
                    else { cleanup.on_enumeration_result(Some(fingerprint), remaining)?; }
                }
                Ok(())
            }
            HalEvent::AuthenticatorId(id) => {
                match client.as_ref().and_then(|client| client.as_any().downcast_ref::<FingerprintGetAuthenticatorIdClient>()) {
                    Some(client) => client.on_authenticator_id_retrieved(id),
                    None => wrong("onAuthenticatorIdRetrieved for wrong consumer: "),
                }
            }
            HalEvent::Error(error, vendor) => {
                sensor.debug(&format!("onError, client: {name}, error: {error}, vendorCode: {vendor}"))?;
                let consumer = client.as_ref().and_then(|client| client.error_consumer());
                let Some(consumer) = consumer else { return wrong("onError for non-error consumer: "); };
                consumer.on_error(framework_error(error), vendor)?;
                if error == 1 { sensor.error("Got ERROR_HW_UNAVAILABLE")?; sensor.set_session(None); }
                Ok(())
            }
            HalEvent::LockoutCleared => {
                sensor.debug("onLockoutCleared outside of resetLockout by HAL")?;
                // Java evaluates getCurrentStrength before the helper commits cache.
                let strength = current_strength(sensor.properties.sensor_id)?;
                sensor.lockout.set_lockout_mode(self.user, 0)?;
                sensor.reset_dispatcher.notify_lockout_reset_callbacks(sensor.properties.sensor_id)?;
                sensor.bio_context.auth_session_coordinator().reset_lockout(self.user, strength, -1);
                Ok(())
            }
            HalEvent::ChallengeGenerated(_) => wrong("onChallengeGenerated for wrong client: "),
            HalEvent::ChallengeRevoked(_) => wrong("onChallengeRevoked for wrong client: "),
            HalEvent::Acquired(_, _) => {
                if client.as_ref().map_or(false, |client| client.is_acquisition_client()) {
                    return Err(boundary("Fingerprint acquisition callback consumer is not yet paired"));
                }
                wrong("onAcquired for non-acquisition client: ")
            }
            HalEvent::EnrollmentProgress(_, _) => wrong("onEnrollmentProgress for non-enroll client: "),
            HalEvent::AuthenticationSucceeded(_, _) | HalEvent::AuthenticationFailed => {
                if client.as_ref().and_then(|client| client.authentication_client()).is_some() {
                    return Err(boundary("Fingerprint authentication callback consumer is not yet paired"));
                }
                wrong(if matches!(&event, HalEvent::AuthenticationSucceeded(_, _)) {
                    "onAuthenticationSucceeded for non-authentication consumer: "
                } else { "onAuthenticationFailed for non-authentication consumer: " })
            }
            HalEvent::LockoutTimed(_) => wrong("onLockoutTimed for non-lockout consumer: "),
            HalEvent::LockoutPermanent => wrong("onLockoutPermanent for non-lockout consumer: "),
            HalEvent::InteractionDetected => wrong("onInteractionDetected for non-detect client: "),
            HalEvent::AuthenticatorIdInvalidated(id) => {
                match client.as_ref().and_then(|client| client.as_any().downcast_ref::<FingerprintInvalidationClient>()) {
                    Some(client) => client.on_authenticator_id_invalidated(id),
                    None => wrong("onAuthenticatorIdInvalidated for wrong consumer: "),
                }
            }
            HalEvent::SessionClosed => unreachable!("handled before current-client read"),
        }
    }
}
fn upgrade(sensor: &Weak<Sensor>) -> Result<Arc<Sensor>, CallbackFailure> {
    sensor.upgrade().ok_or_else(|| boundary("Fingerprint Sensor issuer retired"))
}
fn get_biometric_service() -> Result<Option<binder::Strong<dyn IBiometricService>>, CallbackFailure> {
    native_framework::native_framework_service_manager::get_service("biometric")
        .map_err(CallbackFailure::new)?.map(biometric_service::from_binder).transpose()
        .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)
}
fn current_strength(sensor: i32) -> Result<i32, CallbackFailure> {
    let service = get_biometric_service()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    match service.get_current_strength(sensor) {
        Ok(strength) => Ok(strength),
        Err(error) if error.remote_exception => {
            crate::native_biometric_sensors::log_remote("BiometricUtils", "RemoteException", &error.original)?;
            Ok(0) // Original Authenticators.EMPTY_SET only in the Remote catch.
        }
        Err(error) => Err(error.original),
    }
}
fn framework_error(error: i8) -> i32 {
    match error { 1..=6 => i32::from(error), 7 => 8, 8 => 18, 9 => 19, _ => 17 }
}
fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
