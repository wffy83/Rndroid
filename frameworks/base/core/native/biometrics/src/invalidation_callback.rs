// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original synchronous IInvalidationCallback. Binder/Parcel dispatch and failure
//! ownership remain in Framework; each service owns its original callback body.
#[cfg(native_framework_libcore)]
use crate::{native_binder_failure_sdk, native_binder_death};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_biometric_interfaces::CallFailure;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;

const DESCRIPTOR: &str = "android.hardware.biometrics.IInvalidationCallback";
const COMPLETED: u32 = FIRST_CALL_TRANSACTION;
/// Original callback object; completion is not a transport acknowledgement.
pub trait IInvalidationCallback: Interface {
    /// Original onCompleted, preserving the concrete object's partial commits.
    fn on_completed(&self) -> Result<(), CallFailure>;
}
declare_binder_interface! {
    IInvalidationCallback[DESCRIPTOR] {
        native: BnInvalidationCallback(on_transact), proxy: BpInvalidationCallback {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}
impl IInvalidationCallback for Binder<BnInvalidationCallback> {
    fn on_completed(&self) -> Result<(), CallFailure> { self.0.on_completed() }
}
impl IInvalidationCallback for BpInvalidationCallback {
    fn on_completed(&self) -> Result<(), CallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), COMPLETED, 0, true, |_| Ok(()))
            .map_err(CallFailure::from)?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| CallFailure::local(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData, "IInvalidationCallback reply is absent"))))?;
        native_binder_failure_sdk::read_exception(parcel.borrowed_ref()).map_err(CallFailure::from)
    }
}
/// Original Stub.asInterface uses the same locally held callback before a proxy.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IInvalidationCallback>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IInvalidationCallback>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpInvalidationCallback::from_binder(binder)?)))
}
fn endpoint(code: u32) -> Option<Endpoint> {
    (code == COMPLETED).then_some(Endpoint {
        binder_class: "android.hardware.biometrics.IInvalidationCallback$Stub",
        method_name: "onCompleted", transaction_code: code as i32,
        trace_name: Some("AIDL::java::IInvalidationCallback::onCompleted::server"),
    })
}
fn on_transact(callback: &dyn IInvalidationCallback, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result: Result<(), CallbackFailure> = (|| {
        // The original no-argument Java Stub has no enforceNoDataAvail call.
        callback.on_completed().map_err(|error| error.original)?;
        native_binder_death::proxy::write_no_exception(reply)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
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
