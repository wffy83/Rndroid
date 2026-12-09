// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! IActivityTaskManager methods reached by the Shell RecentsController.

use binder::{binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION}, SpIBinder};
use native_binder_failure_sdk::{BinderTransactionFailure, status_to_callback_failure, write_int};
use native_handler_runtime::CallbackFailure;

const ATMS: &str = "android.app.IActivityTaskManager";
const FOCUS_TOP_TASK: u32 = FIRST_CALL_TRANSACTION + 32;
const TAKE_TASK_SNAPSHOT: u32 = FIRST_CALL_TRANSACTION + 70;
const DETACH_NAVIGATION_BAR: u32 = FIRST_CALL_TRANSACTION + 90;
const SET_RUNNING_REMOTE_TRANSITION_DELEGATE: u32 = FIRST_CALL_TRANSACTION + 91;

type Result<T = ()> = std::result::Result<T, CallbackFailure>;

fn call(code: u32, write: impl FnOnce(BorrowedParcel<'_>) -> Result,
    consume: impl FnOnce(&BorrowedParcel<'_>) -> Result) -> Result {
    let service = native_framework_service_manager_client::get_service_original("activity_task")?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let descriptor = ATMS.encode_utf16().collect::<Vec<_>>();
    let reply = native_binder_failure_sdk::transact_with_descriptor(&service, &descriptor, code, 0,
        true, write).map_err(original_failure)?;
    let reply = reply.parcel.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let parcel = reply.borrowed_ref();
    native_binder_failure_sdk::read_exception(parcel).map_err(original_failure)?;
    consume(parcel)
}

fn original_failure(error: BinderTransactionFailure) -> CallbackFailure {
    error.failure
}

pub(crate) fn focus_top_task(display: i32) -> Result {
    call(FOCUS_TOP_TASK, |mut parcel| write_int(&mut parcel, display), |_| Ok(()))
        .or_else(log_remote)
}

pub(crate) fn detach_navigation_bar(token: &SpIBinder) -> Result {
    call(DETACH_NAVIGATION_BAR, |mut parcel|
        native_binder_failure_sdk::write_strong_binder(&mut parcel, Some(token)), |_| Ok(()))
        .or_else(log_remote)
}

pub(crate) fn report_running_recents_animation(app: &SpIBinder) -> Result {
    call(SET_RUNNING_REMOTE_TRANSITION_DELEGATE, |mut parcel|
        native_binder_failure_sdk::write_strong_binder(&mut parcel, Some(app)), |_| Ok(()))
        .or_else(|error| {
            let security_exception = native_throwable_sdk::borrowed_readout(&error)
                .and_then(|readout| unsafe { readout.root() })
                .and_then(|root| unsafe { root.description.as_ref() })
                .and_then(|description| description.resolved_class_name())
                .is_some_and(|name| name == "java.lang.SecurityException");
            if !security_exception { return Err(error); }
            let _ = native_log_output::error(native_log_output::SYSTEM, "ShellTransitions",
                &format!("Unable to boost animation process: {error}"));
            Ok(())
        })
}

pub(crate) fn screenshot_task(task: i32, output: &mut BorrowedParcel<'_>) -> Result {
    match capture_task_snapshot(task, output) {
        Ok(()) => Ok(()),
        Err(error) => {
            log_remote(error)?;
            write_int(output, 0)
        }
    }
}

pub(crate) fn capture_task_snapshot(task: i32, output: &mut BorrowedParcel<'_>) -> Result {
    // Forward the original typed TaskSnapshot without marshalling its hardware-buffer
    // file descriptors to bytes or materializing a second screenshot owner in Shell.
    call(TAKE_TASK_SNAPSHOT, |mut parcel| {
        write_int(&mut parcel, task)?;
        write_int(&mut parcel, 1)
    }, |source| {
        let start = source.get_data_position();
        output.append_from(source, start, source.get_data_size().saturating_sub(start))
            .map_err(|status| status_to_callback_failure(status.into()))
    })
}

fn log_remote(error: CallbackFailure) -> Result {
    if native_binder_death::is_remote_callback_failure(&error) {
        let _ = native_log_output::warning(native_log_output::SYSTEM, "RecentsTransitionHandler",
            &format!("IActivityTaskManager call failed: {error}"));
        Ok(())
    } else {
        Err(error)
    }
}
