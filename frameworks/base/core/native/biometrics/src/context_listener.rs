// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IBiometricContextListener oneway fold/display callbacks.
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
const DESCRIPTOR: &str = "android.hardware.biometrics.IBiometricContextListener";

/// The original secondary SysUI communication channel; no biometric state lives here.
pub trait IBiometricContextListener: Interface {
    /// Original onFoldChanged; enum integers are not rejected by the AIDL reader.
    fn on_fold_changed(&self, state: i32) -> Result<(), CallFailure>;
    /// Original onDisplayStateChanged.
    fn on_display_state_changed(&self, state: i32) -> Result<(), CallFailure>;
}
declare_binder_interface! {
    IBiometricContextListener[DESCRIPTOR] {
        native: BnBiometricContextListener(on_transact), proxy: BpBiometricContextListener {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}
impl IBiometricContextListener for Binder<BnBiometricContextListener> {
    fn on_fold_changed(&self, state: i32) -> Result<(), CallFailure> { self.0.on_fold_changed(state) }
    fn on_display_state_changed(&self, state: i32) -> Result<(), CallFailure> {
        self.0.on_display_state_changed(state)
    }
}
impl BpBiometricContextListener {
    fn send(&self, code: u32, state: i32) -> Result<(), CallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), code, FLAG_ONEWAY, false,
            |mut data| native_binder_death::proxy::write_int(&mut data, state)
                .map_err(native_binder_failure_sdk::status_to_callback_failure))
            .map_err(CallFailure::from)?;
        drop(reply);
        Ok(())
    }
}
impl IBiometricContextListener for BpBiometricContextListener {
    fn on_fold_changed(&self, state: i32) -> Result<(), CallFailure> {
        self.send(FIRST_CALL_TRANSACTION, state)
    }
    fn on_display_state_changed(&self, state: i32) -> Result<(), CallFailure> {
        self.send(FIRST_CALL_TRANSACTION + 1, state)
    }
}
/// Original true-local asInterface, otherwise the declared remote proxy.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IBiometricContextListener>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IBiometricContextListener>() {
            return Ok(local);
        }
    }
    Ok(Strong::new(Box::new(BpBiometricContextListener::from_binder(binder)?)))
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let method = match code {
        FIRST_CALL_TRANSACTION => "onFoldChanged",
        value if value == FIRST_CALL_TRANSACTION + 1 => "onDisplayStateChanged",
        _ => return None,
    };
    Some(Endpoint { binder_class: "android.hardware.biometrics.IBiometricContextListener$Stub",
        method_name: method, transaction_code: code as i32, trace_name: Some(match method {
            "onFoldChanged" => "AIDL::java::IBiometricContextListener::onFoldChanged::server",
            _ => "AIDL::java::IBiometricContextListener::onDisplayStateChanged::server",
        }) })
}
fn on_transact(listener: &dyn IBiometricContextListener, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result: Result<(), CallbackFailure> = (|| {
        let state = native_binder_death::proxy::read_int(data);
        native_binder_failure_sdk::enforce_no_data_avail(data)?;
        if code == FIRST_CALL_TRANSACTION { listener.on_fold_changed(state) }
            else { listener.on_display_state_changed(state) }.map_err(|failure| failure.original)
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
