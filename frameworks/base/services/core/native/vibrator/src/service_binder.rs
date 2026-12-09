// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The same VibratorManagerService Binder, not a second service or hardware authority.
//! Published only by Lifecycle after the original constructor/registration returns.
//! Known unfinished request operations fail explicitly, not as default query results.
use super::VibratorManagerService;
use binder::{Interface, SpIBinder, Status, StatusCode};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_framework::native_vibrator_manager_abi::{DESCRIPTOR, ManagerTable, IdsResult, InfoResult, StatusRef};
use std::{ffi::c_void, sync::{Arc, Once}};

pub(super) fn new(service: Arc<VibratorManagerService>) -> SpIBinder {
    let binder = Binder::new(ServiceBinder(service.clone())).as_binder();
    unsafe extern "C" fn release(context: *mut c_void) {
        drop(Arc::from_raw(context.cast::<VibratorManagerService>()));
    }
    assert!(unsafe { native_framework::native_framework_binder_client::attach_interface(&binder, DESCRIPTOR,
        Arc::into_raw(service).cast_mut().cast(), (&TABLE as *const ManagerTable).cast(), release) },
        "new VibratorManager Binder must be local");
    binder
}
unsafe extern "C" fn ids(context: *mut c_void, complete: IdsResult, output: *mut c_void) {
    match (*context.cast::<VibratorManagerService>()).vibrator_ids() {
        Ok(ids) => complete(output, ids.as_ptr(), ids.len(), true, StatusRef::OK),
        Err(error) => complete(output, std::ptr::null(), 0, false, StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn info(context: *mut c_void, id: i32, complete: InfoResult, output: *mut c_void) {
    match (*context.cast::<VibratorManagerService>()).vibrator_info(id) {
        Ok(value) => {
            let value = value.map(native_framework::native_vibrator_info::InfoLease::new);
            complete(output, value.as_ref().map_or(std::ptr::null(), |v| v), StatusRef::OK);
        }
        Err(error) => complete(output, std::ptr::null(), StatusRef::borrow(&error)),
    }
}
static TABLE: ManagerTable = ManagerTable { ids, info };
struct ServiceBinder(Arc<VibratorManagerService>);
fn endpoint(code: u32) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        1 => ("getVibratorIds", "AIDL::java::IVibratorManagerService::getVibratorIds::server"),
        2 => ("getVibratorInfo", "AIDL::java::IVibratorManagerService::getVibratorInfo::server"),
        3 => ("isVibrating", "AIDL::java::IVibratorManagerService::isVibrating::server"),
        4 => ("registerVibratorStateListener", "AIDL::java::IVibratorManagerService::registerVibratorStateListener::server"),
        5 => ("unregisterVibratorStateListener", "AIDL::java::IVibratorManagerService::unregisterVibratorStateListener::server"),
        6 => ("setAlwaysOnEffect", "AIDL::java::IVibratorManagerService::setAlwaysOnEffect::server"),
        7 => ("vibrate", "AIDL::java::IVibratorManagerService::vibrate::server"),
        8 => ("cancelVibrate", "AIDL::java::IVibratorManagerService::cancelVibrate::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.vibrator.VibratorManagerService",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}
extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void, flags: u32,
    _: *mut c_void) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework::native_framework_binder_dispatch_client::preopen(entry, flags))
}
impl Remotable for ServiceBinder {
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, "VibratorManagerService",
            "Native VibratorManagerService dump not implemented");
        Err(StatusCode::UNKNOWN_ERROR)
    }
    fn get_descriptor() -> &'static str { DESCRIPTOR }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("VibratorManagerService Binder class") }
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(entry)?;
        let result = (|| {
            if code != 1 {
                // These are KNOWN but unimplemented operations, never UNKNOWN_TRANSACTION
                // (whose original proxy can decode an empty reply as false/null/success).
                native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, "VibratorManagerService",
                    &format!("Native IVibratorManagerService transaction {code} not implemented"));
                return Err(StatusCode::UNKNOWN_ERROR);
            }
            // Original zero-argument Java AIDL method has no enforceNoDataAvail check.
            match self.0.vibrator_ids() {
                Ok(ids) => { reply.write(&Status::ok())?; reply.write(&ids) },
                Err(error) => dispatch.recover_service_failure(&error, reply),
            }
        })();
        dispatch.finish(data, reply);
        result
    }
}
