// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The reached ContactsPermissions self-call gate, not a substitute permission
//! service. Calls outside this process still go to the same Context authority.
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::atomic::{AtomicBool, Ordering};

// Original public test-adjustable class field. Normal production initializes it
// true; keeping the state here does not grant other processes permission.
static ALLOW_SELF_CALL: AtomicBool = AtomicBool::new(true);

extern "C" {
    fn native_binder_process_get_calling_pid() -> i32;
}

pub(crate) fn has_caller_or_self_permission(
    context: &Context,
    permission: &str,
) -> Result<bool, CallbackFailure> {
    // Both functions read the original native Binder/process identity. Do not
    // substitute caller UID, Context user or the package's captured application ID.
    if ALLOW_SELF_CALL.load(Ordering::SeqCst)
        && unsafe { native_binder_process_get_calling_pid() == std::process::id() as i32 }
    {
        return Ok(true);
    }
    Ok(context
        .check_calling_or_self_permission(permission)
        .map_err(native_context_sdk::Error::into_callback_failure)?
        == 0)
}

#[allow(dead_code)] // Original enforcement helper for uncalled mutation operations.
pub(crate) fn enforce_calling_or_self_permission(
    context: &Context,
    permission: &str,
) -> Result<(), CallbackFailure> {
    if !has_caller_or_self_permission(context, permission)? {
        let message: Vec<_> = format!("The caller must have the {permission} permission.")
            .encode_utf16()
            .collect();
        return Err(native_throwable_sdk::security_message(Some(&message)));
    }
    Ok(())
}
