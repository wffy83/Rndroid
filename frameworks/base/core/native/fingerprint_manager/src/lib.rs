// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/hardware/fingerprint/FingerprintManager.java
// Copyright (C) 2014 The Android Open Source Project

//! FingerprintManager's original selected constructor, properties and registration path.
//! State is Framework-owned; sensor/service authority stays in FingerprintService.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{BinderFeatures, Interface, Strong};
use crate::native_biometric_interfaces::{CallFailure,
    authenticators_callback::{BnFingerprintAuthenticatorsRegisteredCallback,
        IFingerprintAuthenticatorsRegisteredCallback, Sensors},
    fingerprint_service::IFingerprintService, state_listener::IBiometricStateListener,
    lockout_reset_callback::{BnBiometricServiceLockoutResetCallback, IBiometricServiceLockoutResetCallback}};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor, TypedEventDispatcher};
use crate::native_power_manager_client::PowerWakeLock;
use crate::native_remote_callback::IRemoteCallback;
use std::sync::{Arc, Mutex};

/// The same original Context fields used by this manager. ContextImpl supplies its
/// cache-safe retained view; this is not a recreated Context or another service cache.
pub trait FingerprintContext: Send + Sync {
    /// Context.getMainLooper's already attached ActivityThread H/queue.
    fn main_thread_handler(&self) -> Result<Handler, CallbackFailure>;
    /// Original current Binder caller-or-self permission check.
    fn check_calling_or_self_permission(&self, permission: &str) -> Result<i32, CallbackFailure>;
    /// Original operation package, evaluated only at the actual query point.
    fn op_package_name(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// Original Context PowerManager lookup, captured before publishing the reset callback.
    fn power_manager(&self) -> Result<Option<Arc<dyn FingerprintPowerManager>>, CallbackFailure>;
    /// Original retained Context ownership for an escaped Binder/Runnable. Cached fields keep
    /// their inward cache edge weak; this outward lease roots that SAME cache, not another one.
    fn callback_root(&self) -> Result<Arc<dyn Send + Sync>, CallbackFailure>;
}

/// View of the same Context-cached PowerManager, not a second manager or service lookup.
pub trait FingerprintPowerManager: Send + Sync {
    /// Original newWakeLock(PARTIAL_WAKE_LOCK, tag), with this manager's Context package.
    fn new_partial_wake_lock(&self, tag: &str) -> Result<Arc<PowerWakeLock>, CallbackFailure>;
}

/// Original FingerprintManager.LockoutResetCallback body, executed on MyHandler only.
pub trait LockoutResetCallback: Send + Sync {
    /// Actual registered caller's method. Null is dereferenced only at this callback point.
    fn on_lockout_reset(&self, sensor: i32) -> Result<(), CallbackFailure>;
}

struct Fields {
    context: Arc<dyn FingerprintContext>,
    service: Option<Strong<dyn IFingerprintService>>,
    // MyHandler has a distinct Handler identity on Context's existing main queue. The
    // Original lockout Runnable posts to this same MyHandler; no Binder-thread inline dispatch.
    handler: Handler,
    // The registration callback assigns the same list object, including legal wire null.
    props: Mutex<Sensors>,
}

/// One original FingerprintManager instance, not an independently cached service.
#[derive(Clone)]
pub struct FingerprintManager { fields: Arc<Fields> }

struct PropertiesCallback { fields: Arc<Fields> }
impl Interface for PropertiesCallback {}
impl IFingerprintAuthenticatorsRegisteredCallback for PropertiesCallback {
    fn on_all_authenticators_registered(&self, sensors: Sensors) -> Result<(), CallFailure> {
        *self.fields.props.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = sensors;
        Ok(())
    }
}

fn rethrow(failure: CallFailure) -> CallbackFailure {
    if failure.remote_exception {
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server(
            failure.original)
    } else { failure.original }
}

fn slog(priority: i32, message: &str) -> Result<(), CallbackFailure> {
    let tag = "FingerprintManager".to_utf16_vec();
    let message = message.to_utf16_vec();
    match priority {
        2 => crate::native_log_output::verbose_nullable(3, Some(&tag), Some(&message)),
        _ => crate::native_log_output::warning_nullable(3, Some(&tag), Some(&message)),
    }.map(|_| ())
}

struct ResetCallback {
    fields: Arc<Fields>,
    context_root: Arc<dyn Send + Sync>,
    power: Option<Arc<dyn FingerprintPowerManager>>,
    callback: Option<Arc<dyn LockoutResetCallback>>,
}
impl Interface for ResetCallback {}
impl IBiometricServiceLockoutResetCallback for ResetCallback {
    fn on_lockout_reset(&self, sensor: i32, server: Option<Strong<dyn IRemoteCallback>>)
        -> Result<(), CallFailure> {
        let result = (|| {
            let wake = self.power.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .new_partial_wake_lock("lockoutResetCallback")?;
            wake.acquire().map_err(native_binder_death::failure::status_to_callback_failure)?;
            let dispatcher = Arc::new(ResetDelivery(Arc::new(ResetEvent {
                _fields: Arc::clone(&self.fields), _context_root: Arc::clone(&self.context_root),
                callback: self.callback.clone(), wake, sensor })));
            match HandlerExecutor::new(&self.fields.handler).execute_typed(dispatcher, ()) {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Original post(false) is ignored.
                Err(HandlerError::CallbackFailed(original)) => Err(original),
                Err(error) => Err(CallbackFailure::new(error)),
            }
        })();
        // Java finally runs even when wake allocation/acquire or Handler.post throws.
        // A sendResult failure replaces that primary; success preserves it unchanged.
        server.as_ref().ok_or_else(|| CallFailure::local(native_throwable_sdk::null_pointer_failure()))?
            .send_result(None).map_err(native_binder_death::failure::status_to_callback_failure)
            .map_err(CallFailure::local)?;
        result.map_err(CallFailure::local)
    }
}
struct ResetEvent {
    _fields: Arc<Fields>,
    _context_root: Arc<dyn Send + Sync>,
    callback: Option<Arc<dyn LockoutResetCallback>>,
    wake: Arc<PowerWakeLock>,
    sensor: i32,
}
struct ResetDelivery(Arc<ResetEvent>);
impl TypedEventDispatcher<()> for ResetDelivery {
    fn dispatch(&self, event: ()) {
        if let Err(original) = self.try_dispatch(event) { std::panic::panic_any(original); }
    }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        let result = self.0.callback.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
            .and_then(|callback| callback.on_lockout_reset(self.0.sensor));
        // Original runnable finally: release always runs, and its failure supersedes the body.
        let released = self.0.wake.release().map_err(native_binder_death::failure::status_to_callback_failure);
        released.and(result)
    }
}

impl FingerprintManager {
    /// Original field assignment/null-service log -> MyHandler -> permission -> callback.
    /// A service registration may retain the callback even if its call subsequently fails;
    /// only the service's original broadcast/death/teardown releases that membership.
    pub fn new(context: Arc<dyn FingerprintContext>,
        service: Option<Strong<dyn IFingerprintService>>) -> Result<Self, CallbackFailure> {
        if service.is_none() { slog(2, "FingerprintService was null")?; }
        let handler = context.main_thread_handler()?.create_handler(false, false);
        let fields = Arc::new(Fields { context, service, handler,
            props: Mutex::new(Some(Arc::from([]))) });
        let manager = Self { fields };
        if manager.fields.context.check_calling_or_self_permission(
            "android.permission.USE_BIOMETRIC_INTERNAL")? == 0 {
            let callback = BnFingerprintAuthenticatorsRegisteredCallback::new_binder(
                PropertiesCallback { fields: manager.fields.clone() }, BinderFeatures::default());
            manager.add_authenticators_registered_callback(Some(callback))?;
        }
        Ok(manager)
    }

    /// Original mProps.isEmpty test comes before mService == null. The cached list is
    /// returned by identity; an empty list queries the service without caching that result.
    pub fn sensor_properties_internal(&self) -> Result<Sensors, CallbackFailure> {
        let props = self.fields.props.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let props_ref = props.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !props_ref.is_empty() || self.fields.service.is_none() { return Ok(props); }
        let package = self.fields.context.op_package_name()?;
        self.fields.service.as_ref().expect("same immutable non-null service")
            .get_sensor_properties_internal(Some(&package)).map_err(rethrow)
    }

    /// Original first sensor only; a null list throws, while an empty list or null first
    /// sensor returns false. No product/HAL property replaces this query.
    pub fn is_powerbutton_fps(&self) -> Result<bool, CallbackFailure> {
        let props = self.sensor_properties_internal()?;
        let props = props.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(props.first().and_then(Option::as_ref).map_or(false, |sensor| sensor.sensor_type == 4))
    }

    /// Same nullable callback and original service-null warning, with Remote-only rethrow.
    pub fn add_authenticators_registered_callback(&self,
        callback: Option<Strong<dyn IFingerprintAuthenticatorsRegisteredCallback>>)
        -> Result<(), CallbackFailure> {
        if let Some(service) = &self.fields.service {
            service.add_authenticators_registered_callback(callback).map_err(rethrow)
        } else {
            slog(5, "addProvidersAvailableCallback(): Service not connected!")
        }
    }

    /// Original captured PowerManager -> anonymous Stub -> opPackageName -> service IPC.
    /// The callback and captured manager remain alive while the service holds that Binder.
    pub fn add_lockout_reset_callback(&self, callback: Option<Arc<dyn LockoutResetCallback>>)
        -> Result<(), CallbackFailure> {
        let Some(service) = &self.fields.service else {
            return slog(5, "addLockoutResetCallback(): Service not connected!");
        };
        let power = self.fields.context.power_manager()?;
        let context_root = self.fields.context.callback_root()?;
        let callback = BnBiometricServiceLockoutResetCallback::new_binder(
            ResetCallback { fields: Arc::clone(&self.fields), context_root, power, callback },
            BinderFeatures::default());
        let package = self.fields.context.op_package_name()?;
        service.add_lockout_reset_callback(Some(callback), Some(&package)).map_err(rethrow)
    }

    /// Unlike add-callback, the original state-listener method dereferences a null service.
    pub fn register_biometric_state_listener(&self,
        listener: Option<Strong<dyn IBiometricStateListener>>) -> Result<(), CallbackFailure> {
        self.fields.service.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .register_biometric_state_listener(listener).map_err(rethrow)
    }
}
