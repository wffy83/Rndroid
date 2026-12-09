// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The selected original IFingerprintService queries and registration transactions.
//! This shared Framework contract owns neither the service, sensor state nor HAL session.
#[cfg(native_framework_libcore)]
use crate::{native_binder_failure_sdk, native_binder_death};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_biometric_interfaces::{CallFailure, authenticators_callback::{self, IFingerprintAuthenticatorsRegisteredCallback, Sensors},
    state_listener::{self, IBiometricStateListener}, invalidation_callback::{self, IInvalidationCallback},
    lockout_reset_callback::{self, IBiometricServiceLockoutResetCallback}};
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;

const DESCRIPTOR: &str = "android.hardware.fingerprint.IFingerprintService";
const GET_SENSOR_PROPERTIES: u32 = FIRST_CALL_TRANSACTION + 2;
const HAS_ENROLLED: u32 = FIRST_CALL_TRANSACTION + 22;
const INVALIDATE: u32 = FIRST_CALL_TRANSACTION + 24;
const GET_AUTHENTICATOR_ID: u32 = FIRST_CALL_TRANSACTION + 25;
const ADD_LOCKOUT_RESET_CALLBACK: u32 = FIRST_CALL_TRANSACTION + 27;
const REGISTER_AUTHENTICATORS: u32 = FIRST_CALL_TRANSACTION + 31;
const ADD_REGISTERED_CALLBACK: u32 = FIRST_CALL_TRANSACTION + 32;
const REGISTER_STATE_LISTENER: u32 = FIRST_CALL_TRANSACTION + 39;

/// Original service interface. Concrete authority remains in FingerprintService.
pub trait IFingerprintService: Interface {
    /// Original getSensorPropertiesInternal, including nullable opPackageName/list.
    fn get_sensor_properties_internal(&self, package: Option<&[u16]>) -> Result<Sensors, CallFailure>;
    /// Original sensor-specific hasEnrolledFingerprints used by FingerprintAuthenticator.
    fn has_enrolled_fingerprints(&self, sensor: i32, user: i32,
        package: Option<&[u16]>) -> Result<bool, CallFailure>;
    /// Original getAuthenticatorId used by the same authenticator object.
    fn get_authenticator_id(&self, sensor: i32, user: i32) -> Result<i64, CallFailure>;
    /// Original invalidateAuthenticatorId; concrete Provider owns scheduling.
    fn invalidate_authenticator_id(&self, sensor: i32, user: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallFailure>;
    /// Original registerAuthenticators evaluates actual HIDL/AIDL providers at the service.
    fn register_authenticators(&self, hidl_sensors: Sensors) -> Result<(), CallFailure>;
    /// Original nullable callback is handled by the service's actual registry.
    fn add_authenticators_registered_callback(&self,
        callback: Option<Strong<dyn IFingerprintAuthenticatorsRegisteredCallback>>) -> Result<(), CallFailure>;
    /// Original nullable reset callback and operation package; permission remains at the service.
    fn add_lockout_reset_callback(&self,
        callback: Option<Strong<dyn IBiometricServiceLockoutResetCallback>>, package: Option<&[u16]>)
        -> Result<(), CallFailure>;
    /// Original state listener membership and death handling remain in BiometricStateCallback.
    fn register_biometric_state_listener(&self,
        listener: Option<Strong<dyn IBiometricStateListener>>) -> Result<(), CallFailure>;
}

declare_binder_interface! {
    IFingerprintService[DESCRIPTOR] {
        native: BnFingerprintService(on_transact), proxy: BpFingerprintService {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}

impl IFingerprintService for Binder<BnFingerprintService> {
    fn get_sensor_properties_internal(&self, package: Option<&[u16]>) -> Result<Sensors, CallFailure> {
        self.0.get_sensor_properties_internal(package)
    }
    fn has_enrolled_fingerprints(&self, sensor: i32, user: i32,
        package: Option<&[u16]>) -> Result<bool, CallFailure> {
        self.0.has_enrolled_fingerprints(sensor, user, package)
    }
    fn get_authenticator_id(&self, sensor: i32, user: i32) -> Result<i64, CallFailure> {
        self.0.get_authenticator_id(sensor, user)
    }
    fn invalidate_authenticator_id(&self, sensor: i32, user: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallFailure> {
        self.0.invalidate_authenticator_id(sensor, user, callback)
    }
    fn register_authenticators(&self, sensors: Sensors) -> Result<(), CallFailure> {
        self.0.register_authenticators(sensors)
    }
    fn add_authenticators_registered_callback(&self,
        callback: Option<Strong<dyn IFingerprintAuthenticatorsRegisteredCallback>>) -> Result<(), CallFailure> {
        self.0.add_authenticators_registered_callback(callback)
    }
    fn register_biometric_state_listener(&self,
        listener: Option<Strong<dyn IBiometricStateListener>>) -> Result<(), CallFailure> {
        self.0.register_biometric_state_listener(listener)
    }
    fn add_lockout_reset_callback(&self,
        callback: Option<Strong<dyn IBiometricServiceLockoutResetCallback>>, package: Option<&[u16]>)
        -> Result<(), CallFailure> {
        self.0.add_lockout_reset_callback(callback, package)
    }
}

impl BpFingerprintService {
    fn transact<F, T>(&self, code: u32, write: F,
        read: impl FnOnce(&BorrowedParcel<'_>) -> Result<T, CallbackFailure>) -> Result<T, CallFailure>
    where F: FnOnce(BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), code, 0, true, write).map_err(CallFailure::from)?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| CallFailure::local(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData, "FingerprintService synchronous reply is absent"))))?;
        native_binder_failure_sdk::read_exception(parcel.borrowed_ref()).map_err(CallFailure::from)?;
        read(parcel.borrowed_ref()).map_err(CallFailure::local)
    }
}

impl IFingerprintService for BpFingerprintService {
    fn get_sensor_properties_internal(&self, package: Option<&[u16]>) -> Result<Sensors, CallFailure> {
        self.transact(GET_SENSOR_PROPERTIES, |mut data|
            native_binder_death::proxy::write_string16(&mut data, package)
                .map_err(native_binder_failure_sdk::status_to_callback_failure), authenticators_callback::read_sensors)
    }
    fn has_enrolled_fingerprints(&self, sensor: i32, user: i32,
        package: Option<&[u16]>) -> Result<bool, CallFailure> {
        self.transact(HAS_ENROLLED, |mut data| {
            native_binder_death::proxy::write_int(&mut data, sensor)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_death::proxy::write_int(&mut data, user)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_death::proxy::write_string16(&mut data, package)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        }, |reply| Ok(native_binder_death::proxy::read_int(reply) != 0))
    }
    fn get_authenticator_id(&self, sensor: i32, user: i32) -> Result<i64, CallFailure> {
        self.transact(GET_AUTHENTICATOR_ID, |mut data| {
            native_binder_death::proxy::write_int(&mut data, sensor)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_death::proxy::write_int(&mut data, user)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        }, |reply| Ok(native_binder_death::proxy::read_long(reply)))
    }
    fn invalidate_authenticator_id(&self, sensor: i32, user: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallFailure> {
        let callback = callback.as_ref().map(|callback| callback.as_binder());
        self.transact(INVALIDATE, |mut data| {
            native_binder_death::proxy::write_int(&mut data, sensor)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_death::proxy::write_int(&mut data, user)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_failure_sdk::write_strong_binder(&mut data, callback.as_ref())
        }, |_| Ok(()))
    }
    fn register_authenticators(&self, hidl_sensors: Sensors) -> Result<(), CallFailure> {
        self.transact(REGISTER_AUTHENTICATORS, |mut data|
            authenticators_callback::write_sensors(&mut data, hidl_sensors.as_deref()), |_| Ok(()))
    }
    fn add_authenticators_registered_callback(&self,
        callback: Option<Strong<dyn IFingerprintAuthenticatorsRegisteredCallback>>) -> Result<(), CallFailure> {
        let binder = callback.as_ref().map(|callback| callback.as_binder());
        self.transact(ADD_REGISTERED_CALLBACK, |mut data|
            native_binder_failure_sdk::write_strong_binder(&mut data, binder.as_ref()), |_| Ok(()))
    }
    fn register_biometric_state_listener(&self,
        listener: Option<Strong<dyn IBiometricStateListener>>) -> Result<(), CallFailure> {
        let binder = listener.as_ref().map(|listener| listener.as_binder());
        self.transact(REGISTER_STATE_LISTENER, |mut data|
            native_binder_failure_sdk::write_strong_binder(&mut data, binder.as_ref()), |_| Ok(()))
    }
    fn add_lockout_reset_callback(&self,
        callback: Option<Strong<dyn IBiometricServiceLockoutResetCallback>>, package: Option<&[u16]>)
        -> Result<(), CallFailure> {
        let binder = callback.as_ref().map(|callback| callback.as_binder());
        self.transact(ADD_LOCKOUT_RESET_CALLBACK, |mut data| {
            native_binder_failure_sdk::write_strong_binder(&mut data, binder.as_ref())?;
            native_binder_failure_sdk::write_string(&mut data, package)
        }, |_| Ok(()))
    }
}

/// Original Stub.asInterface chooses the same locally held service object when possible.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IFingerprintService>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IFingerprintService>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpFingerprintService::from_binder(binder)?)))
}

fn endpoint(code: u32) -> Option<Endpoint> {
    let (method, trace) = match code {
        GET_SENSOR_PROPERTIES => ("getSensorPropertiesInternal", "AIDL::java::IFingerprintService::getSensorPropertiesInternal::server"),
        HAS_ENROLLED => ("hasEnrolledFingerprints", "AIDL::java::IFingerprintService::hasEnrolledFingerprints::server"),
        GET_AUTHENTICATOR_ID => ("getAuthenticatorId", "AIDL::java::IFingerprintService::getAuthenticatorId::server"),
        INVALIDATE => ("invalidateAuthenticatorId", "AIDL::java::IFingerprintService::invalidateAuthenticatorId::server"),
        REGISTER_AUTHENTICATORS => ("registerAuthenticators", "AIDL::java::IFingerprintService::registerAuthenticators::server"),
        ADD_REGISTERED_CALLBACK => ("addAuthenticatorsRegisteredCallback", "AIDL::java::IFingerprintService::addAuthenticatorsRegisteredCallback::server"),
        ADD_LOCKOUT_RESET_CALLBACK => ("addLockoutResetCallback", "AIDL::java::IFingerprintService::addLockoutResetCallback::server"),
        REGISTER_STATE_LISTENER => ("registerBiometricStateListener", "AIDL::java::IFingerprintService::registerBiometricStateListener::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.biometrics.sensors.fingerprint.FingerprintService$FingerprintServiceWrapper",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace) })
}

fn on_transact(service: &dyn IFingerprintService, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result: Result<(), CallbackFailure> = (|| {
        use native_binder_failure_sdk::{enforce_no_data_avail, status_to_callback_failure};
        match code {
            GET_SENSOR_PROPERTIES => {
                let package = native_binder_death::proxy::read_string16(data);
                enforce_no_data_avail(data)?;
                let sensors = service.get_sensor_properties_internal(package.as_deref()).map_err(|error| error.original)?;
                native_binder_death::proxy::write_no_exception(reply).map_err(status_to_callback_failure)?;
                authenticators_callback::write_sensors(reply, sensors.as_deref())
            }
            HAS_ENROLLED => {
                let sensor = native_binder_death::proxy::read_int(data);
                let user = native_binder_death::proxy::read_int(data);
                let package = native_binder_death::proxy::read_string16(data);
                enforce_no_data_avail(data)?;
                let enrolled = service.has_enrolled_fingerprints(sensor, user, package.as_deref()).map_err(|error| error.original)?;
                native_binder_death::proxy::write_no_exception(reply).map_err(status_to_callback_failure)?;
                native_binder_death::proxy::write_int(reply, i32::from(enrolled)).map_err(status_to_callback_failure)
            }
            GET_AUTHENTICATOR_ID => {
                let sensor = native_binder_death::proxy::read_int(data);
                let user = native_binder_death::proxy::read_int(data);
                enforce_no_data_avail(data)?;
                let id = service.get_authenticator_id(sensor, user).map_err(|error| error.original)?;
                native_binder_death::proxy::write_no_exception(reply).map_err(status_to_callback_failure)?;
                native_binder_death::proxy::write_long(reply, id).map_err(status_to_callback_failure)
            }
            INVALIDATE => {
                let sensor = native_binder_death::proxy::read_int(data);
                let user = native_binder_death::proxy::read_int(data);
                let callback = native_binder_death::proxy::read_strong_binder(data)
                    .map(invalidation_callback::from_binder).transpose().map_err(status_to_callback_failure)?;
                enforce_no_data_avail(data)?;
                service.invalidate_authenticator_id(sensor, user, callback).map_err(|error| error.original)?;
                native_binder_death::proxy::write_no_exception(reply).map_err(status_to_callback_failure)
            }
            REGISTER_AUTHENTICATORS => {
                let sensors = authenticators_callback::read_sensors(data)?;
                enforce_no_data_avail(data)?;
                service.register_authenticators(sensors).map_err(|error| error.original)?;
                native_binder_death::proxy::write_no_exception(reply).map_err(status_to_callback_failure)
            }
            ADD_REGISTERED_CALLBACK => {
                let callback = native_binder_death::proxy::read_strong_binder(data)
                    .map(authenticators_callback::from_binder).transpose().map_err(status_to_callback_failure)?;
                enforce_no_data_avail(data)?;
                service.add_authenticators_registered_callback(callback).map_err(|error| error.original)?;
                native_binder_death::proxy::write_no_exception(reply).map_err(status_to_callback_failure)
            }
            REGISTER_STATE_LISTENER => {
                let listener = native_binder_death::proxy::read_strong_binder(data)
                    .map(state_listener::from_binder).transpose().map_err(status_to_callback_failure)?;
                enforce_no_data_avail(data)?;
                service.register_biometric_state_listener(listener).map_err(|error| error.original)?;
                native_binder_death::proxy::write_no_exception(reply).map_err(status_to_callback_failure)
            }
            ADD_LOCKOUT_RESET_CALLBACK => {
                let callback = native_binder_death::proxy::read_strong_binder(data)
                    .map(lockout_reset_callback::from_binder).transpose().map_err(status_to_callback_failure)?;
                let package = native_binder_death::proxy::read_string16(data);
                enforce_no_data_avail(data)?;
                service.add_lockout_reset_callback(callback, package.as_deref())
                    .map_err(|failure| failure.original)?;
                native_binder_death::proxy::write_no_exception(reply).map_err(status_to_callback_failure)
            }
            _ => unreachable!("selected original endpoint"),
        }
    })();
    if let Err(original) = result { return crate::native_biometric_interfaces::recover(&mut dispatch, original, data, reply); }
    dispatch.finish(data, reply);
    Ok(())
}

// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework_binder_dispatch_client::preopen(entry, flags))
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
