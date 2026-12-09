// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

use crate::native_activity_task_manager_framework::{task_organizer_owner, transition_request_info::TransitionRequestInfo};
use binder::binder_impl::BorrowedParcel;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_transition_player_sdk::value_abi;
use std::{ffi::c_void, sync::Arc};

type Result<T> = std::result::Result<T, CallbackFailure>;

// API: F:android.window.TransitionRequestInfo#CREATOR
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<TransitionRequestInfo>());
}
// API: F:android.window.TransitionRequestInfo#CREATOR
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<TransitionRequestInfo>()));
}

impl TransitionRequestInfo {
    pub(in crate::native_activity_task_manager_framework) fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain, release, REFERENCE_CLASS.identity()) }
    }
}

unsafe fn request(value: *const Reference) -> Result<Arc<TransitionRequestInfo>> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    retain(value.as_ptr());
    Ok(Arc::from_raw(value.as_ptr().cast()))
}

/// Decodes the same original request value from its Parcelable body.
/// # Safety
/// Parcel and mutable output remain live across this synchronous call.
// API: F:android.window.TransitionRequestInfo#CREATOR
#[no_mangle]
pub unsafe extern "C" fn native_transition_request_sdk_read(
    parcel: *const c_void, output: *mut Reference,
) -> *mut c_void {
    complete((|| {
        let parcel = BorrowedParcel::from_raw(parcel.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let request = TransitionRequestInfo::read_from_parcel(&parcel)?;
        output.write(request.as_reference());
        Ok(())
    })())
}

/// Reads the actual members, retaining the same TaskInfo and RemoteTransition.
/// # Safety
/// Request issuer and writable output stay live over the read.
// API: M:android.window.TransitionRequestInfo#getType(), M:android.window.TransitionRequestInfo#getTriggerTask(), M:android.window.TransitionRequestInfo#getRemoteTransition(), M:android.window.TransitionRequestInfo#getDisplayChange()
#[no_mangle]
pub unsafe extern "C" fn native_transition_request_sdk_fields(
    value: *const Reference, output: *mut value_abi::RequestFields,
) -> *mut c_void {
    complete((|| {
        let request = request(value)?;
        let (remote, remote_identity, remote_hash) = match request.remote.as_ref() {
            Some(remote) => {
                let (reference, identity, hash) = remote.sdk_values();
                (Some(reference), identity, hash)
            }
            None => (None, 0, 0),
        };
        let display_change = request.display_change.map(|change| value_abi::DisplayChange {
            display_id: change.display_id,
            start: change.start_bounds.map(rect).into(),
            end: change.end_bounds.map(rect).into(),
            start_rotation: change.start_rotation,
            end_rotation: change.end_rotation,
            physical_display_changed: change.physical_display_changed,
        });
        output.write(value_abi::RequestFields {
            transition_type: request.transition_type,
            task: request.trigger_task.as_ref().map(task_organizer_owner::task_info_loan).into(),
            remote: remote.into(), remote_identity, remote_hash, display_change: display_change.into(),
        });
        Ok(())
    })())
}

/// Writes the original request.
/// # Safety
/// This original reference and Parcel must be live synchronous loans.
// API: M:android.window.TransitionRequestInfo#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_transition_request_sdk_write(
    value: *const Reference, parcel: *mut c_void, flags: i32,
) -> *mut c_void {
    complete((|| {
        let mut parcel = BorrowedParcel::from_raw(parcel.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        request(value)?.write_to_parcel(&mut parcel, flags)
    })())
}

fn rect(rect: crate::native_rect::Rect) -> [i32; 4] {
    [rect.left, rect.top, rect.right, rect.bottom]
}

fn complete(result: Result<()>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
