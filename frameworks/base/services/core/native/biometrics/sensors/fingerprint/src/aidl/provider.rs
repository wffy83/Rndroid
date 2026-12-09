// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! FingerprintProvider's original AIDL sensor/session startup and recovery owner.
//! The cached HAL, sensor list, original main Handler and persisted-template
//! consumers are not reproduced in Framework clients or in a central registry.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{hal::FingerprintHal, sensor::{Sensor, SensorProvider},
    cleanup_clients::FingerprintInternalCleanupClient,
    user_clients::FingerprintGetAuthenticatorIdClient,
    invalidation_client::FingerprintInvalidationClient};
use crate::fingerprint_provider::utils::FingerprintUtils;
use super::hal_properties::SensorProps;
use binder::Strong;
use crate::native_biometric_context_provider::{BiometricContextProvider, logger::BiometricLogger};
use crate::native_biometric_sensors::{BiometricServiceProvider, Properties,
    client_monitor::{BaseClientMonitor, ClientMonitorCallback, ClientMonitorCompositeCallback},
    invalidation::{EnclosingRoot, InvalidationRequesterClient},
    lockout_reset_dispatcher::LockoutResetDispatcher, operation::{boundary, SchedulerClient},
    performance_tracker::PerformanceTracker, scheduler::GestureAvailability,
    sensor_list::SensorList, state_callback::BiometricStateCallback};
use native_framework::{native_activity_manager_framework_client,
    native_activity_manager_framework_client::user_switch::SynchronousUserSwitchCallbacks,
    native_biometric_interfaces::{invalidation_callback::IInvalidationCallback,
        properties::{ComponentInfo, FingerprintSensorProperties, SensorLocation}},
    native_binder_death::BinderDeathRecipient,
    native_framework_binder_client as local_interface,
    native_binder_failure_sdk::{status_to_callback_failure, callback_failure_to_status},
    native_context_impl::NativeApplicationContext, native_framework_service_manager,
    native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor, Looper},
    native_log_output as log, native_system_resources_client::{Resources, TypedArray},
    native_throwable_sdk};
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, Weak};

type StateCallback = BiometricStateCallback<FingerprintSensorProperties,
    dyn crate::fingerprint_provider::service_provider::ServiceProvider>;

/// Same original Provider allocation. Inward references to the callback which
/// owns the provider list are weak; each actual escaping message/Binder acquires
/// the same callback and Provider before admission, never after dequeue.
pub struct FingerprintProvider {
    context: Arc<NativeApplicationContext>, state_callback: Option<Weak<StateCallback>>,
    hal_instance: String, sensors: SensorList<Sensor>, handler: Handler,
    reset_dispatcher: Arc<LockoutResetDispatcher>, gesture: Option<Arc<dyn GestureAvailability>>,
    bio_context: Arc<BiometricContextProvider>,
    _auth_coordinator: Arc<crate::native_biometric_auth_session_coordinator::AuthSessionCoordinator>,
    daemon_monitor: Monitor, daemon: Mutex<Option<Arc<FingerprintHal>>>,
    death: BinderDeathRecipient, weak_self: Weak<Self>,
}
struct ProviderRoots { provider: Arc<FingerprintProvider>, _state: Option<Arc<StateCallback>> }

impl FingerprintProvider {
    /// Original constructor prefix and per-property order. Null array/entries
    /// are consumed only at their original loop/field dereferences, after the
    /// resource workaround read. Accepted observers/queued work survive failure.
    #[allow(clippy::too_many_arguments)]
    pub fn new(context: Arc<NativeApplicationContext>, state: Option<Arc<StateCallback>>,
        props: Option<Vec<Option<SensorProps>>>, hal_instance: String,
        reset_dispatcher: Arc<LockoutResetDispatcher>, gesture: Option<Arc<dyn GestureAvailability>>,
        bio_context: Option<Arc<BiometricContextProvider>>) -> Result<Arc<Self>, CallbackFailure> {
        let activity = native_activity_manager_framework_client::get_component_service().map_err(status_to_callback_failure)?;
        let sensors = SensorList::new(activity);
        let handler = Looper::main_handler().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // ActivityTaskManager.getInstance/anonymous task-listener allocation has
        // no service lookup or registration here. Its auth-only consumer remains
        // outside this selected startup component; no fake listener is registered.
        let bio_context = bio_context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let coordinator = bio_context.auth_session_coordinator();
        let provider = Arc::new_cyclic(|weak: &Weak<Self>| {
            let issuer = weak.clone();
            let death = BinderDeathRecipient::new_fallible(move |_| {
                issuer.upgrade().ok_or_else(|| boundary("FingerprintProvider death issuer retired"))?
                    .binder_died()
            });
            Self { context, state_callback: state.as_ref().map(Arc::downgrade), hal_instance,
                sensors, handler, reset_dispatcher, gesture, bio_context,
                _auth_coordinator: coordinator, daemon_monitor: Monitor::new(),
                daemon: Mutex::new(None), death, weak_self: weak.clone() }
        });
        let workarounds = provider.workaround_locations()?;
        for prop in props.ok_or_else(native_throwable_sdk::null_pointer_failure)? {
            let prop = prop.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let common = prop.common.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let components = common.components.unwrap_or_default().into_iter().map(|info| {
                let info = info.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                Ok(Some(ComponentInfo { component_id: info.id, hardware_version: info.hardware,
                    firmware_version: info.firmware, serial_number: info.serial, software_version: info.software }))
            }).collect::<Result<Vec<_>, CallbackFailure>>()?;
            let locations = if !workarounds.is_empty() { workarounds.clone() } else {
                prop.locations.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .into_iter().map(|location| {
                        let location = location.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        // This is SensorLocationInternal's public constructor, not
                        // its Parcel constructor: normalize null only at this point.
                        Ok(Some(SensorLocation { display_id: Some(location.display.unwrap_or_default()),
                            x: location.x, y: location.y, radius: location.radius }))
                    }).collect::<Result<Vec<_>, CallbackFailure>>()?
            };
            let properties = Arc::new(FingerprintSensorProperties { sensor_id: common.sensor_id,
                sensor_strength: i32::from(common.strength),
                max_enrollments_per_user: common.max_enrollments,
                component_info: components,
                reset_lockout_requires_hardware_auth_token: true, reset_lockout_requires_challenge: false,
                sensor_type: i32::from(prop.sensor_type), hal_controls_illumination: prop.hal_controls_illumination,
                sensor_locations: Some(locations) });
            let sensor_id = properties.sensor_id;
            let view: Arc<dyn SensorProvider> = provider.clone();
            let sensor = Sensor::new(format!("{}/{}", provider.tag(), sensor_id), &view,
                Arc::clone(&provider.context), provider.handler.clone(), Arc::clone(&properties),
                Arc::clone(&provider.reset_dispatcher), provider.gesture.clone(), Arc::clone(&provider.bio_context))?;
            // Original condition and positive branch evaluate the lazy supplier
            // separately. Do not replace these two field reads by a snapshot.
            let user = if sensor.lazy_session()()?.is_none() { -10000 } else {
                sensor.lazy_session()()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.user_id()
            };
            let callback = Arc::new(UserSwitchObserver { roots: provider.roots()?, sensor: sensor_id });
            provider.sensors.add_sensor(sensor_id, sensor, user, callback)?;
            provider.log(3, &format!("Added: ID: {}, Strength: {}, Type: {}",
                properties.sensor_id, properties.sensor_strength, properties.sensor_type))?;
        }
        Ok(provider)
    }
    fn tag(&self) -> String { format!("FingerprintProvider/{}", self.hal_instance) }
    fn roots(&self) -> Result<Arc<ProviderRoots>, CallbackFailure> {
        let provider = self.weak_self.upgrade().ok_or_else(|| boundary("FingerprintProvider issuer retired"))?;
        let state = self.state_callback.as_ref().map(|state| state.upgrade()
            .ok_or_else(|| boundary("BiometricStateCallback issuer retired"))).transpose()?;
        Ok(Arc::new(ProviderRoots { provider, _state: state }))
    }
    fn sensor(&self, sensor: i32) -> Result<Arc<Sensor>, CallbackFailure> {
        self.sensors.get(sensor).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn post<F>(&self, task: F) -> Result<(), CallbackFailure>
    where F: FnOnce(&Arc<FingerprintProvider>) -> Result<(), CallbackFailure> + Send + 'static {
        let roots = self.roots()?;
        match HandlerExecutor::new(&self.handler).execute_fallible(move || task(&roots.provider)) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // original ignored Handler.post(false)
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn schedule_for_sensor(&self, sensor: i32, client: Arc<dyn SchedulerClient>,
        callback: Option<Arc<dyn ClientMonitorCallback>>) -> Result<(), CallbackFailure> {
        if !self.sensors.contains(sensor) {
            let mut message = units("Unable to schedule client: ");
            message.extend(client.java_string()); message.extend(units(&format!(" for sensor: {sensor}")));
            return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
        }
        self.sensor(sensor)?.scheduler().schedule_client_monitor(client, callback)
    }
    fn load_authenticator_ids(&self, sensor: i32) -> Result<(), CallbackFailure> {
        let manager = self.context.user_manager().map_err(status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for user in manager.get_alive_users().map_err(status_to_callback_failure)? {
            self.load_authenticator_id_for_user(sensor, user.id)?;
        }
        Ok(())
    }
    fn load_authenticator_id_for_user(&self, sensor: i32, user: i32) -> Result<(), CallbackFailure> {
        self.post(move |provider| {
            let lazy = provider.sensor(sensor)?.lazy_session();
            let owner = provider.context.op_package_name().map_err(status_to_callback_failure)?;
            let logger = BiometricLogger::new(&provider.context, 1, 0, 0)?;
            let ids = provider.sensor(sensor)?.authenticator_ids().clone();
            let client = FingerprintGetAuthenticatorIdClient::new(Arc::clone(&provider.context), lazy,
                user, units(&owner).into(), sensor, logger, Arc::clone(&provider.bio_context), ids)?;
            provider.schedule_for_sensor(sensor, client, None)
        })
    }
    /// Original cleanup Runnable. Constructor failures do not pretend to finish;
    /// the composite retains ordering while its inward state-callback edge is weak.
    pub fn schedule_internal_cleanup(&self, sensor: i32, user: i32,
        callback: Option<Arc<dyn ClientMonitorCallback>>, favor_hal: bool) -> Result<(), CallbackFailure> {
        self.post(move |provider| {
            let lazy = provider.sensor(sensor)?.lazy_session();
            let owner = provider.context.op_package_name().map_err(status_to_callback_failure)?;
            let logger = BiometricLogger::new(&provider.context, 1, 3, 0)?;
            let client = FingerprintInternalCleanupClient::new(Arc::clone(&provider.context), lazy,
                user, units(&owner).into(), sensor, logger, Arc::clone(&provider.bio_context),
                FingerprintUtils::get_instance(sensor), provider.sensor(sensor)?.authenticator_ids().clone())?;
            if favor_hal { client.set_favor_hal_enrollments(); }
            let state = provider.state_callback.as_ref().map(|state| Arc::new(StateForward(state.clone()))
                as Arc<dyn ClientMonitorCallback>);
            let composite = Arc::new(ClientMonitorCompositeCallback::new([callback, state]));
            provider.schedule_for_sensor(sensor, client, Some(composite))
        })
    }
    /// Original queued invalidation request following successful removal/session recovery.
    pub fn schedule_invalidate_authenticator_id(&self, sensor: i32, user: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallbackFailure> {
        self.post(move |provider| {
            let lazy = provider.sensor(sensor)?.lazy_session();
            let logger = BiometricLogger::new(&provider.context, 1, 0, 0)?;
            let client = FingerprintInvalidationClient::new(Arc::clone(&provider.context), lazy, user,
                sensor, logger, Arc::clone(&provider.bio_context),
                provider.sensor(sensor)?.authenticator_ids().clone(), callback)?;
            provider.schedule_for_sensor(sensor, client, None)
        })
    }
    fn binder_died(&self) -> Result<(), CallbackFailure> {
        self.log(6, "HAL died")?;
        self.post(|provider| {
            let old = provider.daemon.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(old); // original null commit precedes every sensor's death handling
            let mut index = 0;
            while index < provider.sensors.size() {
                let (id, sensor) = provider.sensors.at(index)?;
                PerformanceTracker::for_sensor(id).increment_hal_death_count();
                sensor.on_binder_died()?;
                index += 1;
            }
            Ok(())
        })
    }
    fn resources(&self) -> Result<Resources, CallbackFailure> {
        self.context.context_resources().map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn workaround_locations(&self) -> Result<Vec<Option<SensorLocation>>, CallbackFailure> {
        // Exact generated com.android.internal.R.array.config_sfps_sensor_props.
        // It is a build-time Android resource ID, not a new name lookup/cache.
        let array = self.resources()?.typed_array(0x0107_00af).map_err(|error| error.into_callback_failure())?;
        let mut locations = Vec::new();
        let mut index = 0;
        while index < array.length().map_err(|error| error.into_callback_failure())? {
            let id = array.resource_id(index, -1).map_err(|error| error.into_callback_failure())?;
            if id > 0 {
                let inner = self.resources()?.typed_array(id as u32).map_err(|error| error.into_callback_failure())?;
                if let Some(location) = self.parse_sensor_location(Some(inner))? { locations.push(Some(location)); }
            }
            index += 1;
        }
        array.recycle().map_err(|error| error.into_callback_failure())?; // original normal tail only
        Ok(locations)
    }
    fn parse_sensor_location(&self, array: Option<TypedArray>) -> Result<Option<SensorLocation>, CallbackFailure> {
        let Some(array) = array else { return Ok(None); };
        let result: Result<SensorLocation, native_framework::native_system_resources_client::ResourceReadError> = (|| {
            let display = array.string(0)?.unwrap_or_default(); // original public ctor null -> empty
            let x = array.integer(1, 0)?;
            let y = array.integer(2, 0)?;
            let radius = array.integer(3, 0)?;
            Ok(SensorLocation { display_id: Some(units(&display)), x, y, radius })
        })();
        match result {
            Ok(location) => Ok(Some(location)),
            Err(error) => {
                let original = error.into_callback_failure();
                // Positive facts from the same producer, never !Error => Exception.
                // Reached TypedArray coercion/bounds/not-found failures are the
                // resident RuntimeException subclasses. Unknown failures escape.
                let is_exception = native_throwable_sdk::borrowed_readout(&original).map_or(false, |readout|
                    !readout.context.is_null() && !readout.operations.java_error
                        && !readout.operations.thread_death && readout.operations.runtime_exception);
                if !is_exception { return Err(original); }
                remote_log(5, &self.tag(), "malformed sensor location", &original)?;
                Ok(None)
            }
        }
    }
    fn log(&self, priority: i32, message: &str) -> Result<(), CallbackFailure> {
        let tag = units(&self.tag());
        let message = units(message);
        match priority {
            3 => log::debug_nullable(log::SYSTEM, Some(&tag), Some(&message)),
            6 => log::error_nullable(log::SYSTEM, Some(&tag), Some(&message)),
            _ => unreachable!("original selected Provider d/e calls"),
        }.map(|_| ())
    }
}

impl SensorProvider for FingerprintProvider {
    fn enclosing_root(&self) -> Result<Arc<dyn Send + Sync>, CallbackFailure> { Ok(self.roots()?) }
    fn get_hal_instance(&self) -> Result<Option<Arc<FingerprintHal>>, CallbackFailure> {
        let _monitor = self.daemon_monitor.enter();
        if let Some(daemon) = self.daemon.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            return Ok(Some(daemon));
        }
        self.log(3, "Daemon was null, reconnecting")?;
        let binder = native_framework_service_manager::wait_for_declared_service(
            &format!("android.hardware.biometrics.fingerprint.IFingerprint/{}", self.hal_instance))
            .map_err(CallbackFailure::new)?; // same existing ServiceManager Native failure, never guessed Throwable
        if let Some(binder) = binder.as_ref() { local_interface::allow_blocking(binder); }
        let daemon = binder.map(FingerprintHal::new);
        let old = std::mem::replace(&mut *self.daemon.lock().unwrap_or_else(std::sync::PoisonError::into_inner), daemon.clone());
        drop(old);
        let Some(daemon) = daemon else { self.log(6, "Unable to get daemon")?; return Ok(None); };
        if let Err(error) = self.death.link(daemon.binder()) {
            let remote = error.is_remote_failure();
            let original = status_to_callback_failure(error.original_link_exception_status());
            if remote { remote_log(6, &self.tag(), "Unable to linkToDeath", &original)?; }
            else { return Err(original); }
        }
        let mut index = 0;
        while index < self.sensors.size() {
            let (sensor, _) = self.sensors.at(index)?;
            self.load_authenticator_ids(sensor)?;
            let user = native_activity_manager_framework_client::current_user_id().map_err(status_to_callback_failure)?;
            self.schedule_internal_cleanup(sensor, user, None, false)?;
            index += 1;
        }
        Ok(Some(daemon))
    }
    fn schedule_invalidation_request(&self, sensor: i32, user: i32) -> Result<(), CallbackFailure> {
        self.post(move |provider| {
            let issuer = provider.weak_self.clone();
            let enclosing: EnclosingRoot = Arc::new(move || {
                issuer.upgrade().ok_or_else(|| boundary("FingerprintProvider issuer retired"))?.enclosing_root()
            });
            let client = InvalidationRequesterClient::new(Arc::clone(&provider.context), user, sensor,
                BiometricLogger::of_unknown(&provider.context)?, Arc::clone(&provider.bio_context),
                FingerprintUtils::get_instance(sensor), enclosing)?;
            provider.schedule_for_sensor(sensor, client, None)
        })
    }
}
impl BiometricServiceProvider<FingerprintSensorProperties> for FingerprintProvider {
    fn contains_sensor(&self, sensor: i32) -> bool { self.sensors.contains(sensor) }
    fn sensor_properties(&self) -> Option<Properties<FingerprintSensorProperties>> {
        Some(self.sensors.values().iter().map(|sensor| Some(Arc::clone(sensor.properties())))
            .collect::<Vec<_>>().into())
    }
    fn has_enrollments(&self, sensor: i32, user: i32) -> Result<bool, CallbackFailure> {
        Ok(!FingerprintUtils::get_instance(sensor).biometrics(&self.context, user)?.is_empty())
    }
    fn authenticator_id(&self, sensor: i32, user: i32) -> Result<i64, CallbackFailure> {
        let sensor = self.sensor(sensor)?;
        let id = sensor.authenticator_ids().lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).get(&user).copied().unwrap_or(0);
        Ok(id)
    }
}
struct UserSwitchObserver { roots: Arc<ProviderRoots>, sensor: i32 }
impl SynchronousUserSwitchCallbacks for UserSwitchObserver {
    fn on_user_switching(&self, user: i32) -> binder::Result<()> {
        self.roots.provider.schedule_internal_cleanup(self.sensor, user, None, false)
            .map_err(callback_failure_to_status)
    }
}
// Inward scheduler callback. The actual AMS observer/HAL endpoint/messages hold
// ProviderRoots outward; this edge cannot close StateCallback -> provider list ->
// scheduler.current -> composite -> StateCallback into an uncollectable cycle.
struct StateForward(Weak<StateCallback>);
impl StateForward {
    fn owner(&self) -> Result<Arc<StateCallback>, CallbackFailure> {
        self.0.upgrade().ok_or_else(|| boundary("BiometricStateCallback issuer retired"))
    }
}
impl ClientMonitorCallback for StateForward {
    fn on_client_started(&self, client: Option<&dyn BaseClientMonitor>) -> Result<(), CallbackFailure> {
        self.owner()?.on_client_started(client)
    }
    fn on_biometric_action(&self, action: i32) -> Result<(), CallbackFailure> { self.owner()?.on_biometric_action(action) }
    fn on_client_finished(&self, client: Option<&dyn BaseClientMonitor>, success: bool) -> Result<(), CallbackFailure> {
        self.owner()?.on_client_finished(client, success)
    }
}
fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
fn remote_log(priority: i32, tag: &str, message: &str, cause: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::borrowed_readout(cause).ok_or_else(|| cause.clone())?;
    unsafe { log::write_exception_utf16(log::SYSTEM, priority, &units(tag), &units(message), readout)
        .map(|_| ()).map_err(log::LogPrintFailure::into_callback_failure) }
}
