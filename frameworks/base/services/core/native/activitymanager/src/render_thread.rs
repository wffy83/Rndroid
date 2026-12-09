// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AMS setRenderThread and setHasTopUi on the original local and Binder receivers.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::{native_handler_runtime::CallbackFailure,
    native_binder_failure_sdk as failure_sdk,
    native_framework_binder_dispatch_owner::{self as recovery, OriginalSyncReply}};
use std::ffi::c_void;

pub(super) unsafe fn local(context: *mut c_void, tid: i32) -> Result<(), CallbackFailure> {
    let service = &*context.cast::<super::NativeActivityManagerServiceInner>();
    let calling_pid = native_framework::native_binder_process::calling_pid();
    service.processes.set_render_thread(calling_pid, tid)
}

fn set_has_top_ui(processes: &crate::native_activity_manager_runtime::process::ProcessListAuthority,
    permissions: &crate::native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority,
    oom_adjuster: &crate::native_activity_manager_runtime::oom_adjuster::OomAdjusterAuthority,
    enabled: bool) -> Result<(), CallbackFailure> {
    use native_framework::native_binder_process::{BinderCallingIdentity, calling_pid, calling_uid};
    const PERMISSION: &str = "android.permission.INTERNAL_SYSTEM_WINDOW";
    let pid = calling_pid();
    let uid = calling_uid() as i32;
    if !permissions.check_permission(Some(PERMISSION), pid, uid)
        .map_err(|error| CallbackFailure::new(std::io::Error::other(error)))? {
        let message = format!("Permission Denial: setHasTopUi() from pid={pid}, uid={uid} requires {PERMISSION}");
        native_framework::native_log_output::warning_record(
            native_framework::native_log_output::SYSTEM, "ActivityManager", &message);
        return Err(native_framework::native_throwable_sdk::security_message(Some(&message.to_utf16_vec())));
    }
    let _identity = BinderCallingIdentity::clear();
    processes.set_has_top_ui(pid, enabled, oom_adjuster)
}

pub(super) unsafe fn local_set_has_top_ui(context: *mut c_void, enabled: bool)
    -> Result<(), CallbackFailure> {
    let service = &*context.cast::<super::NativeActivityManagerServiceInner>();
    set_has_top_ui(&service.processes, &service.permissions, &service.oom_adjuster, enabled)
}

pub(super) fn on_transact_failure(failure: CallbackFailure, transaction: i32) -> CallbackFailure {
    use native_framework::native_throwable_sdk as throwable;
    let Some(readout) = throwable::borrowed_readout(&failure) else { return failure; };
    if !readout.operations.runtime_exception || readout.operations.java_error { return failure; }
    let Some(root) = (unsafe { readout.root() }) else { return failure; };
    let Some(description) = (unsafe { root.description.as_ref() }) else { return failure; };
    if matches!(throwable::catch_membership(&failure),
        Some(throwable::CatchMembership::Security | throwable::CatchMembership::IllegalArgument))
        || description.parcel_exception_code() == Some(-5) {
        return failure;
    }
    let Some(cause) = throwable::retained_cause(&failure) else { return failure; };
    let message = format!("Activity Manager Crash. UID:{} PID:{} TRANS:{}",
        native_framework::native_binder_process::calling_uid(),
        native_framework::native_binder_process::calling_pid(), transaction);
    match unsafe { native_framework::native_log_wtf::wtf_exception(
        native_framework::native_log_wtf::SYSTEM, "ActivityManager", &message, cause) } {
        Ok(_) => failure,
        Err(failure) => failure.into_callback_failure(),
    }
}

/// Same original JavaBBinder.onTransact language seam, same caller and borrowed Parcels.
/// The enclosing C++ receiver owns the original dispatch completion/finally.
// ABI-INTEROP: JavaBBinder, BBinder::onTransact
#[no_mangle]
pub unsafe extern "C" fn native_activity_manager_ui_process_receiver(
    context: *const c_void, data: *const c_void, reply: *mut c_void,
    session: *mut c_void, valid_interface: bool, calling_pid: i32, transaction: i32) -> i32 {
    use binder::binder_impl::BorrowedParcel;
    let context = &*context.cast::<super::managed_crash_ingress::ManagedCrashBridgeContext>();
    let data = BorrowedParcel::from_raw(data.cast_mut().cast()).expect("same request");
    let mut reply = BorrowedParcel::from_raw(reply.cast()).expect("same reply");
    let result = (|| -> Result<(), CallbackFailure> {
        if !valid_interface {
            return Err(native_framework::native_throwable_sdk::security_message(Some(
                &"Binder invocation to an incorrect interface".to_utf16_vec())));
        }
        let argument = native_framework::native_binder_death::proxy::read_int(&data);
        native_framework::native_parcel_owner::enforce_no_data_avail(&data)?;
        if transaction == 204 {
            context.processes.set_render_thread(calling_pid, argument)?;
        } else {
            set_has_top_ui(&context.processes, &context.permissions, &context.oom_adjuster, argument != 0)?;
        }
        native_framework::native_binder_death::proxy::write_no_exception(&mut reply)
            .map_err(failure_sdk::status_to_callback_failure)
    })();
    let Err(failure) = result else { return 0; };
    // AMS.onTransact's original RuntimeException catch precedes Binder's catch.
    // Local interface calls above do not pass through this remote-only hook.
    let failure = on_transact_failure(failure, transaction);
    let original = failure_sdk::callback_failure_local_exception(failure.clone());
    if recovery::native_framework_binder_dispatch_owner_mode(session) == 2 {
        let handled = recovery::native_framework_binder_dispatch_owner_report_oneway_exception(
            session, &original, false);
            return if handled { 0 } else { binder::StatusCode::UNKNOWN_TRANSACTION as i32 };
    }
    let result = recovery::recover_original_sync_failure(session, failure, &mut reply);
    let result = match result { Ok(result) => Ok(result),
        Err(failure) => recovery::escape_original_sync_failure(session, failure) };
    match result {
        Ok(OriginalSyncReply::Written) => 0,
        Ok(OriginalSyncReply::Escaped(status)) => status as i32,
        Err(_) => binder::StatusCode::INVALID_OPERATION as i32,
    }
}
