// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IOnBackInvokedCallback.Stub.asInterface and the actual forwarded onBackInvoked.
//! No callback-wrapper producer is substituted for the IME-side original owner.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::ForwardedCallback;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION,
    FLAG_ONEWAY, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
use native_handler_runtime::CallbackFailure;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use std::sync::Arc;

const DESCRIPTOR: &str = "android.window.IOnBackInvokedCallback";
const ON_BACK_INVOKED: u32 = FIRST_CALL_TRANSACTION + 3;
/// Original Binder interface identity for the selected forwarded callback.
/// Visibility is required by Binder's native/proxy macro, not an APP Rust ABI.
pub trait IOnBackInvokedCallback: Interface {
    /// Original oneway onBackInvoked, retaining its actual Binder failure.
    fn on_back_invoked(&self) -> binder::Result<()>;
}
declare_binder_interface! {
    IOnBackInvokedCallback[DESCRIPTOR] {
        native: BnOnBackInvokedCallback(on_transact), proxy: BpOnBackInvokedCallback {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IOnBackInvokedCallback for Binder<BnOnBackInvokedCallback> {
    fn on_back_invoked(&self) -> binder::Result<()> { self.0.on_back_invoked() }
}
impl IOnBackInvokedCallback for BpOnBackInvokedCallback {
    fn on_back_invoked(&self) -> binder::Result<()> {
        invoke_remote(&self.binder)
    }
}

fn invoke_remote(binder: &SpIBinder) -> binder::Result<()> {
    let _reply = native_binder_death::proxy::transact_with_descriptor_typed(
        binder, &DESCRIPTOR.to_utf16_vec(), ON_BACK_INVOKED, FLAG_ONEWAY, false, |_| Ok(()))?;
    Ok(())
}

struct RemoteBackCallback(SpIBinder);
impl Interface for RemoteBackCallback {
    fn as_binder(&self) -> SpIBinder { self.0.clone() }
}
impl IOnBackInvokedCallback for RemoteBackCallback {
    fn on_back_invoked(&self) -> binder::Result<()> { invoke_remote(&self.0) }
}
struct Callback(Strong<dyn IOnBackInvokedCallback>);
impl ForwardedCallback for Callback {
    fn on_back_invoked(&self) -> Result<(), CallbackFailure> {
        self.0.on_back_invoked().map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
}
pub(super) fn from_binder(binder: SpIBinder)
    -> Result<Arc<dyn ForwardedCallback>, CallbackFailure> {
    Ok(Arc::new(Callback(interface_from_binder(binder)?)))
}

/// Original Stub.asInterface for the same on-back callback Binder. The proxy
/// retains the original Binder; local interface identity is not rewrapped.
pub fn interface_from_binder(binder: SpIBinder)
    -> Result<Strong<dyn IOnBackInvokedCallback>, CallbackFailure> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IOnBackInvokedCallback>() {
            return Ok(local);
        }
    }
    Ok(Strong::new(Box::new(RemoteBackCallback(binder))))
}
// The selected ordinary callback takes onBackInvoked; an animation Binder uses its own dispatch.
fn on_transact(callback: &dyn IOnBackInvokedCallback, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result = crate::native_parcel_owner::enforce_no_data_avail(data)
        .map_err(native_binder_failure_sdk::callback_failure_to_status)
        .and_then(|()| callback.on_back_invoked());
    let result = match result {
        Ok(()) => Ok(()),
        Err(error) => {
            let failure = native_binder_failure_sdk::status_to_callback_failure(error);
            let original = native_binder_failure_sdk::callback_failure_local_exception(failure.clone());
            match dispatch.report_original_oneway_exception(&original, false) {
                Some(true) => { dispatch.finish(data, reply); return Ok(()); },
                Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
                None => {
                    use crate::native_framework_binder_dispatch_owner::OriginalSyncReply;
                    return match recover_failure(&dispatch, failure, reply) {
                        Ok(OriginalSyncReply::Written) => {
                            dispatch.finish(data, reply);
                            Ok(())
                        }
                        Ok(OriginalSyncReply::Escaped(status)) => Err(status),
                        Err(status) => Err(status),
                    };
                }
            }
        }
    };
    dispatch.finish(data, reply);
    result
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    (code == ON_BACK_INVOKED).then_some(Endpoint {
        binder_class: "android.window.WindowOnBackInvokedDispatcher$OnBackInvokedCallbackWrapper",
        method_name: "onBackInvoked", transaction_code: ON_BACK_INVOKED as i32,
        trace_name: Some("AIDL::java::IOnBackInvokedCallback::onBackInvoked::server"),
    })
}
fn recover_failure(dispatch: &Transaction, failure: CallbackFailure,
    reply: &mut BorrowedParcel<'_>)
    -> Result<crate::native_framework_binder_dispatch_owner::OriginalSyncReply, StatusCode> {
    let result = unsafe {
        crate::native_framework_binder_dispatch_owner::recover_original_sync_failure(
            dispatch.platform_session(), failure, reply)
    };
    let result = match result {
        Ok(result) => Ok(result),
        Err(failure) => unsafe { crate::native_framework_binder_dispatch_owner::escape_original_sync_failure(
            dispatch.platform_session(), failure) },
    };
    result.map_err(|_| StatusCode::INVALID_OPERATION)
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
