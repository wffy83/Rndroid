// Copyright (C) 2011 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The actual DumpUtils permission helper reached by GraphicsStats pull.
//! No dump dispatcher, package authority or APP-side permission cache lives here.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_context_impl::{NativeApplicationContext, NativeAppOpsConstructionError};
use native_handler_runtime::CallbackFailure;
use native_throwable_print_abi::{CallResult, PrintStreamOrWriter};
type Result<T> = std::result::Result<T, CallbackFailure>;

/// Original DUMP then PACKAGE_USAGE_STATS/AppOps short-circuit. The caller has
/// NOT cleared Binder identity yet; Context and PM/AppOps use that same caller.
/// # Safety
/// Target is a synchronous PrintWriter loan retained through its println and
/// every original error; neither it nor the caller's Context may be retired.
pub unsafe fn check_dump_and_usage_stats_permission(context: &NativeApplicationContext,
    tag: &str, writer: &PrintStreamOrWriter) -> Result<bool> {
    if context.check_calling_or_self_permission("android.permission.DUMP")
        .map_err(status)? != 0 {
        denied(writer, tag, "due to missing android.permission.DUMP permission")?;
        return Ok(false);
    }
    let uid = binder::ThreadState::get_calling_uid() as i32;
    if matches!(uid, 0 | 1000 | 2000 | 1067) { return Ok(true); }
    if context.check_calling_or_self_permission("android.permission.PACKAGE_USAGE_STATS")
        .map_err(status)? != 0 {
        denied(writer, tag, "due to missing android.permission.PACKAGE_USAGE_STATS permission")?;
        return Ok(false);
    }
    // Preserve evaluation order: the manager getter precedes PackageManager
    // and getPackagesForUid, but a null manager is only dereferenced per pkg.
    let app_ops = context.appops_manager().map_err(|error| match error {
        NativeAppOpsConstructionError::Framework(error) => status(error),
        error => CallbackFailure::new(error),
    })?;
    let manager = context.package_manager().map_err(status)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if let Some(packages) = manager.packages_for_uid(uid).map_err(status)? {
        for package in packages {
            let mode = app_ops.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .note_op_no_throw(43, uid, Some(&package), None, None).map_err(status)?;
            if matches!(mode, 0 | 3) { return Ok(true); }
        }
    }
    denied(writer, tag, "due to android:get_usage_stats app-op not allowed")?;
    Ok(false)
}
unsafe fn denied(writer: &PrintStreamOrWriter, tag: &str, suffix: &str) -> Result<()> {
    let message = format!("Permission Denial: can't dump {tag} from from pid={}, uid={} {suffix}",
        binder::ThreadState::get_calling_pid(), binder::ThreadState::get_calling_uid());
    let message: Vec<u16> = message.to_utf16_vec();
    complete((writer.text)(writer.receiver, message.as_ptr(), message.len()))
}
fn status(error: binder::Status) -> CallbackFailure {
    native_binder_failure_sdk::status_to_callback_failure(error)
}
/// Preserves the original PrintWriter producer's failure and suppressed state.
pub fn complete(completion: CallResult) -> Result<()> {
    match completion {
        CallResult::Complete => Ok(()),
        CallResult::NullReceiver => Err(native_throwable_sdk::null_pointer_failure()),
        CallResult::FormatCode(native_throwable_print_abi::FormatCode::Allocation) =>
            Err(native_throwable_sdk::out_of_memory_failure()),
        completion => Err(native_throwable_sdk::callback_failure_from_print_completion(completion)),
    }
}
