// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IBiometricAuthenticator selected enrollment and authenticator-ID transactions.
//! FingerprintAuthenticator remains in its original system-service owner, not here.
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

const DESCRIPTOR: &str = "android.hardware.biometrics.IBiometricAuthenticator";
const HAS_ENROLLED: u32 = FIRST_CALL_TRANSACTION + 7;
const INVALIDATE: u32 = FIRST_CALL_TRANSACTION + 9;
const GET_ID: u32 = FIRST_CALL_TRANSACTION + 10;

/// The same authenticator registered with BiometricService, including Binder identity.
pub trait IBiometricAuthenticator: Interface {
    /// Original hasEnrolledTemplates, with nullable operation package.
    fn has_enrolled_templates(&self, user: i32, package: Option<&[u16]>) -> Result<bool, CallFailure>;
    /// Original getAuthenticatorId is evaluated even after hasEnrolledTemplates returned false.
    fn get_authenticator_id(&self, user: i32) -> Result<i64, CallFailure>;
    /// Original invalidation callback is nullable on the Binder wire.
    fn invalidate_authenticator_id(&self, user: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallFailure>;
}
declare_binder_interface! {
    IBiometricAuthenticator[DESCRIPTOR] {
        native: BnBiometricAuthenticator(on_transact), proxy: BpBiometricAuthenticator {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}
impl IBiometricAuthenticator for Binder<BnBiometricAuthenticator> {
    fn has_enrolled_templates(&self, user: i32, package: Option<&[u16]>) -> Result<bool, CallFailure> {
        self.0.has_enrolled_templates(user, package)
    }
    fn get_authenticator_id(&self, user: i32) -> Result<i64, CallFailure> {
        self.0.get_authenticator_id(user)
    }
    fn invalidate_authenticator_id(&self, user: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallFailure> {
        self.0.invalidate_authenticator_id(user, callback)
    }
}
impl BpBiometricAuthenticator {
    fn query<T>(&self, code: u32, user: i32, package: Option<Option<&[u16]>>,
        read: impl FnOnce(&BorrowedParcel<'_>) -> T) -> Result<T, CallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), code, 0, true, |mut data| {
                native_binder_death::proxy::write_int(&mut data, user)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                if let Some(package) = package {
                    native_binder_death::proxy::write_string16(&mut data, package)
                        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                }
                Ok(())
            }).map_err(CallFailure::from)?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| CallFailure::local(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData, "BiometricAuthenticator reply is absent"))))?;
        native_binder_failure_sdk::read_exception(parcel.borrowed_ref()).map_err(CallFailure::from)?;
        Ok(read(parcel.borrowed_ref()))
    }
}
impl IBiometricAuthenticator for BpBiometricAuthenticator {
    fn has_enrolled_templates(&self, user: i32, package: Option<&[u16]>) -> Result<bool, CallFailure> {
        self.query(HAS_ENROLLED, user, Some(package), |reply| native_binder_death::proxy::read_int(reply) != 0)
    }
    fn get_authenticator_id(&self, user: i32) -> Result<i64, CallFailure> {
        self.query(GET_ID, user, None, native_binder_death::proxy::read_long)
    }
    fn invalidate_authenticator_id(&self, user: i32,
        callback: Option<Strong<dyn IInvalidationCallback>>) -> Result<(), CallFailure> {
        let callback = callback.as_ref().map(|callback| callback.as_binder());
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), INVALIDATE, 0, true, |mut data| {
                native_binder_death::proxy::write_int(&mut data, user)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                native_binder_failure_sdk::write_strong_binder(&mut data, callback.as_ref())
            }).map_err(CallFailure::from)?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| CallFailure::local(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData, "BiometricAuthenticator reply is absent"))))?;
        native_binder_failure_sdk::read_exception(parcel.borrowed_ref()).map_err(CallFailure::from)
    }
}
/// Original asInterface chooses the locally retained implementation before a remote proxy.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IBiometricAuthenticator>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IBiometricAuthenticator>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpBiometricAuthenticator::from_binder(binder)?)))
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method, trace) = match code {
        HAS_ENROLLED => ("hasEnrolledTemplates", "AIDL::java::IBiometricAuthenticator::hasEnrolledTemplates::server"),
        GET_ID => ("getAuthenticatorId", "AIDL::java::IBiometricAuthenticator::getAuthenticatorId::server"),
        INVALIDATE => ("invalidateAuthenticatorId", "AIDL::java::IBiometricAuthenticator::invalidateAuthenticatorId::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "android.hardware.biometrics.IBiometricAuthenticator$Stub",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace) })
}
fn on_transact(authenticator: &dyn IBiometricAuthenticator, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result: Result<(), CallbackFailure> = (|| {
        let user = native_binder_death::proxy::read_int(data);
        if code == HAS_ENROLLED {
            let package = native_binder_death::proxy::read_string16(data);
            native_binder_failure_sdk::enforce_no_data_avail(data)?;
            let result = authenticator.has_enrolled_templates(user, package.as_deref()).map_err(|error| error.original)?;
            native_binder_death::proxy::write_no_exception(reply)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_death::proxy::write_int(reply, i32::from(result))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        } else if code == INVALIDATE {
            let callback = native_binder_death::proxy::read_strong_binder(data)
                .map(invalidation_callback::from_binder).transpose()
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_failure_sdk::enforce_no_data_avail(data)?;
            authenticator.invalidate_authenticator_id(user, callback).map_err(|error| error.original)?;
            native_binder_death::proxy::write_no_exception(reply)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        } else {
            native_binder_failure_sdk::enforce_no_data_avail(data)?;
            let result = authenticator.get_authenticator_id(user).map_err(|error| error.original)?;
            native_binder_death::proxy::write_no_exception(reply)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_death::proxy::write_long(reply, result)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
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
