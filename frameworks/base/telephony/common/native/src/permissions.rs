// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TelephonyPermissions paths consumed by AMS and TelephonyRegistry.
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

use binder::{ExceptionCode, Status, ThreadState};
use native_binder_process::BinderCallingIdentity;
use crate::native_context_impl::NativeApplicationContext;

/// Original checkCallingOrSelfReadPhoneState explicit PID/UID checks and SecurityException
/// catches. Later carrier/AppOps branches are still explicit work, not simulated grants.
pub fn check_calling_or_self_read_phone_state(context: &NativeApplicationContext, sub_id: i32,
    _package: &str, _feature: Option<&str>, message: &str) -> binder::Result<bool> {
    let caller = native_binder_process::BinderTransactionContext::capture();
    let pid = caller.calling_pid(); let uid = caller.calling_uid() as i32;
    match context.enforce_permission("android.permission.READ_PRIVILEGED_PHONE_STATE", pid, uid, Some(message)) {
        Ok(()) => return Ok(true),
        Err(error) if error.exception_code() == ExceptionCode::SECURITY => (),
        Err(error) => return Err(error),
    }
    match context.enforce_permission("android.permission.READ_PHONE_STATE", pid, uid, Some(message)) {
        Ok(()) => (),
        Err(error) if error.exception_code() == ExceptionCode::SECURITY => {
            if sub_id < 0 { return Err(error); }
            return Err(phone_state_pending("TelephonyPermissions.enforceCarrierPrivilege"));
        },
        Err(error) => return Err(error),
    }
    Err(phone_state_pending("AppOpsManager.noteOp(READ_PHONE_STATE)"))
}
fn phone_state_pending(operation: &str) -> Status {
    Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
        Some(format!("Native {operation} is not implemented; no permission result was substituted")))
}

/// Original checkReadCallLog, retaining the explicit listener PID/UID and noteOp side effect.
/// The Registry's Record catches only the original SecurityException from this method.
pub fn check_read_call_log(context: &NativeApplicationContext, sub_id: i32, pid: i32, uid: i32,
    package: &str, feature: Option<&str>) -> binder::Result<bool> {
    if context.check_permission(Some("android.permission.READ_CALL_LOG"), pid, uid)? != 0 {
        if sub_id >= 0 {
            return Err(phone_state_pending("TelephonyPermissions.enforceCarrierPrivilege(readCallLog)"));
        }
        return Ok(false);
    }
    let app_ops = context.appops_manager().map_err(|error| match error {
        crate::native_context_impl::NativeAppOpsConstructionError::Framework(status) => status,
        crate::native_context_impl::NativeAppOpsConstructionError::Pending(message) =>
            Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION, Some(message)),
    })?.ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
        Some("AppOpsManager")))?;
    app_ops.note_read_call_log(uid, package, feature).map(|mode| mode == 0)
        .map_err(|error| match error {
            native_appops_framework_client::QueryError::Framework(status)
            | native_appops_framework_client::QueryError::RemoteFromSystemServer(status)
            | native_appops_framework_client::QueryError::DeadSystem(status) => status,
        })
}

/// The null callingPackage makes the ICC-auth AppOp branch false; INVALID_SUBSCRIPTION_ID
/// makes the per-subscription branch false. Neither is a general system-UID bypass.
pub fn check_read_device_identifiers_without_package(context: &NativeApplicationContext,
    message: &str) -> binder::Result<bool> {
    let uid = ThreadState::get_calling_uid();
    let pid = ThreadState::get_calling_pid();
    let subscription = context.subscription_manager()?;
    let active = {
        let _identity = BinderCallingIdentity::clear();
        subscription.complete_active_subscription_id_list()?
    };
    if !active.is_empty() {
        if uid == 1_000 || uid == 1_001 { return Ok(true); }
        return Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
            Some("TelephonyPermissions: non-system carrier privilege query is unfinished")));
    }
    let manager = context.legacy_permission_manager()?.ok_or_else(||
        Status::new_exception_str(ExceptionCode::NULL_POINTER, Some("LegacyPermissionManager is null")))?;
    match manager.check_device_identifier_access(None, Some(message), None, pid, uid as i32) {
        Ok(0) => Ok(true),
        Err(error) if error.exception_code() == ExceptionCode::SECURITY =>
            Err(Status::new_exception_str(ExceptionCode::SECURITY,
                Some(format!("{message}: The uid {uid} does not meet the requirements to access device identifiers.")))),
        Err(error) => Err(error),
        // The actual AMS system UID grant returns above. Do not claim that denial reporting,
        // application target-SDK compatibility or its StatsLog side effects are implemented.
        Ok(_) => Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
            Some("TelephonyPermissions.reportAccessDeniedToReadIdentifiers is unfinished"))),
    }
}
