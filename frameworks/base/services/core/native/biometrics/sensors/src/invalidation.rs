// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InvalidationRequesterClient and InvalidationClient inherited state.
//! Persisted flags stay in BiometricUtils; ID maps stay on the modality Sensor.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_biometric_sensors::{base_monitor::{BaseClientState, HalClientState},
    client_monitor::{BaseClientMonitor, AuthenticationClient, EnrollmentModifier, ClientMonitorCallback},
    operation::{boundary, SchedulerClient, HalOperation, ErrorConsumer}, template_clients::AuthenticatorIds};
use binder::{BinderFeatures, Interface, Strong, WpIBinder};
use crate::native_biometric_context_provider::{BiometricContextProvider, logger::BiometricLogger};
use native_framework::{native_biometric_interfaces::{CallFailure,
        invalidation_callback::{self, IInvalidationCallback, BnInvalidationCallback}},
    native_context_impl::{NativeApplicationContext, NativeContextBiometricManager},
    native_handler_runtime::CallbackFailure, native_throwable_sdk};
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, Weak};

/// Original BiometricUtils.setInvalidationInProgress abstract call.
pub trait InvalidationUtils: Send + Sync {
    /// Mutates the same per-user state and schedules its original AtomicFile writer.
    fn set_invalidation(&self, context: &Arc<NativeApplicationContext>, user: i32, flag: bool)
        -> Result<(), CallbackFailure>;
}
/// The original non-HAL monitor. Inward callback issuance is weak, avoiding
/// scheduler.current -> monitor -> Binder -> monitor/enclosing-Provider cycles.
pub struct InvalidationRequesterClient {
    base: Arc<BaseClientState>, manager: Option<NativeContextBiometricManager>,
    utils: Arc<dyn InvalidationUtils>, weak_self: Weak<Self>, enclosing: EnclosingRoot,
    binder_monitor: Monitor, binder: Mutex<Option<WpIBinder>>,
}
/// Weak inward issuer. Each actual callback emission acquires the original
/// enclosing owner graph; no private root registry or permanent pin is introduced.
pub type EnclosingRoot = Arc<dyn Fn() -> Result<Arc<dyn Send + Sync>, CallbackFailure> + Send + Sync>;
impl InvalidationRequesterClient {
    /// Original Base constructor, cached manager getter, then BiometricUtils assignment.
    pub fn new(context: Arc<NativeApplicationContext>, user: i32, sensor: i32,
        logger: Arc<BiometricLogger>, bio: Arc<BiometricContextProvider>,
        utils: Arc<dyn InvalidationUtils>, enclosing: EnclosingRoot)
        -> Result<Arc<Self>, CallbackFailure> {
        let owner = context.op_package_name().map_err(
            native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        let base = BaseClientState::new(Arc::clone(&context), None, user,
            owner.to_utf16_vec().into(), 0, sensor, logger, bio,
            "com.android.server.biometrics.sensors.InvalidationRequesterClient", 14)?;
        let manager = context.biometric_manager().map_err(
            native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        Ok(Arc::new_cyclic(|weak| Self { base, manager, utils, weak_self: weak.clone(),
            enclosing, binder_monitor: Monitor::new(), binder: Mutex::new(None) }))
    }
    fn callback(&self) -> Result<Strong<dyn IInvalidationCallback>, CallbackFailure> {
        let _monitor = self.binder_monitor.enter();
        let cached = self.binder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(binder) = cached.and_then(|binder| binder.promote()) {
            return invalidation_callback::from_binder(binder)
                .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure);
        }
        // Acquire both original roots before exposing the callback to another owner.
        let client = self.weak_self.upgrade().ok_or_else(|| boundary("Invalidation requester retired"))?;
        let root = (self.enclosing)()?;
        let callback = BnInvalidationCallback::new_binder(RequesterCallback { client, _root: root },
            BinderFeatures::default());
        let mut binder = callback.as_binder();
        let previous = self.binder.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(binder.downgrade());
        drop(previous);
        Ok(callback)
    }
    fn completed(&self) -> Result<(), CallbackFailure> {
        self.utils.set_invalidation(self.base.context(), self.base.user(), false)?;
        self.base.callback().on_client_finished(Some(self), true)
    }
}
struct RequesterCallback { client: Arc<InvalidationRequesterClient>, _root: Arc<dyn Send + Sync> }
impl Interface for RequesterCallback {}
impl IInvalidationCallback for RequesterCallback {
    fn on_completed(&self) -> Result<(), CallFailure> { self.client.completed().map_err(CallFailure::local) }
}
impl BaseClientMonitor for InvalidationRequesterClient {
    fn simple_class_name(&self) -> &'static str { "InvalidationRequesterClient" }
    fn java_string(&self) -> Vec<u16> {
        self.base.java_string("com.android.server.biometrics.sensors.InvalidationRequesterClient", 14)
    }
    fn authentication_client(&self) -> Option<&dyn AuthenticationClient> { None }
    fn is_enrollment_client(&self) -> bool { false }
    fn enrollment_modifier(&self) -> Option<&dyn EnrollmentModifier> { None }
    fn target_user_id(&self) -> i32 { self.base.user() }
    fn sensor_id(&self) -> i32 { self.base.sensor() }
}
impl SchedulerClient for InvalidationRequesterClient {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn base_view(&self) -> &dyn BaseClientMonitor { self }
    fn cookie(&self) -> i32 { self.base.cookie() }
    fn proto_enum(&self) -> i32 { 14 }
    fn is_interruptable(&self) -> bool { false }
    fn interrupts_preceding_clients(&self) -> bool { false }
    fn is_acquisition_client(&self) -> bool { false }
    fn hal_operation(&self) -> Option<&dyn HalOperation> { None }
    fn error_consumer(&self) -> Option<&dyn ErrorConsumer> { None }
    fn wait_for_cookie(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure> {
        self.base.wait_for_cookie(callback); Ok(())
    }
    fn start(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure> {
        self.base.start(self, callback)?;
        self.utils.set_invalidation(self.base.context(), self.base.user(), true)?;
        // Original manager-null dereference occurs after the persisted flag commit.
        let manager = self.manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        manager.invalidate_authenticator_ids(self.base.user(), self.base.sensor(), Some(self.callback()?))
    }
    fn cancel_without_starting(&self, callback: Arc<dyn ClientMonitorCallback>) -> Result<(), CallbackFailure> {
        self.base.cancel_without_starting(self, callback)
    }
    fn cancel(&self) -> Result<(), CallbackFailure> { self.base.cancel(self) }
    fn destroy(&self) -> Result<(), CallbackFailure> { self.base.destroy() }
}

/// The original inherited fields of one concrete InvalidationClient<T>.
pub struct InvalidationState<T: Send + Sync + 'static> {
    hal: HalClientState<T>, ids: AuthenticatorIds,
    callback: Option<Strong<dyn IInvalidationCallback>>,
}
impl<T: Send + Sync + 'static> InvalidationState<T> {
    /// Original field assignments after the concrete HalClient constructor prefix.
    pub fn new(hal: HalClientState<T>, ids: AuthenticatorIds,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Self { Self { hal, ids, callback } }
    /// Same inherited state and real lazy daemon supplier.
    pub fn hal(&self) -> &HalClientState<T> { &self.hal }
    /// ID commit precedes callback/null dereference. Only RemoteException is caught;
    /// callback unchecked failure escapes without falsely completing this monitor.
    pub fn on_invalidated(&self, monitor: &dyn BaseClientMonitor, id: i64) -> Result<(), CallbackFailure> {
        self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(self.hal.base().user(), id);
        let callback = self.callback.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Err(error) = callback.on_completed() {
            if !error.remote_exception { return Err(error.original); }
            crate::native_biometric_sensors::log_remote("InvalidationClient", "Remote exception", &error.original)?;
        }
        self.hal.base().callback().on_client_finished(Some(monitor), true)
    }
}
