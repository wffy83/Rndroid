// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BiometricServiceRegistry, including its background registration and
//! explicit RemoteCallbackList broadcast. Subclass effects remain in each service.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_biometric_sensors::{BiometricServiceProvider, Properties, Providers, SensorProperties};
use binder::{FromIBinder, Strong};
use native_framework::native_biometric_interfaces::{CallFailure,
    biometric_service::IBiometricService};
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError,
    HandlerExecutor, LooperError};
use native_framework::native_remote_callback_list::RemoteCallbackList;
use native_monitor_client::Monitor;
use crate::native_service_thread::ServiceThread;
use std::marker::PhantomData;
use std::sync::{Arc, RwLock};

const TAG: &str = "BiometricServiceRegistry";

/// Original supplier invoked on the registration ServiceThread, not on the caller.
pub type ProviderSupplier<T> = Arc<dyn Fn() -> Result<Option<Providers<T>>, CallbackFailure>
    + Send + Sync>;
/// Same nullable service supplied by the original BiometricService lookup.
pub type BiometricServiceSupplier = Arc<dyn Fn()
    -> Result<Option<Strong<dyn IBiometricService>>, CallbackFailure> + Send + Sync>;

/// The original abstract registerService/invokeRegisteredCallback subclass methods.
/// This is not another service table or a compatibility callback framework.
pub trait RegistryMethods<P: SensorProperties, C: FromIBinder + ?Sized>: Send + Sync {
    /// Original per-property registration; the subclass owns strength conversion.
    fn register_service(&self, service: &Strong<dyn IBiometricService>, property: &Arc<P>)
        -> Result<(), CallbackFailure>;
    /// Original subclass's nullable-list Binder callback.
    fn invoke_registered_callback(&self, callback: &Strong<C>, properties: Option<Properties<P>>)
        -> Result<(), CallFailure>;
}

/// One original registry object. Its two independently published volatile lists retain
/// their original write order; callbacks use the same original registry monitor.
pub struct BiometricServiceRegistry<P: SensorProperties, C: FromIBinder + ?Sized,
    T: BiometricServiceProvider<P> + ?Sized> {
    monitor: Monitor,
    providers: RwLock<Option<Providers<T>>>,
    all_properties: RwLock<Option<Properties<P>>>,
    biometric_supplier: Option<BiometricServiceSupplier>,
    callbacks: Arc<RemoteCallbackList>,
    methods: Arc<dyn RegistryMethods<P, C>>,
    callback_type: PhantomData<fn(&C)>,
}

impl<P: SensorProperties, C: FromIBinder + ?Sized + 'static,
    T: BiometricServiceProvider<P> + ?Sized + 'static> BiometricServiceRegistry<P, C, T> {
    /// Field initializers precede the original constructor's supplier assignment.
    pub fn new(supplier: Option<BiometricServiceSupplier>,
        methods: Arc<dyn RegistryMethods<P, C>>) -> Arc<Self> {
        let callbacks = RemoteCallbackList::new();
        Arc::new(Self { monitor: Monitor::new(), providers: RwLock::new(None),
            all_properties: RwLock::new(None), biometric_supplier: supplier,
            callbacks, methods, callback_type: PhantomData })
    }

    /// Original registerAll: one background/allow-I/O ServiceThread, post then quitSafely.
    /// The actual supplier captures its service receiver; keep it through the entire run,
    /// not merely until get(), so callbacks and foreign release cannot lose that outer root.
    pub fn register_all(self: &Arc<Self>, supplier: ProviderSupplier<T>)
        -> Result<(), CallbackFailure> {
        let thread = ServiceThread::start(TAG, 10, true)
            .map_err(native_framework::native_handler_runtime::callback_failure_from_io)?;
        let handler = thread.create_handler(false);
        let registry = Arc::clone(self);
        match HandlerExecutor::new(&handler).execute_fallible(move || {
            let result = registry.register_all_in_background(supplier.as_ref());
            drop(supplier);
            result
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => {}, // Handler.post(false) is ignored.
            Err(HandlerError::CallbackFailed(original)) => return Err(original),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        match thread.quit(true) {
            Ok(_) => Ok(()), // original quitSafely result is ignored; no join.
            Err(LooperError::CallbackFailed(original)) => Err(original),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// The original supplier/registration/finish order on the registration thread.
    pub fn register_all_in_background(&self,
        supplier: &(dyn Fn() -> Result<Option<Providers<T>>, CallbackFailure> + Send + Sync))
        -> Result<(), CallbackFailure> {
        let providers = supplier()?.unwrap_or_else(|| Vec::new().into());
        let service = self.biometric_supplier.as_ref().ok_or_else(crate::native_biometric_sensors::null_pointer)?()?
            .ok_or_else(|| crate::native_biometric_sensors::illegal_state("biometric service cannot be null"))?;
        let mut properties = Vec::new();
        for provider in providers.iter() {
            let provider = provider.as_ref().ok_or_else(crate::native_biometric_sensors::null_pointer)?;
            let sensor_properties = provider.sensor_properties().ok_or_else(crate::native_biometric_sensors::null_pointer)?;
            for property in sensor_properties.iter() {
                self.methods.register_service(&service,
                    property.as_ref().ok_or_else(crate::native_biometric_sensors::null_pointer)?)?;
            }
            properties.extend(sensor_properties.iter().cloned());
        }
        let _monitor = self.monitor.enter();
        *self.providers.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(providers);
        *self.all_properties.write().unwrap_or_else(std::sync::PoisonError::into_inner)
            = Some(properties.into());
        self.broadcast_all_authenticators_registered()
    }

    /// Original nullable callback; same Binder membership/death handling and late broadcast.
    pub fn add_all_registered_callback(&self, callback: Option<Strong<C>>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let Some(callback) = callback else {
            native_framework::native_log_output::error_nullable(3,
                Some(&TAG.to_utf16_vec()),
                Some(&"addAllRegisteredCallback, callback is null".to_utf16_vec()))?;
            return Ok(());
        };
        let registered = self.callbacks.register(callback.as_binder())
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        let all_registered = self.providers.read()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
        if registered && all_registered {
            self.broadcast_all_authenticators_registered()?;
        } else if !registered {
            native_framework::native_log_output::error_nullable(3,
                Some(&TAG.to_utf16_vec()),
                Some(&"addAllRegisteredCallback failed to register callback".to_utf16_vec()))?;
        }
        Ok(())
    }

    fn broadcast_all_authenticators_registered(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let snapshot = self.callbacks.begin_broadcast_explicit_typed()
            .map_err(crate::native_biometric_sensors::broadcast_failure)?;
        for binder in snapshot.callbacks() {
            // Same Binder identity as getBroadcastItem; the subclass interface has no
            // independent callback cache and Remote is caught only at its original call.
            let result = (|| {
                let callback = C::try_from(binder.clone())
                    .map_err(|status| native_framework::native_binder_failure_sdk::status_to_callback_failure(
                        binder::Status::from(status)))?;
                let properties = self.all_properties.read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                match self.methods.invoke_registered_callback(&callback, properties) {
                    Ok(()) => Ok(()),
                    Err(error) if error.remote_exception => crate::native_biometric_sensors::log_remote(TAG,
                        "Remote exception in broadcastAllAuthenticatorsRegistered", &error.original),
                    Err(error) => Err(error.original),
                }
            })();
            // Java finally runs even when invocation or caught-Remote logging throws.
            // Unregister failure replaces that pending failure, without finishBroadcast.
            self.callbacks.unregister(binder)
                .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
            result?;
        }
        snapshot.finish_typed().map_err(crate::native_biometric_sensors::broadcast_failure)
    }

    /// Same registered provider list, or the original empty result before registration.
    pub fn providers(&self) -> Providers<T> {
        self.providers.read().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().unwrap_or_else(|| Vec::new().into())
    }

    /// Original getProviderForSensor evaluates providers in registration order.
    pub fn provider_for_sensor(&self, sensor: i32)
        -> Result<Option<Arc<T>>, CallbackFailure> {
        let providers = self.providers.read()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(providers) = providers {
            for provider in providers.iter() {
                let provider = provider.as_ref().ok_or_else(crate::native_biometric_sensors::null_pointer)?;
                if provider.contains_sensor(sensor) { return Ok(Some(Arc::clone(provider))); }
            }
        }
        Ok(None)
    }

    /// Original getAllProperties returns the same published immutable list.
    pub fn all_properties(&self) -> Properties<P> {
        self.all_properties.read().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().unwrap_or_else(|| Vec::new().into())
    }
}
