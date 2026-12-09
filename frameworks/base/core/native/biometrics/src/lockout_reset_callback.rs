// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original oneway IBiometricServiceLockoutResetCallback Binder contract.
//! Wakelock and Handler work remain in FingerprintManager/LockoutResetDispatcher.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_biometric_interfaces::CallFailure;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
    Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use crate::native_remote_callback::IRemoteCallback;

const DESCRIPTOR: &str = "android.hardware.biometrics.IBiometricServiceLockoutResetCallback";

/// One original callback identity, with the service's nullable acknowledgement Binder.
pub trait IBiometricServiceLockoutResetCallback: Interface {
    /// Original onLockoutReset; its finally sends a result to this same serverCallback.
    fn on_lockout_reset(&self, sensor: i32, server: Option<Strong<dyn IRemoteCallback>>)
        -> Result<(), CallFailure>;
}
declare_binder_interface! {
    IBiometricServiceLockoutResetCallback[DESCRIPTOR] {
        native: BnBiometricServiceLockoutResetCallback(on_transact),
        proxy: BpBiometricServiceLockoutResetCallback {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}
impl IBiometricServiceLockoutResetCallback for Binder<BnBiometricServiceLockoutResetCallback> {
    fn on_lockout_reset(&self, sensor: i32, server: Option<Strong<dyn IRemoteCallback>>)
        -> Result<(), CallFailure> {
        self.0.on_lockout_reset(sensor, server)
    }
}
impl IBiometricServiceLockoutResetCallback for BpBiometricServiceLockoutResetCallback {
    fn on_lockout_reset(&self, sensor: i32, server: Option<Strong<dyn IRemoteCallback>>)
        -> Result<(), CallFailure> {
        let server = server.as_ref().map(|server| server.as_binder());
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION,
            FLAG_ONEWAY, false, |mut data| {
                native_binder_failure_sdk::write_int(&mut data, sensor)?;
                native_binder_failure_sdk::write_strong_binder(&mut data, server.as_ref())
            }).map_err(CallFailure::from)?;
        drop(reply);
        Ok(())
    }
}
/// Stub.asInterface preserves a local object rather than forcing a local RPC.
pub fn from_binder(binder: SpIBinder)
    -> binder::Result<Strong<dyn IBiometricServiceLockoutResetCallback>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IBiometricServiceLockoutResetCallback>() {
            return Ok(local);
        }
    }
    Ok(Strong::new(Box::new(BpBiometricServiceLockoutResetCallback::from_binder(binder)?)))
}
fn endpoint() -> Endpoint {
    Endpoint { binder_class: "android.hardware.biometrics.IBiometricServiceLockoutResetCallback$Stub",
        method_name: "onLockoutReset", transaction_code: FIRST_CALL_TRANSACTION as i32,
        trace_name: Some("AIDL::java::IBiometricServiceLockoutResetCallback::onLockoutReset::server") }
}
fn on_transact(callback: &dyn IBiometricServiceLockoutResetCallback, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if code != FIRST_CALL_TRANSACTION { return Err(StatusCode::UNKNOWN_TRANSACTION); }
    let mut dispatch = Transaction::enter(endpoint())?;
    let result: Result<(), CallbackFailure> = (|| {
        let sensor = native_binder_death::proxy::read_int(data);
        let server = native_binder_death::proxy::read_strong_binder(data)
            .map(crate::native_remote_callback::from_binder).transpose()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        native_binder_failure_sdk::enforce_no_data_avail(data)?;
        callback.on_lockout_reset(sensor, server).map_err(|failure| failure.original)
    })();
    if let Err(original) = result { return crate::native_biometric_interfaces::recover(&mut dispatch, original, data, reply); }
    dispatch.finish(data, reply);
    Ok(())
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    if code == FIRST_CALL_TRANSACTION {
        native_framework_binder_dispatch_client::preopen(endpoint(), flags)
    } else { std::ptr::null_mut() }
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
