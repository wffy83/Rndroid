// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Canonical Framework IPermissionChecker; local calls borrow SAME State objects.
//! Remote calls retain the original descriptor/transactions/Parcelable fields.
#[cfg(all(target_os = "android", native_services_image))]
use native_framework::native_framework_binder_dispatch_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION};
use binder::{Interface, Status, StatusCode};
use crate::native_attribution_source_client::StateObject;
use native_binder_death::proxy;
use framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState;
#[cfg(target_os = "android")]
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};

/// Original permission-checker interface, with original State allocation on local calls.
pub trait IPermissionChecker: Interface {
    /// Original checkPermission transaction and nullable message.
    #[allow(clippy::too_many_arguments)] // Preserve this original AIDL parameter list.
    fn check_permission(&self, permission: &str, source: &StateObject,
        message: Option<&str>, delivery: bool, start: bool, datasource: bool,
        attributed_op: i32) -> binder::Result<i32>;
    /// Original finishDataDelivery transaction.
    fn finish_data_delivery(&self, op: i32, source: &StateObject,
        datasource: bool) -> binder::Result<()>;
    /// Original checkOp transaction, preserving a nullable String message.
    fn check_op(&self, op: i32, source: &StateObject, message: Option<&str>,
        delivery: bool, start: bool) -> binder::Result<i32>;
}
binder::declare_binder_interface! {
    IPermissionChecker["android.permission.IPermissionChecker"] {
        native: BnPermissionChecker(on_transact), proxy: BpPermissionChecker {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IPermissionChecker for Binder<BnPermissionChecker> {
    fn check_permission(&self, permission: &str, source: &StateObject,
        message: Option<&str>, delivery: bool, start: bool, datasource: bool,
        attributed_op: i32) -> binder::Result<i32> {
        self.0.check_permission(permission, source, message, delivery, start, datasource, attributed_op)
    }
    fn finish_data_delivery(&self, op: i32, source: &StateObject,
        datasource: bool) -> binder::Result<()> {
        self.0.finish_data_delivery(op, source, datasource)
    }
    fn check_op(&self, op: i32, source: &StateObject, message: Option<&str>,
        delivery: bool, start: bool) -> binder::Result<i32> {
        self.0.check_op(op, source, message, delivery, start)
    }
}
fn transact(target: &binder::SpIBinder, code: u32,
    write: impl FnOnce(BorrowedParcel<'_>) -> Result<(), StatusCode>)
    -> binder::Result<binder::binder_impl::Parcel> {
    let descriptor: Vec<u16> = "android.permission.IPermissionChecker".to_utf16_vec();
    #[cfg(target_os = "android")]
    let reply = crate::native_binder_proxy_owner::transact(target, Some(&descriptor), None,
        code, 0, true, |data| write(data).map_err(Status::from))?
        .parcel.expect("synchronous permission checker reply");
    #[cfg(not(target_os = "android"))]
    let reply = proxy::transact_with_descriptor(target, &descriptor, code, 0, true, write)?
        .parcel.expect("synchronous permission checker reply");
    #[cfg(target_os = "android")]
    crate::native_binder_proxy_owner::read_exception(reply.borrowed_ref())?;
    #[cfg(not(target_os = "android"))]
    proxy::read_exception(reply.borrowed_ref())?;
    Ok(reply)
}
impl IPermissionChecker for BpPermissionChecker {
    fn check_permission(&self, permission: &str, source: &StateObject,
        message: Option<&str>, delivery: bool, start: bool, datasource: bool,
        attributed_op: i32) -> binder::Result<i32> {
        let reply = transact(&self.binder, FIRST_CALL_TRANSACTION, |mut parcel| {
            parcel.write(permission)?; parcel.write(&source.to_wire())?;
            parcel.write(&message)?; parcel.write(&delivery)?; parcel.write(&start)?;
            parcel.write(&datasource)?; parcel.write(&attributed_op)
        })?;
        Ok(proxy::read_int(reply.borrowed_ref()))
    }
    fn finish_data_delivery(&self, op: i32, source: &StateObject,
        datasource: bool) -> binder::Result<()> {
        transact(&self.binder, FIRST_CALL_TRANSACTION + 1, |mut parcel| {
            parcel.write(&op)?; parcel.write(&source.to_wire())?; parcel.write(&datasource)
        }).map(|_| ())
    }
    fn check_op(&self, op: i32, source: &StateObject, message: Option<&str>,
        delivery: bool, start: bool) -> binder::Result<i32> {
        let reply = transact(&self.binder, FIRST_CALL_TRANSACTION + 2, |mut parcel| {
            parcel.write(&op)?; parcel.write(&source.to_wire())?; parcel.write(&message)?;
            parcel.write(&delivery)?; parcel.write(&start)
        })?;
        Ok(proxy::read_int(reply.borrowed_ref()))
    }
}
enum DispatchFailure { Decode(StatusCode), Service(Status) }
impl From<StatusCode> for DispatchFailure {
    fn from(status: StatusCode) -> Self { Self::Decode(status) }
}

fn enforce_no_data_avail(data: &BorrowedParcel<'_>) -> Result<(), DispatchFailure> {
    #[cfg(target_os = "android")]
    crate::native_parcel_owner::enforce_no_data_avail(data).map_err(|failure|
        DispatchFailure::Service(native_binder_failure_sdk::callback_failure_to_status(failure)))?;
    #[cfg(not(target_os = "android"))]
    let _ = data;
    Ok(())
}

fn write_success(reply: &mut BorrowedParcel<'_>, value: Option<i32>) -> Result<(), DispatchFailure> {
    #[cfg(target_os = "android")]
    crate::native_binder_proxy_owner::write_no_exception(reply).map_err(DispatchFailure::Service)?;
    #[cfg(not(target_os = "android"))]
    reply.write(&Status::ok())?;
    if let Some(value) = value { proxy::write_int(reply, value).map_err(DispatchFailure::Service)?; }
    Ok(())
}

fn on_transact_body(service: &dyn IPermissionChecker, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), DispatchFailure> {
    match code.checked_sub(FIRST_CALL_TRANSACTION) {
        Some(0) => {
            let permission: String = data.read()?;
            let source = StateObject::from_wire(data.read::<AttributionSourceState>()?);
            let message: Option<String> = data.read()?;
            let delivery: bool = data.read()?; let start: bool = data.read()?;
            let datasource: bool = data.read()?; let attributed_op: i32 = data.read()?;
            enforce_no_data_avail(data)?;
            let value = service.check_permission(&permission, &source, message.as_deref(),
                delivery, start, datasource, attributed_op).map_err(DispatchFailure::Service)?;
            write_success(reply, Some(value))
        }
        Some(1) => {
            let op: i32 = data.read()?;
            let source = StateObject::from_wire(data.read::<AttributionSourceState>()?);
            let datasource: bool = data.read()?;
            enforce_no_data_avail(data)?;
            service.finish_data_delivery(op, &source, datasource).map_err(DispatchFailure::Service)?;
            write_success(reply, None)
        }
        Some(2) => {
            let op: i32 = data.read()?;
            let source = StateObject::from_wire(data.read::<AttributionSourceState>()?);
            let message: Option<String> = data.read()?;
            let delivery: bool = data.read()?; let start: bool = data.read()?;
            enforce_no_data_avail(data)?;
            let value = service.check_op(op, &source, message.as_deref(), delivery, start)
                .map_err(DispatchFailure::Service)?;
            write_success(reply, Some(value))
        }
        _ => Err(DispatchFailure::Decode(StatusCode::UNKNOWN_TRANSACTION)),
    }
}

#[cfg(target_os = "android")]
fn endpoint(code: u32) -> Option<Endpoint> {
    let method_name = match code.checked_sub(FIRST_CALL_TRANSACTION)? {
        0 => "checkPermission", 1 => "finishDataDelivery", 2 => "checkOp", _ => return None,
    };
    let trace_name = match code - FIRST_CALL_TRANSACTION {
        0 => "AIDL::java::IPermissionChecker::checkPermission::server",
        1 => "AIDL::java::IPermissionChecker::finishDataDelivery::server",
        _ => "AIDL::java::IPermissionChecker::checkOp::server",
    };
    Some(Endpoint { binder_class: "com.android.server.pm.permission.PermissionManagerService$PermissionCheckerService",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}

#[cfg(target_os = "android")]
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _input: *const std::ffi::c_void,
    _output: *mut std::ffi::c_void, flags: u32, _context: *mut std::ffi::c_void)
    -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
        native_framework_binder_dispatch_client::preopen(endpoint, flags))
}

fn configure(class: binder::binder_impl::InterfaceClass) {
    #[cfg(target_os = "android")]
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
    #[cfg(not(target_os = "android"))]
    let _ = class;
}

fn on_transact(service: &dyn IPermissionChecker, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    #[cfg(target_os = "android")]
    {
        use crate::native_framework_binder_dispatch_owner as owner;
        let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(endpoint)?;
        // This synchronous loan ends before any service/callback invocation or nested Binder call.
        let session = unsafe { dispatch.platform_session() };
        let result = match unsafe { owner::begin_original_body(session) } {
            Err(failure) => unsafe { owner::complete_original_failure(session, failure, reply) },
            Ok(()) => {
                let body = on_transact_body(service, code, data, reply);
                // A failure in finally replaces the body result; prefix/status above were
                // written while the original collection was still live, just as onTransact.
                match unsafe { owner::finish_original_body(session) } {
                    Err(failure) => unsafe { owner::complete_original_failure(session, failure, reply) },
                    Ok(()) => match body {
                        Ok(()) => Ok(()),
                        Err(DispatchFailure::Decode(status)) => unsafe {
                            owner::recover_native_decode_failure(session, status, reply)
                        },
                        Err(DispatchFailure::Service(status)) => unsafe {
                            owner::complete_original_failure(session,
                                native_binder_failure_sdk::status_to_callback_failure(status), reply)
                        },
                    },
                }
            }
        };
        if result.is_ok() { dispatch.finish(data, reply); }
        result
    }
    #[cfg(not(target_os = "android"))]
    match on_transact_body(service, code, data, reply) {
        Ok(()) => Ok(()), Err(DispatchFailure::Decode(status)) => Err(status),
        Err(DispatchFailure::Service(status)) => reply.write(&status),
    }
}
