// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API 34 ISplitScreen and ISplitScreenListener AIDL used by Shell and Quickstep.
use binder::{binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY}, SpIBinder};
use native_binder_failure_sdk::{self as wire, BinderTransactionFailure};
use native_handler_runtime::CallbackFailure;

/// Original Shell Stub's interface descriptor.
pub const DESCRIPTOR: &str = "com.android.wm.shell.splitscreen.ISplitScreen";
/// Descriptor of the listener Binder owned by the registering client.
pub const LISTENER_DESCRIPTOR: &str = "com.android.wm.shell.splitscreen.ISplitScreenListener";
/// Explicit AIDL ordinal for registerSplitScreenListener.
pub const REGISTER: u32 = FIRST_CALL_TRANSACTION + 1;
/// Explicit AIDL ordinal for unregisterSplitScreenListener.
pub const UNREGISTER: u32 = FIRST_CALL_TRANSACTION + 2;
/// First callback in the listener AIDL.
pub const POSITION_CHANGED: u32 = FIRST_CALL_TRANSACTION;
/// Second callback in the listener AIDL.
pub const TASK_CHANGED: u32 = FIRST_CALL_TRANSACTION + 1;
/// Original main stage type.
pub const STAGE_MAIN: i32 = 0;
/// Original side stage type.
pub const STAGE_SIDE: i32 = 1;
/// Task no longer belongs to a split stage.
pub const STAGE_UNDEFINED: i32 = -1;
/// Original top or left stage position.
pub const TOP_OR_LEFT: i32 = 0;
/// Original bottom or right stage position.
pub const BOTTOM_OR_RIGHT: i32 = 1;

/// Original listener transaction values after descriptor verification.
#[derive(Clone, Copy)]
pub enum StageEvent {
    /// Stage type and corresponding position.
    Position {
        /// Original stage type.
        stage: i32,
        /// Position on screen.
        position: i32,
    },
    /// Task membership with its organizer-reported visibility.
    Task {
        /// Organizer task id.
        task_id: i32,
        /// Stage type, or undefined after removal.
        stage: i32,
        /// Visibility reported at dispatch.
        visible: bool,
    },
}

impl StageEvent {
    /// Decode known AIDL callbacks, enforcing complete input before publication.
    pub fn read(code: u32, parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, CallbackFailure> {
        let read = || parcel.read::<i32>().map_err(|status| wire::status_to_callback_failure(status.into()));
        let event = match code {
            POSITION_CHANGED => Self::Position { stage: read()?, position: read()? },
            TASK_CHANGED => Self::Task { task_id: read()?, stage: read()?, visible: read()? != 0 },
            _ => return Ok(None),
        };
        wire::enforce_no_data_avail(parcel)?;
        Ok(Some(event))
    }

    /// Send on the original remote listener, in Shell executor order.
    pub fn send(self, listener: &SpIBinder) -> Result<(), BinderTransactionFailure> {
        let descriptor: Vec<_> = LISTENER_DESCRIPTOR.encode_utf16().collect();
        let code = match self { Self::Position { .. } => POSITION_CHANGED, Self::Task { .. } => TASK_CHANGED };
        wire::transact_with_descriptor(listener, &descriptor, code, FLAG_ONEWAY, false, |mut data| {
            match self {
                Self::Position { stage, position } => {
                    wire::write_int(&mut data, stage)?;
                    wire::write_int(&mut data, position)
                }
                Self::Task { task_id, stage, visible } => {
                    wire::write_int(&mut data, task_id)?;
                    wire::write_int(&mut data, stage)?;
                    wire::write_int(&mut data, i32::from(visible))
                }
            }
        }).map(|_| ())
    }
}

/// Register or unregister the same client Binder using the original one-way operation.
pub fn update_listener(shell: &SpIBinder, listener: Option<&SpIBinder>, register: bool)
    -> Result<(), BinderTransactionFailure> {
    let descriptor: Vec<_> = DESCRIPTOR.encode_utf16().collect();
    let code = if register { REGISTER } else { UNREGISTER };
    wire::transact_with_descriptor(shell, &descriptor, code, FLAG_ONEWAY, false, |mut data| {
        wire::write_strong_binder(&mut data, listener)
    }).map(|_| ())
}
