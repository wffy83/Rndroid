// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original MyResultReceiver Binder and its same MyRunnable/Handler. No new
//! receiver registry, thread or anonymous success implementation is introduced.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY, Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
const DESCRIPTOR: &str = "com.android.internal.os.IResultReceiver";
/// Original ResultReceiver Binder interface, with the real nullable Bundle argument.
pub trait IResultReceiver: Interface {
    /// Dispatches the same receiver directly locally, or through the original oneway wire.
    fn send(&self, code: i32, data: Option<crate::native_bundle::Bundle>) -> Result<(), CallbackFailure>;
}
declare_binder_interface! {
    IResultReceiver[DESCRIPTOR] {
        native: BnResultReceiver(on_transact), proxy: BpResultReceiver {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}
impl IResultReceiver for Binder<BnResultReceiver> {
    fn send(&self, code: i32, data: Option<crate::native_bundle::Bundle>) -> Result<(), CallbackFailure> { self.0.send(code, data) }
}
impl IResultReceiver for BpResultReceiver {
    fn send(&self, code: i32, data: Option<crate::native_bundle::Bundle>) -> Result<(), CallbackFailure> {
        let result = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION, FLAG_ONEWAY, false,
            |mut request| {
                native_binder_death::proxy::write_int(&mut request, code)?;
                crate::native_bundle::Bundle::write_typed_nullable(&mut request, data.as_ref())
                    .map_err(binder::Status::from)
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        drop(result); Ok(())
    }
}
pub(super) fn new(handler: Option<Handler>, receiver: Arc<dyn RootedReceiver>) -> SpIBinder {
    BnResultReceiver::new_binder(MyResultReceiver { handler, receiver }, binder::BinderFeatures::default()).as_binder()
}
struct MyResultReceiver { handler: Option<Handler>, receiver: Arc<dyn RootedReceiver> }
impl Interface for MyResultReceiver {}
impl IResultReceiver for MyResultReceiver {
    fn send(&self, code: i32, data: Option<crate::native_bundle::Bundle>) -> Result<(), CallbackFailure> {
        if let Some(handler) = &self.handler {
            let callback = handler.typed(Arc::new(MyRunnable { receiver: self.receiver.clone() }));
            match callback.send((code, data), MessageOptions { callback_token: Some(CallbackToken::new()), ..Default::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
                Err(HandlerError::CallbackFailed(failure)) => Err(failure),
                Err(error) => Err(CallbackFailure::new(error)),
            }
        } else { self.receiver.on_receive_result(code, data) }
    }
}
/// Original asInterface, retaining the same local receiver or its generated proxy.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IResultReceiver>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IResultReceiver>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpResultReceiver::from_binder(binder)?)))
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    (code == FIRST_CALL_TRANSACTION).then_some(Endpoint { binder_class: "android.os.ResultReceiver$MyResultReceiver",
        method_name: "send", transaction_code: code as i32, trace_name: Some("AIDL::java::IResultReceiver::send::server") })
}
fn on_transact(receiver: &dyn IResultReceiver, code: TransactionCode, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
    -> Result<(), StatusCode> {
    let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(endpoint)?;
    let result = (|| {
        let code = native_binder_death::proxy::read_int(data);
        let bundle = crate::native_bundle::Bundle::read_typed_nullable(data)
            .map_err(|status| native_binder_failure_sdk::status_to_callback_failure(status.into()))?;
        crate::native_parcel_owner::enforce_no_data_avail(data)?;
        receiver.send(code, bundle)
    })();
    if let Err(failure) = result {
        let checked_remote = native_binder_death::is_remote_callback_failure(&failure);
        let original = native_binder_failure_sdk::callback_failure_local_exception(failure.clone());
        match dispatch.report_original_oneway_exception(&original, checked_remote) {
            Some(true) => { dispatch.finish(data, reply); return Ok(()); },
            Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION), None => {},
        }
        return recover_failure(&mut dispatch, failure, data, reply);
    }
    dispatch.finish(data, reply); Ok(())
}
#[cfg(target_os = "android")]
fn recover_failure(dispatch: &mut Transaction, failure: CallbackFailure, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
    -> Result<(), StatusCode> {
    use crate::native_framework_binder_dispatch_owner::OriginalSyncReply;
    let result = unsafe { crate::native_framework_binder_dispatch_owner::recover_original_sync_failure(dispatch.platform_session(), failure, reply) };
    let result = match result { Ok(result) => Ok(result), Err(failure) => unsafe {
        crate::native_framework_binder_dispatch_owner::escape_original_sync_failure(dispatch.platform_session(), failure)
    } };
    match result {
        Ok(OriginalSyncReply::Written) => { dispatch.finish(data, reply); Ok(()) },
        Ok(OriginalSyncReply::Escaped(status)) => Err(status), Err(_) => Err(StatusCode::INVALID_OPERATION),
    }
}
#[cfg(not(target_os = "android"))]
fn recover_failure(dispatch: &mut Transaction, failure: CallbackFailure, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
    -> Result<(), StatusCode> {
    dispatch.recover_service_failure(&native_binder_failure_sdk::callback_failure_to_status(failure), reply)?;
    dispatch.finish(data, reply); Ok(())
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    // API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
    extern "C" fn before_header(code: u32, _: *const std::ffi::c_void, _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
        endpoint(code).map_or(std::ptr::null_mut(), |endpoint| native_framework_binder_dispatch_client::preopen(endpoint, flags))
    }
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
