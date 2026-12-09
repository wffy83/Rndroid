// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IUdfpsRefreshRateRequestCallback. The actual DisplayModeDirector
//! observer remains the receiver; this module only supplies its Binder protocol.
#![allow(non_snake_case)] // Generated Java AIDL method names.
use binder::binder_impl::{Binder, BorrowedParcel, Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use native_iudfps_refresh_rate_callback_aidl::aidl::android::hardware::fingerprint::IUdfpsRefreshRateRequestCallback as wire;

/// Same original three callbacks, using the owning observer's actual failure.
pub trait IUdfpsRefreshRateRequestCallback: Interface {
    /// Original onRequestEnabled.
    fn on_request_enabled(&self, display: i32) -> Result<(), CallbackFailure>;
    /// Original onRequestDisabled.
    fn on_request_disabled(&self, display: i32) -> Result<(), CallbackFailure>;
    /// Original onAuthenticationPossible.
    fn on_authentication_possible(&self, display: i32, possible: bool) -> Result<(), CallbackFailure>;
}
declare_binder_interface! {
    IUdfpsRefreshRateRequestCallback[wire::DESCRIPTOR] {
        native: BnUdfpsRefreshRateRequestCallback(on_transact), proxy: BpUdfpsRefreshRateRequestCallback {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}
impl IUdfpsRefreshRateRequestCallback for Binder<BnUdfpsRefreshRateRequestCallback> {
    fn on_request_enabled(&self, display: i32) -> Result<(), CallbackFailure> {
        self.0.on_request_enabled(display)
    }
    fn on_request_disabled(&self, display: i32) -> Result<(), CallbackFailure> {
        self.0.on_request_disabled(display)
    }
    fn on_authentication_possible(&self, display: i32, possible: bool) -> Result<(), CallbackFailure> {
        self.0.on_authentication_possible(display, possible)
    }
}
impl IUdfpsRefreshRateRequestCallback for BpUdfpsRefreshRateRequestCallback {
    fn on_request_enabled(&self, display: i32) -> Result<(), CallbackFailure> {
        wire::proxy::onRequestEnabled(&self.binder, display).map_err(|failure| failure.failure)
    }
    fn on_request_disabled(&self, display: i32) -> Result<(), CallbackFailure> {
        wire::proxy::onRequestDisabled(&self.binder, display).map_err(|failure| failure.failure)
    }
    fn on_authentication_possible(&self, display: i32, possible: bool) -> Result<(), CallbackFailure> {
        wire::proxy::onAuthenticationPossible(&self.binder, display, possible).map_err(|failure| failure.failure)
    }
}
struct Receiver<'a>(&'a dyn IUdfpsRefreshRateRequestCallback);
impl wire::IUdfpsRefreshRateRequestCallback for Receiver<'_> {
    fn onRequestEnabled(&self, display: i32) -> Result<(), CallbackFailure> {
        self.0.on_request_enabled(display)
    }
    fn onRequestDisabled(&self, display: i32) -> Result<(), CallbackFailure> {
        self.0.on_request_disabled(display)
    }
    fn onAuthenticationPossible(&self, display: i32, possible: bool) -> Result<(), CallbackFailure> {
        self.0.on_authentication_possible(display, possible)
    }
}
/// Retains an actual local interface, otherwise the original remote projection.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IUdfpsRefreshRateRequestCallback>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IUdfpsRefreshRateRequestCallback>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpUdfpsRefreshRateRequestCallback::from_binder(binder)?)))
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let method = wire::methods().into_iter().find(|method| method.code == code)?;
    // SAFETY: these are the generated original AST's static UTF-8 literals.
    let (name, trace) = unsafe {
        (std::str::from_utf8_unchecked(std::slice::from_raw_parts(method.name.data, method.name.length)),
         std::str::from_utf8_unchecked(std::slice::from_raw_parts(method.trace.data, method.trace.length)))
    };
    Some(Endpoint { binder_class: "android.hardware.fingerprint.IUdfpsRefreshRateRequestCallback$Stub",
        method_name: name, transaction_code: code as i32, trace_name: Some(trace) })
}
fn on_transact(service: &dyn IUdfpsRefreshRateRequestCallback, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    match wire::on_transact(&Receiver(service), code, data, reply) {
        Ok(true) => { dispatch.finish(data, reply); Ok(()) },
        Ok(false) => Err(StatusCode::UNKNOWN_TRANSACTION),
        Err(original) => crate::native_biometric_interfaces::recover(&mut dispatch, original, data, reply),
    }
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
