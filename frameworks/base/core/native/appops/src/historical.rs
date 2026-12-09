// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOpsManager.getHistoricalOps: original local service vs proxy and callback identity.
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

use super::manager::{AppOpsManager, Service, failure_kind};
use binder::{BinderFeatures, Interface};
use binder::binder_impl::{BorrowedParcel, Parcel};
use binder::unstable_api::AsNative;
use native_appops_raw_abi::{HistoricalListener, RawAppOpsTable, ResultCallback, StatusRef};
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::{
    INativeHistoricalOpsCallback::{BnNativeHistoricalOpsCallback, INativeHistoricalOpsCallback},
    NativeHistoricalOpsRequest::NativeHistoricalOpsRequest,
    NativeHistoricalOpsResult::NativeHistoricalOpsResult,
};
use std::{ffi::c_void, sync::Arc};

struct Delivery(HistoricalListener);
impl Delivery {
    unsafe fn deliver(&self, parcel: *mut c_void) -> binder::Result<()> {
        unsafe extern "C" fn receive(output: *mut c_void, _: i32, status: StatusRef, _: u8) {
            *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
        }
        // AppOpsManager7452: clear only around Executor.execute and restore even on rejection.
        let _identity = native_binder_process::BinderCallingIdentity::clear();
        let mut result = None;
        (self.0.deliver)(self.0.reference.as_reference().as_ptr(), parcel, receive,
            (&mut result as *mut Option<binder::Result<()>>).cast());
        result.expect("synchronous history executor submission")
    }
}
impl Interface for Delivery {}
impl INativeHistoricalOpsCallback for Delivery {
    fn onHistoricalOps(&self, result: Option<&NativeHistoricalOpsResult>) -> binder::Result<()> {
        let mut parcel = Parcel::new();
        parcel.write(&result)?;
        unsafe { parcel.set_data_position(0)?; self.deliver(parcel.as_native_mut().cast()) }
    }
}
unsafe extern "C" fn local_delivery(data: *const c_void, parcel: *mut c_void,
    complete: ResultCallback, output: *mut c_void) {
    match (*data.cast::<Delivery>()).deliver(parcel) {
        Ok(()) => complete(output, 0, StatusRef::OK, 0),
        Err(error) => complete(output, 0, StatusRef::borrow(&error), 0),
    }
}
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Delivery>()); }
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Delivery>())); }

/// # Safety
/// Manager/request/listener are borrowed for this call; retained captures use owner callbacks.
#[no_mangle]
pub unsafe extern "C" fn native_appops_manager_historical(owner: *const c_void, request: *mut c_void,
    listener: *const HistoricalListener, complete: ResultCallback, output: *mut c_void) {
    let manager = &*owner.cast::<AppOpsManager>();
    match &manager.service {
        Service::Local(service) => {
            let listener = HistoricalListener { reference: unsafe { native_application_abi::SharedReference::from_owned(
                native_application_abi::Reference::from_raw_parts(
                Arc::into_raw(Arc::new(Delivery((*listener).clone()))).cast(), retain, release )) },
                deliver: local_delivery };
            // This is the direct RemoteCallback object, not its parceled Binder representation.
            unsafe extern "C" fn receive(output: *mut c_void, _: i32, status: StatusRef, _: u8) {
                *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
            }
            let mut result = None;
            (service.table::<RawAppOpsTable>().historical)(service.context(), request, &listener, receive,
                (&mut result as *mut Option<binder::Result<()>>).cast());
            match result.expect("synchronous local history query") {
                Ok(()) => complete(output, 0, StatusRef::OK, 0),
                Err(error) => complete(output, 0, StatusRef::borrow(&error), failure_kind(&error)),
            }
        }
        Service::Remote(service) => {
            let result = (|| -> binder::Result<()> {
                let request = BorrowedParcel::from_raw(request.cast()).ok_or(binder::StatusCode::UNEXPECTED_NULL)?;
                let request: NativeHistoricalOpsRequest = request.read()?;
                let callback = BnNativeHistoricalOpsCallback::new_binder(
                    Delivery((*listener).clone()), BinderFeatures::default());
                service.getHistoricalOps(&request, &callback)
            })();
            match result { Ok(()) => complete(output, 0, StatusRef::OK, 0),
                Err(error) => complete(output, 0, StatusRef::borrow(&error), failure_kind(&error)) }
        }
    }
}
