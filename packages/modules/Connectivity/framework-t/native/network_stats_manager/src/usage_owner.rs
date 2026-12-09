// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkStatsManager's original per-registration UsageCallbackWrapper Binder. The Context-
//! cached manager remains in this DSO; the service is reached through its original local
//! INetworkStatsService Binder interface, not through a second service registry.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::NetworkStatsManager;
use super::usage_abi::{CALLBACK_DESCRIPTOR, LocalStatsService, LocalUsageCallback,
    NormalizedRequest, RequestRef, SERVICE_DESCRIPTOR, UsageCallbackOps};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{Interface, SpIBinder, Status, StatusCode};
use binder::unstable_api::AsNative;
use crate::native_framework_binder_client::{attach_interface, LocalInterface};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Once, atomic::{AtomicBool, Ordering}}};

struct CallbackState {
    context: *mut c_void,
    ops: UsageCallbackOps,
    active: AtomicBool,
}
unsafe impl Send for CallbackState {}
unsafe impl Sync for CallbackState {}
impl Drop for CallbackState {
    fn drop(&mut self) { unsafe { (self.ops.release)(self.context) }; }
}
impl CallbackState {
    fn on_threshold(&self, request: RequestRef) -> *mut c_void {
        // Original volatile mCallback is copied locally before Executor.execute, so a release
        // racing after this load cannot revoke an already-selected callback.
        if !self.active.load(Ordering::Acquire) {
            crate::native_log_output::error(crate::native_log_output::MAIN, "NetworkStatsManager",
                "onThresholdReached with released callback");
            return std::ptr::null_mut();
        }
        unsafe { (self.ops.on_threshold)(self.context, request.template) }
    }
    fn on_released(&self, _request: RequestRef) -> *mut c_void {
        self.active.store(false, Ordering::Release);
        unsafe { (self.ops.on_released)(self.context) };
        std::ptr::null_mut()
    }
}
struct UsageBinder { _state: Arc<CallbackState> }
impl Interface for UsageBinder {}
impl Remotable for UsageBinder {
    fn get_descriptor() -> &'static str { CALLBACK_DESCRIPTOR }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe { CLASS = Some(InterfaceClass::new::<Binder<Self>>()); });
        unsafe { CLASS.expect("IUsageCallback Binder class") }
    }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr])
        -> Result<(), StatusCode> { Err(StatusCode::UNKNOWN_TRANSACTION) }
    fn on_transact(&self, code: TransactionCode, _: &BorrowedParcel<'_>,
        _: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        if (1..=2).contains(&code) {
            // No remote IUsageCallback Parcel receive is admitted by the current same-process
            // NPMS path. Oneway proxies must not interpret UNKNOWN_TRANSACTION as delivery.
            Err(StatusCode::INVALID_OPERATION)
        } else { Err(StatusCode::UNKNOWN_TRANSACTION) }
    }
}

unsafe extern "C" fn release_local(pointer: *mut c_void) {
    drop(Arc::from_raw(pointer.cast::<CallbackState>()));
}
unsafe extern "C" fn threshold_local(pointer: *mut c_void, request: RequestRef) -> *mut c_void {
    (*pointer.cast::<CallbackState>()).on_threshold(request)
}
unsafe extern "C" fn released_local(pointer: *mut c_void, request: RequestRef) -> *mut c_void {
    (*pointer.cast::<CallbackState>()).on_released(request)
}
static CALLBACK_TABLE: LocalUsageCallback = LocalUsageCallback {
    on_threshold_reached: threshold_local,
    on_callback_released: released_local,
};

fn new_callback(context: *mut c_void, ops: UsageCallbackOps) -> SpIBinder {
    let state = Arc::new(CallbackState { context, ops, active: AtomicBool::new(true) });
    let binder = Binder::new(UsageBinder { _state: Arc::clone(&state) }).as_binder();
    assert!(unsafe { attach_interface(&binder, CALLBACK_DESCRIPTOR,
        Arc::into_raw(state).cast_mut().cast(),
        (&CALLBACK_TABLE as *const LocalUsageCallback).cast(), release_local) });
    binder
}

/// The original UsageCallbackWrapper constructor runs before the Context package-name lookup.
/// Transfer one strong Binder reference to the caller; the callback context is consumed here.
/// # Safety
/// `context` and `ops` describe one live, exclusively transferred callback lease.
#[no_mangle]
pub unsafe extern "C" fn native_network_stats_manager_new_usage_callback(
    context: *mut c_void, ops: UsageCallbackOps,
) -> *mut binder::unstable_api::AIBinder {
    extern "C" { fn AIBinder_incStrong(binder: *mut binder::unstable_api::AIBinder); }
    let mut binder = new_callback(context, ops);
    let raw = binder.as_native_mut();
    AIBinder_incStrong(raw);
    raw
}

fn missing_service() -> CallbackFailure {
    CallbackFailure::new(Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
        Some("NetworkStatsManager.mService is null")))
}
fn remote_stats_unfinished() -> CallbackFailure {
    CallbackFailure::new(Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
        Some("remote INetworkStatsService transactions 8/9/10 are not connected")))
}

/// Original module-lib API on this constructor-cached manager and Service.
/// # Safety
/// Manager remains live for this synchronous call.
// API: M:android.app.usage.NetworkStatsManager#noteUidForeground(int,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_network_stats_manager_note_uid_foreground(
    manager: *const c_void, uid: i32, foreground: bool,
) -> *mut c_void {
    let manager = &*manager.cast::<NetworkStatsManager>();
    let result = (|| {
        let service = manager.service.as_ref().ok_or_else(missing_service)?;
        if let Some(local) = LocalInterface::query(service, SERVICE_DESCRIPTOR) {
            return (local.table::<LocalStatsService>().note_uid_foreground)(
                local.context(), uid, foreground);
        }
        let rethrow = |error: native_binder_failure_sdk::BinderTransactionFailure| {
            if error.remote_exception {
                native_binder_failure_sdk::rethrow_callback_failure_from_system_server(error.failure)
            } else { error.failure }
        };
        let descriptor: Vec<u16> = SERVICE_DESCRIPTOR.to_utf16_vec();
        let reply = native_binder_failure_sdk::transact_with_descriptor(service,
            &descriptor, 15, 0, true, |mut data| {
                data.write(&uid).map_err(|error|
                    native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
                data.write(&foreground).map_err(|error|
                    native_binder_failure_sdk::status_to_callback_failure(error.into()))
            }).map_err(rethrow)?;
        let reply = reply.parcel.expect("original synchronous NetworkStats reply");
        native_binder_failure_sdk::read_exception(reply.borrowed_ref()).map_err(rethrow)
    })();
    match result { Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle() }
}

/// # Safety
/// `manager` is live. Package/template are synchronously borrowed; callback context ownership
/// transfers to this call even on failure, and its release operation is called exactly once.
#[no_mangle]
pub unsafe extern "C" fn native_network_stats_manager_register_usage_callback(
    manager: *const c_void, package: *const u16, package_len: usize,
    template: *const c_void, threshold_bytes: i64,
    callback_binder: *mut binder::unstable_api::AIBinder,
    output: *mut NormalizedRequest,
) -> *mut c_void {
    let manager = &*manager.cast::<NetworkStatsManager>();
    let Some(service) = manager.service.as_ref() else {
        return missing_service().into_owned_handle();
    };
    let Some(local) = LocalInterface::query(service, SERVICE_DESCRIPTOR) else {
        return remote_stats_unfinished().into_owned_handle();
    };
    let table = local.table::<LocalStatsService>();
    let request = RequestRef { request_id: 0, template, threshold_bytes };
    (table.register_usage_callback)(local.context(), package, package_len,
        &request, callback_binder.cast(), output)
}

/// # Safety
/// `manager` and template are live for the synchronous call. The request is the exact
/// manager-cached DataUsageRequest selected by UsageCallback.request.
#[no_mangle]
pub unsafe extern "C" fn native_network_stats_manager_unregister_usage_request(
    manager: *const c_void, request: RequestRef,
) -> *mut c_void {
    let manager = &*manager.cast::<NetworkStatsManager>();
    let Some(service) = manager.service.as_ref() else {
        return missing_service().into_owned_handle();
    };
    let Some(local) = LocalInterface::query(service, SERVICE_DESCRIPTOR) else {
        return remote_stats_unfinished().into_owned_handle();
    };
    let table = local.table::<LocalStatsService>();
    (table.unregister_usage_request)(local.context(), &request)
}

/// # Safety
/// `manager` is one live Context-cached manager. A remote Service remains explicitly unfinished
/// rather than being treated as a successful void transaction.
#[no_mangle]
pub unsafe extern "C" fn native_network_stats_manager_force_update(
    manager: *const c_void,
) -> *mut c_void {
    let manager = &*manager.cast::<NetworkStatsManager>();
    let Some(service) = manager.service.as_ref() else {
        return missing_service().into_owned_handle();
    };
    let Some(local) = LocalInterface::query(service, SERVICE_DESCRIPTOR) else {
        return remote_stats_unfinished().into_owned_handle();
    };
    let table = local.table::<LocalStatsService>();
    (table.force_update)(local.context())
}

/// # Safety
/// `manager` is one live Context-cached manager. The service's original caller permission,
/// threshold clamp and recorder persistence run synchronously under its own stats monitor.
#[no_mangle]
pub unsafe extern "C" fn native_network_stats_manager_set_default_global_alert(
    manager: *const c_void, alert_bytes: i64,
) -> *mut c_void {
    let manager = &*manager.cast::<NetworkStatsManager>();
    let Some(service) = manager.service.as_ref() else {
        return missing_service().into_owned_handle();
    };
    let Some(local) = LocalInterface::query(service, SERVICE_DESCRIPTOR) else {
        return CallbackFailure::new(Status::new_exception_str(
            binder::ExceptionCode::UNSUPPORTED_OPERATION,
            Some("remote INetworkStatsService.advisePersistThreshold is not connected")))
            .into_owned_handle();
    };
    let table = local.table::<LocalStatsService>();
    (table.advise_persist_threshold)(local.context(), alert_bytes)
}
