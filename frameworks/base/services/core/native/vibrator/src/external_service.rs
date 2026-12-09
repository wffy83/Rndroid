// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original inner ExternalVibratorService Binder, retaining its enclosing service.
//! Publishing its identity is construction, not evidence of external playback support.
use super::VibratorManagerService;
use binder::{Interface, SpIBinder, StatusCode};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use std::{ffi::c_void, sync::{Arc, Once}};

pub(super) fn new(service: Arc<VibratorManagerService>) -> SpIBinder {
    Binder::new(ExternalVibratorService { _service: service }).as_binder()
}
struct ExternalVibratorService { _service: Arc<VibratorManagerService> }
fn endpoint(code: u32) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        1 => ("onExternalVibrationStart", "AIDL::java::IExternalVibratorService::onExternalVibrationStart::server"),
        2 => ("onExternalVibrationStop", "AIDL::java::IExternalVibratorService::onExternalVibrationStop::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.vibrator.VibratorManagerService$ExternalVibratorService",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}
extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void, flags: u32,
    _: *mut c_void) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework::native_framework_binder_dispatch_client::preopen(entry, flags))
}
impl Remotable for ExternalVibratorService {
    fn get_descriptor() -> &'static str { "android.os.IExternalVibratorService" }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("ExternalVibratorService Binder class") }
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(entry)?;
        // Neither a successful stop nor SCALE_MUTE: these known request paths are still
        // unimplemented and must fail visibly if reached by the normal product.
        native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, "VibratorManagerService",
            &format!("Native IExternalVibratorService transaction {code} not implemented"));
        dispatch.finish(data, reply);
        Err(StatusCode::UNKNOWN_ERROR)
    }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Ok(()) // This inner service inherits Binder's empty dump, unlike the outer service.
    }
}
