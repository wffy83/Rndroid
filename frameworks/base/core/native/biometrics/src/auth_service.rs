// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IAuthService SID and unfinished-invalidation recovery transactions.
//! AuthService permission and cleared-identity delegation remain in services.
#[cfg(native_framework_libcore)]
use crate::{native_binder_failure_sdk, native_binder_death};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_biometric_interfaces::{CallFailure, invalidation_callback::{self, IInvalidationCallback}};
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;

const DESCRIPTOR: &str = "android.hardware.biometrics.IAuthService";
const INVALIDATE: u32 = FIRST_CALL_TRANSACTION + 8;
const GET_IDS: u32 = FIRST_CALL_TRANSACTION + 9;
/// Same IAuthService held by the Context-created BiometricManager.
pub trait IAuthService: Interface {
    /// Original nullable callback, dereferenced only by its actual downstream consumer.
    fn invalidate_authenticator_ids(&self, user: i32, from_sensor: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallFailure>;
    /// Original nullable long[]; null is not an empty SID list.
    fn get_authenticator_ids(&self, user: i32) -> Result<Option<Vec<i64>>, CallFailure>;
}
declare_binder_interface! {
    IAuthService[DESCRIPTOR] {
        native: BnAuthService(on_transact), proxy: BpAuthService {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}
impl IAuthService for Binder<BnAuthService> {
    fn invalidate_authenticator_ids(&self, user: i32, sensor: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallFailure> {
        self.0.invalidate_authenticator_ids(user, sensor, callback)
    }
    fn get_authenticator_ids(&self, user: i32) -> Result<Option<Vec<i64>>, CallFailure> {
        self.0.get_authenticator_ids(user)
    }
}
impl BpAuthService {
    fn transact<T>(&self, code: u32, write: impl FnOnce(BorrowedParcel<'_>)
        -> Result<(), CallbackFailure>, read: impl FnOnce(&BorrowedParcel<'_>) -> T)
        -> Result<T, CallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), code, 0, true, write).map_err(CallFailure::from)?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| CallFailure::local(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData, "AuthService reply is absent"))))?;
        native_binder_failure_sdk::read_exception(parcel.borrowed_ref()).map_err(CallFailure::from)?;
        Ok(read(parcel.borrowed_ref()))
    }
}
impl IAuthService for BpAuthService {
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
    fn get_authenticator_ids(&self, user: i32) -> Result<Option<Vec<i64>>, CallFailure> {
        self.transact(GET_IDS, |mut data| native_binder_death::proxy::write_int(&mut data, user)
            .map_err(native_binder_failure_sdk::status_to_callback_failure),
            crate::native_parcel_owner::value::create_long_array)?
            .map_err(CallFailure::local)
    }
}
/// True local asInterface result; no new manager or service lookup.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IAuthService>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IAuthService>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpAuthService::from_binder(binder)?)))
}
fn endpoint(code: u32) -> Option<Endpoint> {
    let (method, trace) = match code {
        INVALIDATE => ("invalidateAuthenticatorIds", "AIDL::java::IAuthService::invalidateAuthenticatorIds::server"),
        GET_IDS => ("getAuthenticatorIds", "AIDL::java::IAuthService::getAuthenticatorIds::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.biometrics.AuthService$AuthServiceImpl",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace) })
}
fn on_transact(service: &dyn IAuthService, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result: Result<(), CallbackFailure> = (|| {
        let user = native_binder_death::proxy::read_int(data);
        if code == INVALIDATE {
            let sensor = native_binder_death::proxy::read_int(data);
            let callback = native_binder_death::proxy::read_strong_binder(data)
                .map(invalidation_callback::from_binder).transpose()
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_failure_sdk::enforce_no_data_avail(data)?;
            service.invalidate_authenticator_ids(user, sensor, callback).map_err(|error| error.original)?;
            native_binder_death::proxy::write_no_exception(reply)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        } else {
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
