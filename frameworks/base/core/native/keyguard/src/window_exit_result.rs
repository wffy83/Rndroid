// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IOnKeyguardExitResult is the original app callback used by IWindowManager.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
use crate::native_keyguard_client::KeyguardCallFailure;
use binder::{binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY, Proxy, TransactionCode},
    declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_utf16::EncodeUtf16 as _;

const DESCRIPTOR: &str = "android.view.IOnKeyguardExitResult";

/// Original KeyguardManager exit result Binder. WMS forwards the actual boolean.
pub trait IOnKeyguardExitResult: Interface {
    /// Original oneway transaction for the client result.
    fn on_keyguard_exit_result(&self, success: bool) -> Result<(), KeyguardCallFailure>;
}

declare_binder_interface! {
    IOnKeyguardExitResult[DESCRIPTOR] {
        native: BnOnKeyguardExitResult(on_transact), proxy: BpOnKeyguardExitResult {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}

impl IOnKeyguardExitResult for Binder<BnOnKeyguardExitResult> {
    fn on_keyguard_exit_result(&self, success: bool) -> Result<(), KeyguardCallFailure> {
        self.0.on_keyguard_exit_result(success)
    }
}

impl IOnKeyguardExitResult for BpOnKeyguardExitResult {
    fn on_keyguard_exit_result(&self, success: bool) -> Result<(), KeyguardCallFailure> {
        use native_binder_failure_sdk as wire;
        wire::transact_with_descriptor(&self.binder, &DESCRIPTOR.to_utf16_vec(),
            FIRST_CALL_TRANSACTION, FLAG_ONEWAY, false,
            |mut data| wire::write_int(&mut data, i32::from(success)))?;
        Ok(())
    }
}

/// Original Stub.asInterface returns the same local object when it is available.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IOnKeyguardExitResult>> {
    if !binder.is_remote() {
        if let Ok(callback) = binder.clone().into_interface::<dyn IOnKeyguardExitResult>() {
            return Ok(callback);
        }
    }
    Ok(Strong::new(Box::new(BpOnKeyguardExitResult::from_binder(binder)?)))
}

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    (code == FIRST_CALL_TRANSACTION).then_some(Endpoint {
        binder_class: "android.app.KeyguardManager$1", method_name: "onKeyguardExitResult",
        transaction_code: FIRST_CALL_TRANSACTION as i32,
        trace_name: Some("AIDL::java::IOnKeyguardExitResult::onKeyguardExitResult::server"),
    })
}

fn on_transact(callback: &dyn IOnKeyguardExitResult, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(endpoint)?;
    let success = native_binder_death::proxy::read_int(data) != 0;
    let result = native_binder_failure_sdk::enforce_no_data_avail(data).and_then(|()|
        callback.on_keyguard_exit_result(success).map_err(|failure| failure.failure));
    if let Err(failure) = result { return crate::native_keyguard_client::recover_failure(&mut dispatch, failure, data, reply); }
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
