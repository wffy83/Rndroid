// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless AppOpsManager client for the process's shared Framework implementation.
mod manager_client;
mod raw_watcher;
pub use raw_watcher::{
    AppStandbyModeCallback, AppStandbyModeRegistration, register_system_exemption_mode_watcher,
};
mod historical_client;
pub use historical_client::{HistoricalRequest, HistoricalResult, HistoricalExecutor, query_historical};
pub use native_appops_raw_abi::{HistoricalListener, HistoricalQuery};
pub use manager_client::{AppOpsManager, ModeChangeListener, QueryError, OperationListener, OperationEvent};
use native_context_abi::StatusRef;
use std::ffi::c_void;

/// API-34 `AppOpsManager.OP_SYSTEM_ALERT_WINDOW`, observed by WindowManagerService.
pub const OP_SYSTEM_ALERT_WINDOW: i32 = 24;
/// API-34 `AppOpsManager.OP_TOAST_WINDOW`, observed by WindowManagerService.
pub const OP_TOAST_WINDOW: i32 = 45;

/// A service failure must not be interpreted as a returned non-allowed mode. Original
/// RemoteException/rethrow and Throwable stack transport remain separate from this mode policy.
#[derive(Debug)]
pub(crate) enum PackageCheckError<E> {
    /// The original backing query error, unchanged.
    Service(E),
    /// SecurityException constructed by the shared Framework owner after a returned mode.
    Denied(binder::Status),
}

/// Invokes the original service query once, then applies the shared AppOpsManager policy.
/// Neither the checked identity nor the service caller is synthesized by this client.
pub(crate) fn check_package<E>(uid: i32, package: &str, query: impl FnOnce() -> Result<i32, E>)
    -> Result<(), PackageCheckError<E>> {
    extern "C" {
        fn native_appops_framework_check_package_mode(uid: i32, package: *const u8,
            length: usize, mode: i32,
            callback: unsafe extern "C" fn(*mut c_void, StatusRef, *const binder::LocalException),
            context: *mut c_void);
    }
    unsafe extern "C" fn receive(context: *mut c_void, status: StatusRef,
        thrown: *const binder::LocalException) {
        *context.cast::<Option<binder::Result<()>>>() = Some(status.copy_result().map_err(|error| {
            if thrown.is_null() { error } else { error.with_local_exception((*thrown).clone()) }
        }));
    }
    let mode = query().map_err(PackageCheckError::Service)?;
    let mut result: Option<binder::Result<()>> = None;
    unsafe { native_appops_framework_check_package_mode(uid, package.as_ptr(), package.len(), mode,
        receive, (&mut result as *mut Option<binder::Result<()>>).cast()); }
    result.expect("synchronous AppOps Framework result").map_err(PackageCheckError::Denied)
}

/// AppOpsManager.toReceiverId's ordinary-object branch. Native callers supply the original
/// receiver descriptor and a stable object identity, not Java reflection/ART object headers.
/// PendingIntent's distinct getTag path is not represented by this entry.
pub fn receiver_id_for_object(descriptor: &str, identity: i32) -> String {
    format!("{descriptor}@{identity}")
}

type PermissionOpResult = unsafe extern "C" fn(*mut c_void, i32, *const u8, usize, StatusRef);
extern "C" {
    fn native_appops_framework_permission_to_op(permission: *const u8, length: usize,
        present: u8, callback: PermissionOpResult, context: *mut c_void);
}

/// Original permissionToOpCode, including null -> OP_NONE and propagated Health failures.
pub fn permission_to_op_code(permission: Option<&str>) -> binder::Result<i32> {
    unsafe extern "C" fn receive(context: *mut c_void, value: i32, _: *const u8, _: usize,
        status: StatusRef) {
        *context.cast::<Option<binder::Result<i32>>>() = Some(status.copy_result().map(|()| value));
    }
    let bytes = permission.unwrap_or("").as_bytes();
    let mut result: Option<binder::Result<i32>> = None;
    unsafe { native_appops_framework_permission_to_op(bytes.as_ptr(), bytes.len(),
        u8::from(permission.is_some()), receive,
        (&mut result as *mut Option<binder::Result<i32>>).cast()) };
    result.expect("AppOps Framework callback must return exactly once")
}

/// Original non-null permissionToOp: a missing mapping is None, not a failed Health query.
pub fn permission_to_op(permission: &str) -> binder::Result<Option<String>> {
    permission_to_op_entry(permission).map(|entry| entry.map(|(_, name)| name))
}

/// Code and canonical name from one original permission mapping call, without a second Health
/// lookup. Consumers can pass the code to the same manager's numeric unsafeCheckOpRaw delegate.
pub fn permission_to_op_entry(permission: &str) -> binder::Result<Option<(i32, String)>> {
    unsafe extern "C" fn receive(context: *mut c_void, code: i32, bytes: *const u8, length: usize,
        status: StatusRef) {
        let result = status.copy_result().map(|()| {
            if code == -1 { None } else {
                Some((code, std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, length)).to_owned()))
            }
        });
        *context.cast::<Option<binder::Result<Option<(i32, String)>>>>() = Some(result);
    }
    let mut result: Option<binder::Result<Option<(i32, String)>>> = None;
    unsafe { native_appops_framework_permission_to_op(permission.as_ptr(), permission.len(),
        1, receive, (&mut result as *mut Option<binder::Result<Option<(i32, String)>>>).cast()) };
    result.expect("AppOps Framework callback must return exactly once")
}
