// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IKeyguardStateCallback, synchronous state callbacks.
#[cfg(native_framework_libcore)]
use crate::{native_binder_failure_sdk, native_binder_death};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_keyguard_client::KeyguardCallFailure;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION,
    Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
const DESCRIPTOR: &str = "com.android.internal.policy.IKeyguardStateCallback";
/// Same constructor-created callback object, not a callback registry.
pub trait IKeyguardStateCallback: Interface {
    /// Original onShowingStateChanged, transaction 1.
    fn on_showing_state_changed(&self, showing: bool, user: i32) -> Result<(), KeyguardCallFailure>;
    /// Original onSimSecureStateChanged, transaction 2.
    fn on_sim_secure_state_changed(&self, secure: bool) -> Result<(), KeyguardCallFailure>;
    /// Original onInputRestrictedStateChanged, transaction 3.
    fn on_input_restricted_state_changed(&self, restricted: bool) -> Result<(), KeyguardCallFailure>;
    /// Original onTrustedChanged, transaction 4.
    fn on_trusted_changed(&self, trusted: bool) -> Result<(), KeyguardCallFailure>;
}
declare_binder_interface! {
    IKeyguardStateCallback[DESCRIPTOR] {
        native: BnKeyguardStateCallback(on_transact), proxy: BpKeyguardStateCallback {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}
impl IKeyguardStateCallback for Binder<BnKeyguardStateCallback> {
    fn on_showing_state_changed(&self, showing: bool, user: i32) -> Result<(), KeyguardCallFailure> { self.0.on_showing_state_changed(showing, user) }
    fn on_sim_secure_state_changed(&self, secure: bool) -> Result<(), KeyguardCallFailure> { self.0.on_sim_secure_state_changed(secure) }
    fn on_input_restricted_state_changed(&self, restricted: bool) -> Result<(), KeyguardCallFailure> { self.0.on_input_restricted_state_changed(restricted) }
    fn on_trusted_changed(&self, trusted: bool) -> Result<(), KeyguardCallFailure> { self.0.on_trusted_changed(trusted) }
}
impl IKeyguardStateCallback for BpKeyguardStateCallback {
    fn on_showing_state_changed(&self, showing: bool, user: i32) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION,
            0, true, |mut data| {
            native_binder_death::proxy::write_int(&mut data, i32::from(showing))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_death::proxy::write_int(&mut data, user)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| KeyguardCallFailure::local(
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "Keyguard callback synchronous reply was omitted"))))?;
        native_binder_failure_sdk::read_exception(parcel.borrowed_ref())
            .map_err(KeyguardCallFailure::from)
    }
    fn on_sim_secure_state_changed(&self, secure: bool) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 1,
            0, true, |mut data| {
            native_binder_death::proxy::write_int(&mut data, i32::from(secure))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| KeyguardCallFailure::local(
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "Keyguard callback synchronous reply was omitted"))))?;
        native_binder_failure_sdk::read_exception(parcel.borrowed_ref())
            .map_err(KeyguardCallFailure::from)
    }
    fn on_input_restricted_state_changed(&self, restricted: bool) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 2,
            0, true, |mut data| {
            native_binder_death::proxy::write_int(&mut data, i32::from(restricted))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| KeyguardCallFailure::local(
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "Keyguard callback synchronous reply was omitted"))))?;
        native_binder_failure_sdk::read_exception(parcel.borrowed_ref())
            .map_err(KeyguardCallFailure::from)
    }
    fn on_trusted_changed(&self, trusted: bool) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + 3,
            0, true, |mut data| {
            native_binder_death::proxy::write_int(&mut data, i32::from(trusted))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| KeyguardCallFailure::local(
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "Keyguard callback synchronous reply was omitted"))))?;
        native_binder_failure_sdk::read_exception(parcel.borrowed_ref())
            .map_err(KeyguardCallFailure::from)
    }
}
/// Original Stub.asInterface does not replace a true local callback with a proxy.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IKeyguardStateCallback>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IKeyguardStateCallback>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpKeyguardStateCallback::from_binder(binder)?)))
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method, trace_name) = match code.checked_sub(FIRST_CALL_TRANSACTION)? {
        0 => ("onShowingStateChanged", "AIDL::java::IKeyguardStateCallback::onShowingStateChanged::server"),
        1 => ("onSimSecureStateChanged", "AIDL::java::IKeyguardStateCallback::onSimSecureStateChanged::server"),
        2 => ("onInputRestrictedStateChanged", "AIDL::java::IKeyguardStateCallback::onInputRestrictedStateChanged::server"),
        3 => ("onTrustedChanged", "AIDL::java::IKeyguardStateCallback::onTrustedChanged::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.policy.keyguard.KeyguardStateMonitor", method_name: method,
        transaction_code: code as i32, trace_name: Some(trace_name) })
}
fn on_transact(callback: &dyn IKeyguardStateCallback, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result: Result<(), CallbackFailure> = (|| {
        match code - FIRST_CALL_TRANSACTION {
            0 => {
                let showing = native_binder_death::proxy::read_int(data) != 0;
                let user = native_binder_death::proxy::read_int(data);
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                callback.on_showing_state_changed(showing, user).map_err(|error| error.failure)?;
                native_binder_death::proxy::write_no_exception(reply)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)
            }
            1 => {
                let secure = native_binder_death::proxy::read_int(data) != 0;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                callback.on_sim_secure_state_changed(secure).map_err(|error| error.failure)?;
                native_binder_death::proxy::write_no_exception(reply)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)
            }
            2 => {
                let restricted = native_binder_death::proxy::read_int(data) != 0;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                callback.on_input_restricted_state_changed(restricted).map_err(|error| error.failure)?;
                native_binder_death::proxy::write_no_exception(reply)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)
            }
            3 => {
                let trusted = native_binder_death::proxy::read_int(data) != 0;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                callback.on_trusted_changed(trusted).map_err(|error| error.failure)?;
                native_binder_death::proxy::write_no_exception(reply)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)
            }
            _ => unreachable!("original endpoint already selected"),
        }
    })();
    if let Err(failure) = result { return crate::native_keyguard_client::recover_failure(&mut dispatch, failure, data, reply); }
    dispatch.finish(data, reply); Ok(())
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
