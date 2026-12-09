// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless AppOpsManager history request and executor/consumer capture.
use binder::binder_impl::{BorrowedParcel, Parcel};
use binder::unstable_api::AsNative;
use native_application_abi::{Reference, SharedReference};
use native_appops_raw_abi::{HistoricalListener, HistoricalQuery, ResultCallback, StatusRef};
use std::{ffi::c_void, sync::Arc};
pub use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::{
    NativeHistoricalOpsRequest::NativeHistoricalOpsRequest as HistoricalRequest,
    NativeHistoricalOpsResult::NativeHistoricalOpsResult as HistoricalResult,
};
type Submit = dyn Fn(Option<HistoricalResult>) -> binder::Result<()> + Send + Sync;
struct Capture(Box<Submit>);
/// Captures an executor and its reusable Consumer. The function invokes that executor's
/// execute operation (which may itself execute inline); it must not consume the result first.
/// Shared AppOpsManager owns the clear/restore identity boundary.
#[derive(Clone)]
pub struct HistoricalExecutor { listener: HistoricalListener }
impl HistoricalExecutor {
    /// Captures the original executor/consumer, without allocating a pool or queue.
    pub fn new(submit: impl Fn(Option<HistoricalResult>) -> binder::Result<()> + Send + Sync + 'static) -> Self {
        unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Capture>()); }
        unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Capture>())); }
        unsafe extern "C" fn deliver(data: *const c_void, parcel: *mut c_void,
            complete: ResultCallback, output: *mut c_void) {
            let result = (|| -> binder::Result<()> {
                let parcel = BorrowedParcel::from_raw(parcel.cast()).ok_or(binder::StatusCode::UNEXPECTED_NULL)?;
                ((*data.cast::<Capture>()).0)(parcel.read()?)
            })();
            match result { Ok(()) => complete(output, 0, StatusRef::OK, 0),
                Err(error) => complete(output, 0, StatusRef::borrow(&error), 0) }
        }
        Self { listener: HistoricalListener { reference: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(Arc::new(Capture(Box::new(submit)))).cast(), retain, release )) }, deliver } }
    }
}
/// Calls a retained Context/Manager's original history operation through its paired C table.
/// # Safety
/// Owner is live and belongs to query; neither request Parcel nor borrowed callback may escape
/// without an independent owner reference. The synchronous query must invoke complete once.
pub unsafe fn query_historical(owner: *const c_void, query: HistoricalQuery,
    request: &HistoricalRequest, executor: &HistoricalExecutor) -> Result<(), crate::QueryError> {
    unsafe extern "C" fn receive(output: *mut c_void, _: i32, status: StatusRef, kind: u8) {
        *output.cast::<Option<Result<(), crate::QueryError>>>() = Some(status.copy_result()
            .map_err(|error| match kind { 0 => crate::QueryError::Framework(error),
                1 => crate::QueryError::DeadSystem(error), _ => crate::QueryError::RemoteFromSystemServer(error) }));
    }
    let mut parcel = Parcel::new();
    parcel.write(request).map_err(|e| crate::QueryError::Framework(e.into()))?;
    parcel.set_data_position(0).map_err(|e| crate::QueryError::Framework(e.into()))?;
    let mut result = None;
    query(owner, parcel.as_native_mut().cast(), &executor.listener, receive,
        (&mut result as *mut Option<Result<(), crate::QueryError>>).cast());
    result.expect("synchronous AppOps history reply")
}
extern "C" {
    fn native_appops_manager_historical(owner: *const c_void, request: *mut c_void,
        listener: *const HistoricalListener, complete: ResultCallback, output: *mut c_void);
}
impl crate::AppOpsManager {
    /// Original retained service and RemoteCallback submission path; null history is passed to
    /// the Consumer rather than interpreted as an empty successful history by Framework.
    pub fn get_historical_ops(&self, request: &HistoricalRequest, executor: &HistoricalExecutor)
        -> Result<(), crate::QueryError> {
        unsafe { query_historical(self.owner.as_ptr(), native_appops_manager_historical, request, executor) }
    }
    /// # Safety
    /// Paired Context bridge only. Arguments are borrowed exactly as HistoricalQuery specifies.
    pub unsafe fn get_historical_ops_raw(&self, request: *mut c_void,
        listener: *const HistoricalListener, complete: ResultCallback, output: *mut c_void) {
        native_appops_manager_historical(self.owner.as_ptr(), request, listener, complete, output);
    }
}
