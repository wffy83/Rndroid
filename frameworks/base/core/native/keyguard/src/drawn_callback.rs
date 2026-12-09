// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IKeyguardDrawnCallback, oneway callback.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_keyguard_client::KeyguardCallFailure;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
    Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
const DESCRIPTOR: &str = "com.android.internal.policy.IKeyguardDrawnCallback";
/// Same constructor-created callback object, not a callback registry.
pub trait IKeyguardDrawnCallback: Interface {
    /// Original onDrawn, transaction 1.
    fn on_drawn(&self) -> Result<(), KeyguardCallFailure>;
}
declare_binder_interface! {
    IKeyguardDrawnCallback[DESCRIPTOR] {
        native: BnKeyguardDrawnCallback(on_transact), proxy: BpKeyguardDrawnCallback {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}
impl IKeyguardDrawnCallback for Binder<BnKeyguardDrawnCallback> {
    fn on_drawn(&self) -> Result<(), KeyguardCallFailure> { self.0.on_drawn() }
}
impl IKeyguardDrawnCallback for BpKeyguardDrawnCallback {
    fn on_drawn(&self) -> Result<(), KeyguardCallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION,
            FLAG_ONEWAY, false, |_data| {

            Ok(())
        }).map_err(KeyguardCallFailure::from)?;
        drop(reply); Ok(())
    }
}
/// Original Stub.asInterface does not replace a true local callback with a proxy.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IKeyguardDrawnCallback>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IKeyguardDrawnCallback>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpKeyguardDrawnCallback::from_binder(binder)?)))
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method, trace_name) = match code.checked_sub(FIRST_CALL_TRANSACTION)? {
        0 => ("onDrawn", "AIDL::java::IKeyguardDrawnCallback::onDrawn::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.policy.keyguard.KeyguardServiceDelegate$KeyguardShowDelegate", method_name: method,
        transaction_code: code as i32, trace_name: Some(trace_name) })
}
fn on_transact(callback: &dyn IKeyguardDrawnCallback, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result: Result<(), CallbackFailure> = (|| {
        match code - FIRST_CALL_TRANSACTION {
            0 => {

                // No arguments: original Java Stub has no EOF check.
                callback.on_drawn().map_err(|error| error.failure)?;
                Ok(())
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
