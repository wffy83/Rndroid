// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IGraphicsStats request protocol; its authority stays in SystemServer.
//! This positive request/PFD chain is not a constructor prerequisite in the
//! authorized core diagnostic that explicitly lacks GraphicsStats publication.

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_stats;
#[cfg(not(native_framework_libcore))]
extern crate native_framework_binder_dispatch_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_stats_callback;
#[cfg(not(native_framework_libcore))]
use native_framework::native_parcel_file_descriptor;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, Proxy,
    TransactionCode}, declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use crate::native_parcel_file_descriptor::ParcelFileDescriptor;
pub use crate::native_graphics_stats_callback::{GraphicsStatsCallback, IGraphicsStatsCallback};
use std::sync::Arc;
const DESCRIPTOR: &str = "android.view.IGraphicsStats";
const REQUEST_BUFFER: TransactionCode = FIRST_CALL_TRANSACTION;
/// Original IGraphicsStats Binder interface, with its SystemServer authority unchanged.
pub trait IGraphicsStats: Interface {
    /// Original synchronous request, preserving nullable arguments and PFD ownership.
    fn request_buffer_for_process(&self, package: Option<&[u16]>,
        callback: Option<Strong<dyn IGraphicsStatsCallback>>)
        -> binder::Result<Option<Arc<ParcelFileDescriptor>>>;
}
declare_binder_interface! {
    IGraphicsStats[DESCRIPTOR] {
        native: BnGraphicsStats(on_transact), proxy: BpGraphicsStats {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IGraphicsStats for Binder<BnGraphicsStats> {
    fn request_buffer_for_process(&self, package: Option<&[u16]>,
        callback: Option<Strong<dyn IGraphicsStatsCallback>>)
        -> binder::Result<Option<Arc<ParcelFileDescriptor>>> {
        self.0.request_buffer_for_process(package, callback)
    }
}
impl IGraphicsStats for BpGraphicsStats {
    fn request_buffer_for_process(&self, package: Option<&[u16]>,
        callback: Option<Strong<dyn IGraphicsStatsCallback>>)
        -> binder::Result<Option<Arc<ParcelFileDescriptor>>> {
        let callback = callback.map(|callback| callback.as_binder());
        let mut reply = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), REQUEST_BUFFER, 0, true,
            |mut request| {
                native_binder_death::proxy::write_string16(&mut request, package)?;
                native_binder_death::proxy::write_strong_binder(&mut request, callback.as_ref())
            })?.parcel.expect("original synchronous GraphicsStats reply");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())?;
        if native_binder_death::proxy::read_int(reply.borrowed_ref()) == 0 { return Ok(None); }
        ParcelFileDescriptor::read_from_parcel(reply.borrowed()).map(Some)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
}
#[derive(Clone)]
/// Typed client of the same original IGraphicsStats Binder.
pub struct GraphicsStats(Strong<dyn IGraphicsStats>);
impl GraphicsStats {
    /// Uses the same local interface or original proxy for the supplied Binder.
    pub fn from_binder(binder: SpIBinder) -> Result<Self, CallbackFailure> {
        if !binder.is_remote() {
            if let Ok(local) = binder.clone().into_interface::<dyn IGraphicsStats>() {
                return Ok(Self(local));
            }
        }
        let proxy = BpGraphicsStats::from_binder(binder)
            .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        Ok(Self(Strong::new(Box::new(proxy))))
    }
    /// Original requestBufferForProcess with the nullable package, callback and PFD.
    pub fn request_buffer_for_process(&self, package: Option<&[u16]>,
        callback: Option<&GraphicsStatsCallback>)
        -> Result<Option<Arc<ParcelFileDescriptor>>, CallbackFailure> {
        self.0.request_buffer_for_process(package, callback.map(GraphicsStatsCallback::strong))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
}
fn on_transact(service: &dyn IGraphicsStats, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(endpoint)?;
    let result = (|| {
        let package = native_binder_death::proxy::read_string16(data);
        let callback = native_binder_death::proxy::read_strong_binder(data)
            .map(crate::native_graphics_stats_callback::from_binder).transpose()
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        crate::native_parcel_owner::enforce_no_data_avail(data)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        let result = service.request_buffer_for_process(package.as_deref(), callback)?;
        native_binder_death::proxy::write_int(reply, 0)?;
        native_binder_death::proxy::write_int(reply, i32::from(result.is_some()))?;
        if let Some(result) = result { result.write_to_parcel(reply, 1)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?; }
        Ok(())
    })();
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
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    (code == REQUEST_BUFFER).then_some(Endpoint {
        binder_class: "android.graphics.GraphicsStatsService", method_name: "requestBufferForProcess",
        transaction_code: REQUEST_BUFFER as i32,
        trace_name: Some("AIDL::java::IGraphicsStats::requestBufferForProcess::server"),
    })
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
