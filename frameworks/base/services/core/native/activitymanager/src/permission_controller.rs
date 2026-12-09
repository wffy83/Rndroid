// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AMS's original nested PermissionController. The permission decision remains in the same
//! ActivityManagerService; this is the original libbinder IPC endpoint, not another authority.
//! Only checkPermission is admitted by the current SensorService startup path. Transactions
//! 2..5 (AppOps and Package queries) remain unimplemented, not synthetic successful answers.
use super::{NativeActivityManagerService, IActivityManager, PERMISSION_GRANTED};
use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION};
use binder::{declare_binder_interface, BinderFeatures, Interface, SpIBinder, Status, StatusCode};
use native_framework::native_binder_death::proxy;
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};

/// Original permission-check transaction consumed by platform libbinder.
pub trait PermissionController: Interface {
    /// Delegates to the existing AMS permission authority without changing calling identity.
    fn check_permission(&self, permission: Option<&str>, pid: i32, uid: i32) -> binder::Result<bool>;
}
declare_binder_interface! {
    PermissionController["android.os.IPermissionController"] {
        native: BnPermissionController(on_transact),
        proxy: BpPermissionController {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
struct Controller { activity_manager: NativeActivityManagerService }
impl Interface for Controller {}
impl PermissionController for Controller {
    fn check_permission(&self, permission: Option<&str>, pid: i32, uid: i32) -> binder::Result<bool> {
        self.activity_manager.r#checkPermission(permission, pid, uid)
            .map(|result| result == PERMISSION_GRANTED)
    }
}
impl PermissionController for Binder<BnPermissionController> {
    fn check_permission(&self, permission: Option<&str>, pid: i32, uid: i32) -> binder::Result<bool> {
        self.0.check_permission(permission, pid, uid)
    }
}
impl PermissionController for BpPermissionController {
    fn check_permission(&self, permission: Option<&str>, pid: i32, uid: i32) -> binder::Result<bool> {
        let reply = proxy::transact(&self.binder, FIRST_CALL_TRANSACTION, 0, true, |mut data| {
            data.write(&permission)?; data.write(&pid)?; data.write(&uid)
        })?.parcel.expect("synchronous PermissionController reply");
        let status: Status = reply.read()?;
        if !status.is_ok() { return Err(status); }
        Ok(reply.read::<i32>()? != 0)
    }
}
pub(super) fn new_binder(activity_manager: NativeActivityManagerService) -> SpIBinder {
    BnPermissionController::new_binder(Controller { activity_manager }, BinderFeatures::default())
        .as_binder()
}
fn endpoint() -> Endpoint {
    Endpoint {
        binder_class: "com.android.server.am.ActivityManagerService$PermissionController",
        method_name: "checkPermission", transaction_code: FIRST_CALL_TRANSACTION as i32,
        trace_name: Some("AIDL::java::IPermissionController::checkPermission::server"),
    }
}
extern "C" fn before_header(code: u32, _input: *const std::ffi::c_void,
    _output: *mut std::ffi::c_void, flags: u32, _context: *mut std::ffi::c_void)
    -> *mut std::ffi::c_void {
    if code == FIRST_CALL_TRANSACTION {
        native_framework::native_framework_binder_dispatch_client::preopen(endpoint(), flags)
    } else { std::ptr::null_mut() }
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
fn on_transact(service: &dyn PermissionController, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if code != FIRST_CALL_TRANSACTION { return Err(StatusCode::UNKNOWN_TRANSACTION); }
    let mut dispatch = Transaction::enter(endpoint())?;
    let result = (|| {
        let decoded = (|| {
            let permission: Option<String> = data.read()?;
            let pid: i32 = data.read()?;
            let uid: i32 = data.read()?;
            if data.get_data_position() != data.get_data_size() { return Err(StatusCode::BAD_VALUE); }
            Ok((permission, pid, uid))
        })();
        let (permission, pid, uid) = match decoded {
            Ok(value) => value,
            Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
        };
        match service.check_permission(permission.as_deref(), pid, uid) {
            Ok(granted) => { reply.write(&Status::ok())?; reply.write(&i32::from(granted)) },
            Err(error) => dispatch.recover_service_failure(&error, reply),
        }
    })();
    dispatch.finish(data, reply);
    result
}
