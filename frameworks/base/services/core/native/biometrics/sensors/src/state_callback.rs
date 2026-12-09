// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BiometricStateCallback's original provider initialization/listener/death path.
//! Enrollment state is queried from real providers and the same cached UserManager.
//! Startup cleanup calls the same original ClientMonitorCallback methods; concrete
//! ClientMonitor/HAL work remains in its original provider and scheduler.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_biometric_sensors::{BiometricServiceProvider, Providers, SensorProperties};
use binder::{SpIBinder, Strong};
use native_framework::native_biometric_interfaces::{CallFailure,
    state_listener::IBiometricStateListener};
use native_framework::native_context_impl::NativeContextUserManager;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_binder_death::{self, BinderDeathRecipient};
use native_monitor_client::Monitor;
use crate::native_biometric_sensors::client_monitor::{BaseClientMonitor, ClientMonitorCallback};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::sync::atomic::{AtomicI32, Ordering};

const TAG: &str = "BiometricStateCallback";
type Listeners = Arc<[Option<Strong<dyn IBiometricStateListener>>]>;

/// One original BiometricStateCallback object, also its one shared DeathRecipient.
/// Listener snapshots implement original CopyOnWriteArrayList semantics; the separate
/// monitor belongs to original synchronized start/register/broadcast methods only.
pub struct BiometricStateCallback<P: SensorProperties, T: BiometricServiceProvider<P> + ?Sized> {
    monitor: Monitor,
    listeners: RwLock<Listeners>,
    user_manager: Option<Arc<NativeContextUserManager>>,
    state: AtomicI32,
    providers: Mutex<Providers<T>>,
    death: BinderDeathRecipient,
    property_type: std::marker::PhantomData<fn() -> P>,
}

impl<P: SensorProperties, T: BiometricServiceProvider<P> + ?Sized + 'static>
    BiometricStateCallback<P, T> {
    /// Same original constructor fields and initial STATE_IDLE. A null UserManager is
    /// not rejected before the original first enrollment-state query dereferences it.
    pub fn new(user_manager: Option<Arc<NativeContextUserManager>>) -> Arc<Self> {
        Arc::new_cyclic(|owner: &Weak<Self>| {
            let target = owner.clone();
            let death = BinderDeathRecipient::new_fallible(move |who| {
                // Inward recipient binding must not make owner -> listener Binder ->
                // native death callback -> owner an uncollectable strong cycle. An
                // accepted delivery retains this same owner through report/return.
                let Some(owner) = target.upgrade() else { return Ok(()); };
                owner.binder_died(who.as_ref())
            });
            Self { monitor: Monitor::new(), listeners: RwLock::new(Arc::from([])),
                user_manager, state: AtomicI32::new(0),
                providers: Mutex::new(Arc::from([])), death,
                property_type: std::marker::PhantomData }
        })
    }

    /// Original synchronized start stores the same immutable provider list before
    /// broadcasting. Any failure keeps this already-published provider assignment.
    pub fn start(&self, providers: Option<Providers<T>>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let providers = providers.ok_or_else(crate::native_biometric_sensors::null_pointer)?;
        let old = {
            let mut field = self.providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut *field, providers)
        };
        drop(old);
        self.broadcast_current_enrollment_state(None)
    }

    /// Original plain integer read; callbacks update this field, not a derived registry.
    pub fn biometric_state(&self) -> i32 { self.state.load(Ordering::Relaxed) }

    fn listeners(&self) -> Listeners {
        self.listeners.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Original synchronized add -> current enrollment broadcast -> linkToDeath(this).
    /// Duplicates/nulls are not prevalidated or rolled back when the later call fails.
    pub fn register_biometric_state_listener(&self,
        listener: Option<Strong<dyn IBiometricStateListener>>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let old = {
            let mut listeners = self.listeners.write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut next = listeners.to_vec();
            next.push(listener.clone());
            std::mem::replace(&mut *listeners, next.into())
        };
        drop(old);
        self.broadcast_current_enrollment_state(listener.as_ref())?;
        let binder = listener.as_ref().ok_or_else(crate::native_biometric_sensors::null_pointer)?.as_binder();
        if let Err(error) = self.death.link(&binder) {
            let original = native_framework::native_binder_failure_sdk::status_to_callback_failure(
                error.original_link_exception_status());
            if error.is_remote_failure() {
                crate::native_biometric_sensors::log_remote(TAG, "Failed to link to death", &original)?;
            } else { return Err(original); }
        }
        Ok(())
    }

    fn broadcast_current_enrollment_state(&self,
        listener: Option<&Strong<dyn IBiometricStateListener>>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let providers = self.providers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        for provider in providers.iter() {
            let provider = provider.as_ref().ok_or_else(crate::native_biometric_sensors::null_pointer)?;
            let properties = provider.sensor_properties().ok_or_else(crate::native_biometric_sensors::null_pointer)?;
            for property in properties.iter() {
                let property = property.as_ref().ok_or_else(crate::native_biometric_sensors::null_pointer)?;
                // Java evaluates a full getAliveUsers snapshot once for each property.
                // Do not compose IDs + findUser, or reuse a snapshot across sensors.
                let users = self.user_manager.as_ref().ok_or_else(crate::native_biometric_sensors::null_pointer)?
                    .get_alive_users()
                    .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
                for user in users {
                    let enrolled = provider.has_enrollments(property.sensor_id(), user.id)?;
                    if let Some(listener) = listener {
                        self.notify_enrollment_state_changed(listener, user.id,
                            property.sensor_id(), enrolled)?;
                    } else {
                        self.notify_all_enrollment_state_changed(user.id,
                            property.sensor_id(), enrolled)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn notify_enrollment_state_changed(&self, listener: &Strong<dyn IBiometricStateListener>,
        user: i32, sensor: i32, enrolled: bool) -> Result<(), CallbackFailure> {
        match listener.on_enrollments_changed(user, sensor, enrolled) {
            Ok(()) => Ok(()),
            Err(CallFailure { original, remote_exception: true }) =>
                crate::native_biometric_sensors::log_remote(TAG, "Remote exception", &original),
            Err(error) => Err(error.original),
        }
    }

    fn notify_all_enrollment_state_changed(&self, user: i32, sensor: i32, enrolled: bool)
        -> Result<(), CallbackFailure> {
        for listener in self.listeners().iter() {
            self.notify_enrollment_state_changed(listener.as_ref().ok_or_else(crate::native_biometric_sensors::null_pointer)?,
                user, sensor, enrolled)?;
        }
        Ok(())
    }

    fn notify_biometric_state_listeners(&self, state: i32) -> Result<(), CallbackFailure> {
        for listener in self.listeners().iter() {
            match listener.as_ref().ok_or_else(crate::native_biometric_sensors::null_pointer)?.on_state_changed(state) {
                Ok(()) => {},
                Err(CallFailure { original, remote_exception: true }) =>
                    crate::native_biometric_sensors::log_remote(TAG, "Remote exception in biometric state change", &original)?,
                Err(error) => return Err(error.original),
            }
        }
        Ok(())
    }

    fn binder_died(&self, who: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        // This selected producer is the shared BinderProxy obituary's promoted remote
        // Binder (or null), not an arbitrary local Binder subclass guessed by descriptor.
        let text = match who {
            None => "null".to_utf16_vec(),
            Some(who) => native_binder_death::binder_proxy_object_to_string_utf16(who)
                .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported, "Local Binder obituary diagnostic is not paired")))?,
        };
        let log = |prefix: &str| -> Result<(), CallbackFailure> {
            let mut message = prefix.to_utf16_vec();
            message.extend_from_slice(&text);
            native_framework::native_log_output::warning_nullable(3,
                Some(&TAG.to_utf16_vec()), Some(&message)).map(|_| ())
        };
        log("Callback binder died: ")?;
        let mut removed = false;
        let old = {
            let mut listeners = self.listeners.write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut next = Vec::new();
            for listener in listeners.iter() {
                let binder = listener.as_ref().ok_or_else(crate::native_biometric_sensors::null_pointer)?.as_binder();
                if who.map_or(false, |who| *who == binder) { removed = true; }
                else { next.push(listener.clone()); }
            }
            // Original removeIf removes every duplicate identity, commits only after
            // all predicates, and does not hold the collection lock during diagnostics.
            removed.then(|| std::mem::replace(&mut *listeners, next.into()))
        };
        drop(old);
        if removed { log("Removed dead listener for ")?; }
        else { native_framework::native_log_output::warning_nullable(3,
            Some(&TAG.to_utf16_vec()),
            Some(&"No dead listeners found".to_utf16_vec()))?; }
        Ok(())
    }
}

impl<P: SensorProperties, T: BiometricServiceProvider<P> + ?Sized + 'static>
    ClientMonitorCallback for BiometricStateCallback<P, T> {
    fn on_client_started(&self, client: Option<&dyn BaseClientMonitor>)
        -> Result<(), CallbackFailure> {
        let previous = self.state.load(Ordering::Relaxed);
        if let Some(authentication) = client.and_then(BaseClientMonitor::authentication_client) {
            let state = if authentication.is_keyguard()? { 2 }
                else if authentication.is_biometric_prompt() { 3 } else { 4 };
            self.state.store(state, Ordering::Relaxed);
        } else if client.map_or(false, BaseClientMonitor::is_enrollment_client) {
            self.state.store(1, Ordering::Relaxed);
        } else {
            // Original warning precedes assignment. A nullable client is "null"
            // for both Utils.getClientName and Java String concatenation.
            native_framework::native_log_output::warning_nullable(3,
                Some(&TAG.to_utf16_vec()), Some(&format!(
                "Other authentication client: {}", client.map_or("null", BaseClientMonitor::simple_class_name))
                .to_utf16_vec()))?;
            self.state.store(0, Ordering::Relaxed);
        }
        let mut message = format!("State updated from {previous} to {}, client ",
            self.state.load(Ordering::Relaxed)).to_utf16_vec();
        message.extend(client.map_or_else(|| "null".to_utf16_vec(), BaseClientMonitor::java_string));
        native_framework::native_log_output::debug_nullable(3,
            Some(&TAG.to_utf16_vec()), Some(&message))?;
        // Original rereads the field after logging, rather than keeping a local next
        // state across callback/concurrent mutation.
        self.notify_biometric_state_listeners(self.state.load(Ordering::Relaxed))
    }

    fn on_client_finished(&self, client: Option<&dyn BaseClientMonitor>, _success: bool)
        -> Result<(), CallbackFailure> {
        self.state.store(0, Ordering::Relaxed);
        let mut message = format!("Client finished, state updated to {}, client ",
            self.state.load(Ordering::Relaxed)).to_utf16_vec();
        message.extend(client.map_or_else(|| "null".to_utf16_vec(), BaseClientMonitor::java_string));
        native_framework::native_log_output::debug_nullable(3,
            Some(&TAG.to_utf16_vec()), Some(&message))?;
        if let Some(modifier) = client.and_then(BaseClientMonitor::enrollment_modifier) {
            let changed = modifier.has_enrollment_state_changed()?;
            native_framework::native_log_output::debug_nullable(3,
                Some(&TAG.to_utf16_vec()),
                Some(&format!("Enrollment state changed: {changed}").to_utf16_vec()))?;
            if changed {
                let client = client.expect("original instanceof matched a non-null client");
                let user = client.target_user_id();
                let sensor = client.sensor_id();
                let enrolled = modifier.has_enrollments()?;
                self.notify_all_enrollment_state_changed(user, sensor, enrolled)?;
            }
        }
        self.notify_biometric_state_listeners(self.state.load(Ordering::Relaxed))
    }

    fn on_biometric_action(&self, action: i32) -> Result<(), CallbackFailure> {
        for listener in self.listeners().iter() {
            match listener.as_ref().ok_or_else(crate::native_biometric_sensors::null_pointer)?.on_biometric_action(action) {
                Ok(()) => {},
                Err(CallFailure { original, remote_exception: true }) =>
                    crate::native_biometric_sensors::log_remote(TAG, "Remote exception in onBiometricAction", &original)?,
                Err(error) => return Err(error.original),
            }
        }
        Ok(())
    }
}
