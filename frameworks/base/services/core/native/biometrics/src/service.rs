// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BiometricService's actual registered sensor list and selected Binder methods.
//! The same SystemService constructor, observers and onStart precede publication;
//! authentication UI/session execution is outside the selected startup/SID path.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::biometric_service::{sensor::BiometricSensor, strength_controller};
use binder::{BinderFeatures, Interface, SpIBinder, Strong};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_biometric_interfaces::{CallFailure,
    authenticator::IBiometricAuthenticator, biometric_service::{BnBiometricService, IBiometricService},
    invalidation_callback::IInvalidationCallback};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextPermissionEnforcer,
    NativeContextDevicePolicyManager, NativeContextUserManager};
use native_framework::native_handler_runtime::{CallbackFailure, Handler, Looper};
use native_framework::native_statusbar_interfaces::service::IStatusBarService;
use native_monitor_client::Monitor;
use crate::native_system_service::{SystemService, SystemServicePhaseFailure};
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex};

const TAG: &str = "BiometricService";
const PERMISSION: &str = "android.permission.USE_BIOMETRIC_INTERNAL";

#[derive(Default)]
struct Sensors { values: Vec<Arc<BiometricSensor>>, mod_count: u32 }

/// The original BiometricService owner; sensors are shared by registration, strength
/// changes and SID queries. This value is not a Framework manager or a second service.
pub struct BiometricService {
    pub(in crate::biometric_service) context: Arc<NativeApplicationContext>,
    pub(in crate::biometric_service) device_config: SystemServerDeviceConfig,
    sensors: Mutex<Sensors>,
    handler: Handler,
    _device_policy: Option<NativeContextDevicePolicyManager>,
    _random: native_framework::JavaRandom,
    _enabled_callbacks: crate::biometric_service::settings_observer::EnabledCallbacks,
    settings: OnceCell<Arc<crate::biometric_service::settings_observer::SettingObserver>>,
    _request_counter: std::sync::atomic::AtomicI64,
    _bio_context: OnceCell<Arc<crate::native_biometric_context_provider::BiometricContextProvider>>,
    _user_manager: OnceCell<Option<Arc<NativeContextUserManager>>>,
    key_store: Mutex<Option<Arc<native_framework::KeyStore>>>,
    status_bar: Mutex<Option<Strong<dyn IStatusBarService>>>,
    trust_manager: Mutex<Option<SpIBinder>>,
    pub(in crate::biometric_service) strength_listener: Mutex<Option<std::sync::Weak<native_device_config_read::HandlerListener>>>,
}

impl BiometricService {
    /// Original field/constructor order. The lifecycle owns the same issued Stub;
    /// external content/user observers survive a later constructor failure, without
    /// an owner -> Stub -> owner or observer/transport strong ring.
    #[allow(clippy::new_ret_no_self)] // Constructor's original issued Stub is held by the same lifecycle record.
    pub fn new(context: Arc<NativeApplicationContext>, default_stub_context: &NativeApplicationContext,
        device_config: SystemServerDeviceConfig) -> Result<BiometricServiceLifecycle, CallbackFailure> {
        // Random's shared default-constructor seedUniquifier side effect is before
        // the Handler field initializer and before the delegated constructor body.
        let random = native_framework::JavaRandom::new_default();
        let handler = Looper::main_handler().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let device_policy = context.device_policy_manager()
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        let enforcer = default_stub_context.permission_enforcer()
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        let callbacks = Arc::new(Mutex::new(Vec::new()));
        let owner = Arc::new(Self { context, device_config, sensors: Mutex::new(Sensors::default()),
            handler, _device_policy: device_policy, _random: random,
            _enabled_callbacks: Arc::clone(&callbacks), settings: OnceCell::new(),
            _request_counter: std::sync::atomic::AtomicI64::new(0),
            _bio_context: OnceCell::new(), _user_manager: OnceCell::new(),
            key_store: Mutex::new(None), status_bar: Mutex::new(None), trust_manager: Mutex::new(None),
            strength_listener: Mutex::new(None) });
        let wrapper = BnBiometricService::new_binder(ServiceWrapper::new(Arc::clone(&owner), enforcer),
            BinderFeatures::default());
        let settings = crate::biometric_service::settings_observer::SettingObserver::new(&owner.context, &owner.handler, callbacks)?;
        owner.settings.set(settings).unwrap_or_else(|_| unreachable!("one original SettingObserver"));
        let bio_context = crate::native_biometric_context_provider::BiometricContextProvider::default_provider(
            Arc::clone(&owner.context))?;
        owner._bio_context.set(bio_context).unwrap_or_else(|_| unreachable!("one original BiometricContext"));
        owner._user_manager.set(owner.context.user_manager()
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?.map(Arc::new))
            .unwrap_or_else(|_| unreachable!("one original UserManager field"));
        let activity = native_framework::native_activity_manager_framework_client::get_component_service()
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        let observer = native_framework::native_activity_manager_framework_client::user_switch::synchronous_observer(
            Arc::new(UserSwitchObserver { owner: Arc::clone(&owner) }));
        if let Err(status) = activity.registerUserSwitchObserver(Some(&observer.as_binder()),
            Some("com.android.server.biometrics.BiometricService")) {
            let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
            let original = native_framework::native_binder_failure_sdk::status_to_callback_failure(status);
            if remote { crate::native_biometric_sensors::log_remote(TAG, "Failed to register user switch observer", &original)?; }
            else { return Err(original); }
        }
        Ok(BiometricServiceLifecycle { owner, wrapper })
    }

    /// Original ArrayList for-each behavior: no Rust guard spans a remote call or log.
    /// A structural registration during iteration preserves the original fail-fast
    /// exception, rather than iterating a newly copied, independently cached list.
    pub(in crate::biometric_service) fn for_each_sensor(&self,
        mut consume: impl FnMut(&Arc<BiometricSensor>) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let expected = self.sensors.lock().unwrap_or_else(std::sync::PoisonError::into_inner).mod_count;
        let mut cursor = 0;
        loop {
            let sensor = {
                let sensors = self.sensors.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                // ArrayList.Itr.hasNext() precedes next()'s checkForComodification().
                if cursor == sensors.values.len() { break; }
                if sensors.mod_count != expected {
                    return Err(native_framework::native_throwable_sdk::concurrent_modification_failure());
                }
                Arc::clone(&sensors.values[cursor])
            };
            cursor += 1;
            consume(&sensor)?;
        }
        Ok(())
    }

    fn register(&self, id: i32, modality: i32, strength: i32,
        authenticator: Option<Strong<dyn IBiometricAuthenticator>>) -> Result<(), CallbackFailure> {
        crate::biometric_service::log(3, TAG, &format!("Registering ID: {id} Modality: {modality} Strength: {strength}"))?;
        let authenticator = authenticator.ok_or_else(|| crate::biometric_service::argument(
            "Authenticator must not be null. Did you forget to modify the core/res/res/values/xml overlay for config_biometric_sensors?"))?;
        if ![0x000f, 0x00ff, 0x0fff].contains(&strength) {
            return Err(crate::biometric_service::illegal_state("Unsupported strength"));
        }
        self.for_each_sensor(|sensor| if sensor.id == id {
            Err(crate::biometric_service::illegal_state("Cannot register duplicate authenticator"))
        } else { Ok(()) })?;
        let sensor = Arc::new(BiometricSensor::new(id, modality, strength, authenticator));
        {
            let mut sensors = self.sensors.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            sensors.values.push(sensor);
            sensors.mod_count = sensors.mod_count.wrapping_add(1);
        }
        // The insertion is already committed if DeviceConfig or a downgrade fails.
        strength_controller::update_strengths(self)
    }

    /// Same service-owned SID query used by AuthService; no alternate registry or
    /// empty-result substitute. RemoteException is caught independently per sensor.
    pub(in crate::biometric_service) fn authenticator_ids(&self, user: i32) -> Result<Vec<i64>, CallbackFailure> {
        let mut result = Vec::new();
        self.for_each_sensor(|sensor| {
            let invocation: Result<(), CallFailure> = (|| {
                let package = self.context.op_package_name()
                    .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)
                    .map_err(CallFailure::local)?;
                let enrolled = sensor.implementation.has_enrolled_templates(user,
                    Some(&package.to_utf16_vec()))?;
                // Do not short circuit this call when hasEnrollments is false.
                let id = sensor.implementation.get_authenticator_id(user)?;
                if enrolled && is_at_least_strength(sensor.current_strength(), 0x000f).map_err(CallFailure::local)? {
                    result.push(id);
                } else {
                    crate::biometric_service::log(3, TAG, &format!("Sensor {}, sensorId {}, hasEnrollments: {} cannot participate in Keystore operations",
                        sensor.description(), sensor.id, enrolled)).map_err(CallFailure::local)?;
                }
                Ok(())
            })();
            match invocation {
                Ok(()) => Ok(()),
                Err(CallFailure { original, remote_exception: true }) =>
                    crate::native_biometric_sensors::log_remote(TAG, "RemoteException", &original),
                Err(error) => Err(error.original),
            }
        })?;
        Ok(result)
    }
    fn current_strength(&self, id: i32) -> Result<i32, CallbackFailure> {
        // Original same mSensors iteration: no alternate strength registry.
        let mut result = None;
        let expected = self.sensors.lock().unwrap_or_else(std::sync::PoisonError::into_inner).mod_count;
        let mut cursor = 0;
        loop {
            let sensor = {
                let sensors = self.sensors.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if cursor == sensors.values.len() { break; }
                if sensors.mod_count != expected {
                    return Err(native_framework::native_throwable_sdk::concurrent_modification_failure());
                }
                Arc::clone(&sensors.values[cursor])
            };
            cursor += 1;
            if sensor.id == id { result = Some(sensor.current_strength()); break; }
        }
        match result {
            Some(value) => Ok(value),
            None => { crate::biometric_service::log(6, TAG, &format!("Unknown sensorId: {id}"))?; Ok(0) }
        }
    }
}

pub(in crate::biometric_service) fn is_at_least_strength(mut strength: i32, requested: i32) -> Result<bool, CallbackFailure> {
    strength &= 0x7fff; // Authenticators.BIOMETRIC_MIN_STRENGTH, not CONVENIENCE.
    if strength & !requested != 0 { return Ok(false); }
    let mut candidate = 1;
    while candidate <= requested {
        if candidate == strength { return Ok(true); }
        candidate = (candidate << 1) | 1;
    }
    crate::biometric_service::log(6, TAG, &format!("Unknown sensorStrength: {strength}, requestedStrength: {requested}"))?;
    Ok(false)
}

/// Original anonymous IBiometricService Stub; its monitor serializes only the original
/// synchronized registerAuthenticator method. Issued Binder references retain the service.
pub struct ServiceWrapper {
    owner: Arc<BiometricService>,
    register_monitor: Monitor,
    permission_enforcer: NativeContextPermissionEnforcer,
}
impl ServiceWrapper {
    /// The SystemService lifecycle owns the issued Stub root, not an inward strong
    /// owner->Stub edge. This prevents a permanent native cycle at final Binder release.
    /// `permission_enforcer` is issued by the original default Stub constructor's
    /// ActivityThread system Context, before the service constructor body. Do not
    /// substitute Context.enforceCallingOrSelfPermission's different denial message.
    pub fn new(owner: Arc<BiometricService>, permission_enforcer: NativeContextPermissionEnforcer) -> Self {
        Self { owner, register_monitor: Monitor::new(), permission_enforcer }
    }
    fn enforce(&self) -> Result<(), CallFailure> {
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        self.permission_enforcer.enforce_permission(PERMISSION,
            caller.calling_pid(), caller.calling_uid() as i32)
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)
            .map_err(CallFailure::local)
    }
}
impl Interface for ServiceWrapper {}
impl IBiometricService for ServiceWrapper {
    fn invalidate_authenticator_ids(&self, user: i32, from_sensor: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallFailure> {
        self.enforce()?;
        crate::biometric_service::invalidation_tracker::InvalidationTracker::start(&self.owner, user, from_sensor, callback)
            .map_err(CallFailure::local)
    }
    fn register_authenticator(&self, id: i32, modality: i32, strength: i32,
        authenticator: Option<Strong<dyn IBiometricAuthenticator>>) -> Result<(), CallFailure> {
        let _monitor = self.register_monitor.enter();
        self.enforce()?;
        self.owner.register(id, modality, strength, authenticator).map_err(CallFailure::local)
    }
    fn get_authenticator_ids(&self, user: i32) -> Result<Option<Vec<i64>>, CallFailure> {
        self.enforce()?;
        self.owner.authenticator_ids(user).map(Some).map_err(CallFailure::local)
    }
    fn get_current_strength(&self, sensor: i32) -> Result<i32, CallFailure> {
        self.enforce()?;
        self.owner.current_strength(sensor).map_err(CallFailure::local)
    }
}

struct UserSwitchObserver { owner: Arc<BiometricService> }
impl native_framework::native_activity_manager_framework_client::user_switch::SynchronousUserSwitchCallbacks
    for UserSwitchObserver {
    // BiometricService overrides only onUserSwitchComplete. The inherited
    // UserSwitchObserver method sends its nullable reply with no other body, so
    // this empty callback plus the shared wrapper's reply has identical order.
    fn on_user_switching(&self, _: i32) -> binder::Result<()> { Ok(()) }
    fn on_user_switch_complete(&self, user: i32) -> binder::Result<()> {
        let result = (|| {
            let observer = self.owner.settings.get().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            observer.update_content_observer()?;
            observer.notify_enabled_on_keyguard_callbacks(user)
        })();
        result.map_err(native_framework::native_binder_failure_sdk::callback_failure_to_status)
    }
}

/// Same SystemService record and same BiometricService Stub publication.
pub struct BiometricServiceLifecycle { owner: Arc<BiometricService>, wrapper: Strong<dyn IBiometricService> }
impl SystemService for BiometricServiceLifecycle {
    fn name(&self) -> &'static str { "com.android.server.biometrics.BiometricService" }
    fn on_start(&self) -> Result<(), String> { self.start().map_err(|error| error.to_string()) }
    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        self.start().map_err(SystemServicePhaseFailure::Original)
    }
}
impl BiometricServiceLifecycle {
    fn start(&self) -> Result<(), CallbackFailure> {
        let previous = self.owner.key_store.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(native_framework::KeyStore::get_instance());
        drop(previous);
        let status_bar = native_framework::native_framework_service_manager::get_service("statusbar")
            .map_err(CallbackFailure::new)?.map(native_framework::native_statusbar_interfaces::service::from_binder)
            .transpose().map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        let previous = std::mem::replace(&mut *self.owner.status_bar.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), status_bar);
        drop(previous);
        // Stub.asInterface itself performs no IPC. Preserve this same nullable
        // Binder identity until its selected authentication caller needs the
        // original Trust method; no manager or second service lookup is introduced.
        let trust = native_framework::native_framework_service_manager::get_service("trust")
            .map_err(CallbackFailure::new)?;
        let previous = std::mem::replace(&mut *self.owner.trust_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), trust);
        drop(previous);
        native_framework::native_framework_service_manager::add_service("biometric", self.wrapper.as_binder())
            .map_err(CallbackFailure::new)?;
        strength_controller::start_listening(&self.owner)
    }
}
