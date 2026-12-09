// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IGraphicsStatsCallback, constructed by HardwareRenderer's singleton.
//! Independent internal crate so ctor does not acquire an unconsumed PFD graph.

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_stats_callback;
#[cfg(not(native_framework_libcore))]
extern crate native_framework_binder_dispatch_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
    Proxy, TransactionCode}, declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
const DESCRIPTOR: &str = "android.view.IGraphicsStatsCallback";
const ROTATE: TransactionCode = FIRST_CALL_TRANSACTION;
/// Original IGraphicsStatsCallback Binder interface, with its exact local implementation.
pub trait IGraphicsStatsCallback: Interface {
    /// Same original oneway callback, dispatched on the Binder caller.
    fn on_rotate_graphics_stats_buffer(&self) -> binder::Result<()>;
}
declare_binder_interface! {
    IGraphicsStatsCallback[DESCRIPTOR] {
        native: BnGraphicsStatsCallback(on_transact), proxy: BpGraphicsStatsCallback {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IGraphicsStatsCallback for Binder<BnGraphicsStatsCallback> {
    fn on_rotate_graphics_stats_buffer(&self) -> binder::Result<()> {
        self.0.on_rotate_graphics_stats_buffer()
    }
}
impl IGraphicsStatsCallback for BpGraphicsStatsCallback {
    fn on_rotate_graphics_stats_buffer(&self) -> binder::Result<()> {
        native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), ROTATE, FLAG_ONEWAY, false, |_| Ok(()))?;
        Ok(())
    }
}
#[derive(Clone)]
/// Original callback Binder retained by HardwareRenderer.ProcessInitializer.
pub struct GraphicsStatsCallback(Strong<dyn IGraphicsStatsCallback>);
impl GraphicsStatsCallback {
    /// Constructs this same original Stub without registering it with a service.
    pub fn new_binder(receiver: impl IGraphicsStatsCallback + 'static) -> Self {
        Self(BnGraphicsStatsCallback::new_binder(receiver, binder::BinderFeatures::default()))
    }
    /// Retains the same Binder instance, not another callback wrapper authority.
    pub fn strong(&self) -> Strong<dyn IGraphicsStatsCallback> { self.0.clone() }
}
/// Original asInterface: direct local implementation or the original remote proxy.
pub fn from_binder(binder: SpIBinder) -> Result<Strong<dyn IGraphicsStatsCallback>, CallbackFailure> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IGraphicsStatsCallback>() {
            return Ok(local);
        }
    }
    Ok(Strong::new(Box::new(BpGraphicsStatsCallback::from_binder(binder)
        .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?)))
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    (code == ROTATE).then_some(Endpoint {
        binder_class: "android.graphics.HardwareRenderer$ProcessInitializer$1",
        method_name: "onRotateGraphicsStatsBuffer", transaction_code: ROTATE as i32,
        trace_name: Some("AIDL::java::IGraphicsStatsCallback::onRotateGraphicsStatsBuffer::server"),
    })
}
fn on_transact(callback: &dyn IGraphicsStatsCallback, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(endpoint)?;
    let result = crate::native_parcel_owner::enforce_no_data_avail(data)
        .map_err(native_binder_failure_sdk::callback_failure_to_status)
        .and_then(|()| callback.on_rotate_graphics_stats_buffer());
    if let Err(error) = result {
        let failure = native_binder_failure_sdk::status_to_callback_failure(error);
        let original = native_binder_failure_sdk::callback_failure_local_exception(failure.clone());
        match dispatch.report_original_oneway_exception(&original, false) {
            Some(true) => { dispatch.finish(data, reply); return Ok(()); },
            Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
            None => {},
        }
        use crate::native_framework_binder_dispatch_owner::OriginalSyncReply;
        let result = unsafe { crate::native_framework_binder_dispatch_owner::recover_original_sync_failure(
            dispatch.platform_session(), failure, reply) };
        let result = match result { Ok(result) => Ok(result), Err(failure) => unsafe {
            crate::native_framework_binder_dispatch_owner::escape_original_sync_failure(
                dispatch.platform_session(), failure) } };
        return match result {
            Ok(OriginalSyncReply::Written) => { dispatch.finish(data, reply); Ok(()) },
            Ok(OriginalSyncReply::Escaped(status)) => Err(status),
            Err(_) => Err(StatusCode::INVALID_OPERATION),
        };
    }
    dispatch.finish(data, reply);
    Ok(())
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
        native_framework_binder_dispatch_client::preopen(endpoint, flags))
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
