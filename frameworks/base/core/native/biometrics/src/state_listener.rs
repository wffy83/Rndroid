// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IBiometricStateListener AIDL, with all three declared oneway callbacks.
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

const DESCRIPTOR: &str = "android.hardware.biometrics.IBiometricStateListener";

/// The service owns membership; this object represents one original listener identity.
pub trait IBiometricStateListener: Interface {
    /// Original onStateChanged, transaction 1.
    fn on_state_changed(&self, state: i32) -> Result<(), CallFailure>;
    /// Original onBiometricAction, transaction 2.
    fn on_biometric_action(&self, action: i32) -> Result<(), CallFailure>;
    /// Original onEnrollmentsChanged, transaction 3.
    fn on_enrollments_changed(&self, user: i32, sensor: i32, enrolled: bool) -> Result<(), CallFailure>;
}

declare_binder_interface! {
    IBiometricStateListener[DESCRIPTOR] {
        native: BnBiometricStateListener(on_transact), proxy: BpBiometricStateListener {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}

impl IBiometricStateListener for Binder<BnBiometricStateListener> {
    fn on_state_changed(&self, state: i32) -> Result<(), CallFailure> { self.0.on_state_changed(state) }
    fn on_biometric_action(&self, action: i32) -> Result<(), CallFailure> { self.0.on_biometric_action(action) }
    fn on_enrollments_changed(&self, user: i32, sensor: i32, enrolled: bool) -> Result<(), CallFailure> {
        self.0.on_enrollments_changed(user, sensor, enrolled)
    }
}

impl BpBiometricStateListener {
    fn send(&self, ordinal: u32, values: &[i32]) -> Result<(), CallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION + ordinal,
            FLAG_ONEWAY, false, |mut data| {
                for value in values {
                    native_binder_death::proxy::write_int(&mut data, *value)
                        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                }
                Ok(())
            }).map_err(CallFailure::from)?;
        drop(reply);
        Ok(())
    }
}

impl IBiometricStateListener for BpBiometricStateListener {
    fn on_state_changed(&self, state: i32) -> Result<(), CallFailure> { self.send(0, &[state]) }
    fn on_biometric_action(&self, action: i32) -> Result<(), CallFailure> { self.send(1, &[action]) }
    fn on_enrollments_changed(&self, user: i32, sensor: i32, enrolled: bool) -> Result<(), CallFailure> {
        self.send(2, &[user, sensor, i32::from(enrolled)])
    }
}

/// Preserves the original Stub.asInterface local-object choice and nullable caller handling.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IBiometricStateListener>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IBiometricStateListener>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpBiometricStateListener::from_binder(binder)?)))
}

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method, trace) = match code.checked_sub(FIRST_CALL_TRANSACTION)? {
        0 => ("onStateChanged", "AIDL::java::IBiometricStateListener::onStateChanged::server"),
        1 => ("onBiometricAction", "AIDL::java::IBiometricStateListener::onBiometricAction::server"),
        2 => ("onEnrollmentsChanged", "AIDL::java::IBiometricStateListener::onEnrollmentsChanged::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "android.hardware.biometrics.IBiometricStateListener$Stub",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace) })
}

fn on_transact(listener: &dyn IBiometricStateListener, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result: Result<(), CallbackFailure> = (|| {
        let first = native_binder_death::proxy::read_int(data);
        match code - FIRST_CALL_TRANSACTION {
            0 => {
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                listener.on_state_changed(first).map_err(|failure| failure.original)
            }
            1 => {
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                listener.on_biometric_action(first).map_err(|failure| failure.original)
            }
            2 => {
                let sensor = native_binder_death::proxy::read_int(data);
                let enrolled = native_binder_death::proxy::read_int(data) != 0;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                listener.on_enrollments_changed(first, sensor, enrolled).map_err(|failure| failure.original)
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
