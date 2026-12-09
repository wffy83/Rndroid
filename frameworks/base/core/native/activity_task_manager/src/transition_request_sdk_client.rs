// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original request carrying the ActivityOptions remote and partial display geometry.

use super::{complete, value_abi::RequestFields};
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_remote_transition_client::RemoteTransition;
use crate::native_task_organizer_sdk::TaskInfo;
use std::{ffi::c_void, mem::MaybeUninit};

/// Same Framework TransitionRequestInfo.
#[derive(Clone)]
pub struct TransitionRequestInfo(SharedReference);

/// One read of the request's original members.
pub struct Request {
    /// Actual requested transition type.
    pub transition_type: i32,
    /// Same nullable task which triggered the action.
    pub trigger_task: Option<TaskInfo>,
    /// Original ActivityOptions remote, if supplied.
    pub remote: Option<RemoteTransition>,
    /// Original known parts of a display change.
    pub display_change: Option<DisplayChange>,
}

/// Original bounds and rotation information from the DisplayChange.
pub struct DisplayChange {
    /// Original display ID.
    pub display_id: i32,
    /// Optional original start bounds.
    pub start: Option<[i32; 4]>,
    /// Optional original end bounds.
    pub end: Option<[i32; 4]>,
    /// Initial Surface rotation.
    pub start_rotation: i32,
    /// Final Surface rotation.
    pub end_rotation: i32,
    /// Physical display changed.
    pub physical_display_changed: bool,
}

impl TransitionRequestInfo {
    /// Adopts the actual Framework request issued by ITransitionPlayer.
    /// # Safety
    /// The owned lease was returned or retained from the allocating Framework.
    pub unsafe fn from_owned_reference(reference: Reference) -> Self {
        Self(SharedReference::from_owned(reference))
    }

    /// Original CREATOR, after the caller's typed-object marker.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_transition_request_sdk_read(parcel.as_native().cast(), output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
    }

    /// Original read of the type, task, remote and display configuration.
    pub fn fields(&self) -> Result<Request, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_transition_request_sdk_fields(self.0.as_reference(), output.as_mut_ptr()) })?;
        let fields = unsafe { output.assume_init() };
        Ok(Request {
            transition_type: fields.transition_type,
            trigger_task: fields.task.into_option().map(|task| unsafe { TaskInfo::from_owned_loan(task) }),
            remote: fields.remote.into_option().map(|remote| unsafe {
                RemoteTransition::from_owned_parts(remote, fields.remote_identity, fields.remote_hash)
            }),
            display_change: fields.display_change.into_option().map(|display| DisplayChange {
                display_id: display.display_id,
                start: display.start.into_option(),
                end: display.end.into_option(),
                start_rotation: display.start_rotation,
                end_rotation: display.end_rotation,
                physical_display_changed: display.physical_display_changed,
            }),
        })
    }

    /// Original writer, leaving the transaction's nullable marker to its caller.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32) -> Result<(), CallbackFailure> {
        complete(unsafe {
            native_transition_request_sdk_write(self.0.as_reference(), parcel.as_native_mut().cast(), flags)
        })
    }
}

extern "C" {
    fn native_transition_request_sdk_read(parcel: *const c_void, output: *mut Reference) -> *mut c_void;
    fn native_transition_request_sdk_fields(info: *const Reference, output: *mut RequestFields) -> *mut c_void;
    fn native_transition_request_sdk_write(
        request: *const Reference, parcel: *mut c_void, flags: i32,
    ) -> *mut c_void;
}
