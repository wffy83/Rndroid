// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IBiometricService registration and SID query transactions.
//! This contract supplies no sensor registry, strength cache or enrollment authority.
#[cfg(native_framework_libcore)]
use crate::{native_binder_failure_sdk, native_binder_death};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_biometric_interfaces::{CallFailure, authenticator::{self, IBiometricAuthenticator},
    invalidation_callback::{self, IInvalidationCallback}};
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;

const DESCRIPTOR: &str = "android.hardware.biometrics.IBiometricService";
const REGISTER: u32 = FIRST_CALL_TRANSACTION + 6;
const INVALIDATE: u32 = FIRST_CALL_TRANSACTION + 9;
const GET_IDS: u32 = FIRST_CALL_TRANSACTION + 10;
const GET_STRENGTH: u32 = FIRST_CALL_TRANSACTION + 13;

/// Original Binder interface. BiometricService remains the only sensor-list owner.
pub trait IBiometricService: Interface {
    /// Permission, null/strength/duplicate checks and insertion remain in the original owner.
    fn register_authenticator(&self, id: i32, modality: i32, strength: i32,
        authenticator: Option<Strong<dyn IBiometricAuthenticator>>) -> Result<(), CallFailure>;
    /// Original nullable long[] wire representation; the actual service normally returns non-null.
    fn get_authenticator_ids(&self, user: i32) -> Result<Option<Vec<i64>>, CallFailure>;
    /// Original current-strength query on the same registered service sensors.
    fn get_current_strength(&self, sensor: i32) -> Result<i32, CallFailure>;
    /// Original recovery request across the same registered sensor list.
    fn invalidate_authenticator_ids(&self, user: i32, from_sensor: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallFailure>;
}
declare_binder_interface! {
    IBiometricService[DESCRIPTOR] {
        native: BnBiometricService(on_transact), proxy: BpBiometricService {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}
impl IBiometricService for Binder<BnBiometricService> {
    fn register_authenticator(&self, id: i32, modality: i32, strength: i32,
        authenticator: Option<Strong<dyn IBiometricAuthenticator>>) -> Result<(), CallFailure> {
        self.0.register_authenticator(id, modality, strength, authenticator)
    }
    fn get_authenticator_ids(&self, user: i32) -> Result<Option<Vec<i64>>, CallFailure> {
        self.0.get_authenticator_ids(user)
    }
    fn get_current_strength(&self, sensor: i32) -> Result<i32, CallFailure> {
        self.0.get_current_strength(sensor)
    }
    fn invalidate_authenticator_ids(&self, user: i32, sensor: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallFailure> {
        self.0.invalidate_authenticator_ids(user, sensor, callback)
    }
}
impl BpBiometricService {
    fn transact<T>(&self, code: u32,
        write: impl FnOnce(BorrowedParcel<'_>) -> Result<(), CallbackFailure>,
        read: impl FnOnce(&BorrowedParcel<'_>) -> T) -> Result<T, CallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), code, 0, true, write).map_err(CallFailure::from)?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| CallFailure::local(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData, "BiometricService reply is absent"))))?;
        native_binder_failure_sdk::read_exception(parcel.borrowed_ref()).map_err(CallFailure::from)?;
        Ok(read(parcel.borrowed_ref()))
    }
}
impl IBiometricService for BpBiometricService {
    fn invalidate_authenticator_ids(&self, user: i32, sensor: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallFailure> {
        let callback = callback.as_ref().map(|callback| callback.as_binder());
        self.transact(INVALIDATE, |mut data| {
            native_binder_death::proxy::write_int(&mut data, user)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_death::proxy::write_int(&mut data, sensor)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_failure_sdk::write_strong_binder(&mut data, callback.as_ref())
        }, |_| ())
    }
    fn register_authenticator(&self, id: i32, modality: i32, strength: i32,
        authenticator: Option<Strong<dyn IBiometricAuthenticator>>) -> Result<(), CallFailure> {
        let binder = authenticator.as_ref().map(|value| value.as_binder());
        self.transact(REGISTER, |mut data| {
            for value in [id, modality, strength] {
                native_binder_death::proxy::write_int(&mut data, value)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            }
            native_binder_failure_sdk::write_strong_binder(&mut data, binder.as_ref())
        }, |_| ())
    }
    fn get_authenticator_ids(&self, user: i32) -> Result<Option<Vec<i64>>, CallFailure> {
        self.transact(GET_IDS, |mut data| native_binder_death::proxy::write_int(&mut data, user)
            .map_err(native_binder_failure_sdk::status_to_callback_failure),
            crate::native_parcel_owner::value::create_long_array)?
            .map_err(CallFailure::local)
    }
    fn get_current_strength(&self, sensor: i32) -> Result<i32, CallFailure> {
        self.transact(GET_STRENGTH, |mut data| native_binder_death::proxy::write_int(&mut data, sensor)
            .map_err(native_binder_failure_sdk::status_to_callback_failure), native_binder_death::proxy::read_int)
    }
}
/// True local asInterface result, otherwise the original descriptor/proxy transaction.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IBiometricService>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IBiometricService>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpBiometricService::from_binder(binder)?)))
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method, trace) = match code {
        REGISTER => ("registerAuthenticator", "AIDL::java::IBiometricService::registerAuthenticator::server"),
        INVALIDATE => ("invalidateAuthenticatorIds", "AIDL::java::IBiometricService::invalidateAuthenticatorIds::server"),
        GET_IDS => ("getAuthenticatorIds", "AIDL::java::IBiometricService::getAuthenticatorIds::server"),
        GET_STRENGTH => ("getCurrentStrength", "AIDL::java::IBiometricService::getCurrentStrength::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "android.hardware.biometrics.IBiometricService$Stub",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace) })
}
fn on_transact(service: &dyn IBiometricService, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result: Result<(), CallbackFailure> = (|| {
        if code == REGISTER {
            let id = native_binder_death::proxy::read_int(data);
            let modality = native_binder_death::proxy::read_int(data);
            let strength = native_binder_death::proxy::read_int(data);
            let authenticator = native_binder_death::proxy::read_strong_binder(data)
                .map(authenticator::from_binder).transpose()
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_failure_sdk::enforce_no_data_avail(data)?;
            service.register_authenticator(id, modality, strength, authenticator).map_err(|error| error.original)?;
            native_binder_death::proxy::write_no_exception(reply)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        } else if code == INVALIDATE {
            let user = native_binder_death::proxy::read_int(data);
            let sensor = native_binder_death::proxy::read_int(data);
            let callback = native_binder_death::proxy::read_strong_binder(data)
                .map(invalidation_callback::from_binder).transpose()
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_failure_sdk::enforce_no_data_avail(data)?;
            service.invalidate_authenticator_ids(user, sensor, callback).map_err(|error| error.original)?;
            native_binder_death::proxy::write_no_exception(reply)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        } else if code == GET_STRENGTH {
            let sensor = native_binder_death::proxy::read_int(data);
            native_binder_failure_sdk::enforce_no_data_avail(data)?;
            let strength = service.get_current_strength(sensor).map_err(|error| error.original)?;
            native_binder_death::proxy::write_no_exception(reply)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_death::proxy::write_int(reply, strength)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        } else {
            let user = native_binder_death::proxy::read_int(data);
            native_binder_failure_sdk::enforce_no_data_avail(data)?;
            let ids = service.get_authenticator_ids(user).map_err(|error| error.original)?;
            native_binder_death::proxy::write_no_exception(reply)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_death::proxy::write_int(reply, ids.as_ref().map_or(-1, |ids| ids.len() as i32))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            if let Some(ids) = ids { for id in ids {
                native_binder_death::proxy::write_long(reply, id)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            } }
            Ok(())
        }
    })();
    if let Err(original) = result { return crate::native_biometric_interfaces::recover(&mut dispatch, original, data, reply); }
    dispatch.finish(data, reply);
    Ok(())
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry| native_framework_binder_dispatch_client::preopen(entry, flags))
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}

