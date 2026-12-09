// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IActivityManager.handleIncomingUser on the existing AMS/UserController authority.
use binder::{ExceptionCode, Status};
use native_framework::native_activity_manager_framework_client::local_abi::{IncomingUserArguments, IncomingUserText};
use crate::native_activity_manager_runtime::user_controller::{ActivityManagerIncomingUserError, UserControllerAuthority};
use native_framework::native_context_abi::StatusRef;
use std::ffi::c_void;

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve(users: &UserControllerAuthority, pid: i32, uid: i32, user_id: i32,
    allow_all: bool, require_full: bool, name: Option<&str>, package: Option<&str>)
    -> binder::Result<i32> {
    let result = u32::try_from(uid).map_err(|_| ActivityManagerIncomingUserError::IllegalArgument(
        format!("invalid calling UID {uid}"))).and_then(|uid|
            users.handle_incoming_user_for_activity_manager(pid, uid, user_id,
                allow_all, require_full, name, package));
    result.map_err(|error| {
        let code = match &error {
            ActivityManagerIncomingUserError::Security(_) => ExceptionCode::SECURITY,
            ActivityManagerIncomingUserError::IllegalArgument(_) => ExceptionCode::ILLEGAL_ARGUMENT,
            ActivityManagerIncomingUserError::Unavailable(_) => ExceptionCode::ILLEGAL_STATE,
        };
        Status::new_exception_str(code, Some(&error.to_string()))
    })
}

unsafe fn text(value: &IncomingUserText) -> binder::Result<Option<&str>> {
    if value.data.is_null() { return Ok(None); }
    std::str::from_utf8(std::slice::from_raw_parts(value.data, value.length)).map(Some)
        .map_err(|_| Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
            Some("invalid incoming-user text encoding")))
}

pub(super) unsafe extern "C" fn local(context: *mut c_void,
    arguments: *const IncomingUserArguments,
    complete: unsafe extern "C" fn(*mut c_void, StatusRef, i32), output: *mut c_void) {
    let inner = &*context.cast::<super::NativeActivityManagerServiceInner>();
    let arguments = &*arguments;
    let result = (|| resolve(&inner.user_controller,
        arguments.calling_pid, arguments.calling_uid, arguments.user_id,
        arguments.allow_all, arguments.require_full,
        text(&arguments.name)?, text(&arguments.caller_package)?))();
    match result {
        Ok(value) => complete(output, StatusRef::OK, value),
        Err(error) => complete(output, StatusRef::borrow(&error), 0),
    }
}
