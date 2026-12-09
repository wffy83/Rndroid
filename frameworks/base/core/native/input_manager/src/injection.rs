// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The two IInputManager injection transactions, using InputEvent's real subclasses.

use super::{InputManagerWire, DESCRIPTOR};
use binder::binder_impl::{BorrowedParcel, TransactionCode};
use native_binder_death::proxy;
use native_binder_failure_sdk::{self as wire, BinderTransactionFailure};
use native_handler_runtime::CallbackFailure;
use crate::native_input_event::{InputEvent, InputEventKind, InputEventReference};
use crate::native_key_event::KeyEvent;
use crate::native_motion_event::MotionEvent;
use native_utf16::EncodeUtf16 as _;
use std::ffi::c_void;

/// Original declaration order in API-34 IInputManager.
pub const INJECT_INPUT_EVENT: TransactionCode = 10;
/// Original target-UID overload, used by InputManagerGlobal even with INVALID_UID.
pub const INJECT_INPUT_EVENT_TO_TARGET: TransactionCode = 11;

/// Stub.asInterface's local branch borrows the exact caller event and identity.
pub type LocalInjectEvent = unsafe fn(*const c_void, Option<&dyn InputEvent>, i32, i32)
    -> Result<bool, CallbackFailure>;

/// InputEvent.CREATOR after the nullable AIDL presence field.
pub fn read_input_event(parcel: &BorrowedParcel<'_>) -> Result<Option<InputEventReference>, CallbackFailure> {
    if proxy::read_int(parcel) == 0 { return Ok(None); }
    let event = match proxy::read_int(parcel) {
        1 => InputEventReference::new(MotionEvent::create_from_parcel_body(parcel)?),
        2 => InputEventReference::new(KeyEvent::create_from_parcel_body(parcel)?),
        _ => return Err(native_throwable_sdk::illegal_state_message(Some(
            &"Unexpected input event type token in parcel.".to_utf16_vec()))),
    };
    Ok(Some(event))
}

fn write_input_event(parcel: &mut BorrowedParcel<'_>, event: &dyn InputEvent)
    -> Result<(), CallbackFailure> {
    wire::write_int(parcel, 1)?;
    match event.kind() {
        InputEventKind::Key => event.as_any().downcast_ref::<KeyEvent>()
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?.write_to_parcel(parcel),
        InputEventKind::Motion => event.as_any().downcast_ref::<MotionEvent>()
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?.write_to_parcel(parcel),
    }
}

impl InputManagerWire {
    /// Original typed proxy transaction or local direct service call.
    pub fn inject_input_event_to_target(&self, event: &dyn InputEvent, mode: i32, uid: i32)
        -> Result<bool, BinderTransactionFailure> {
        let binder = match self {
            Self::Local { methods, .. } => {
                return unsafe {
                    (methods.inject_input_event)(methods.owner.as_ptr(), Some(event), mode, uid)
                }.map_err(|failure| BinderTransactionFailure {
                    remote_exception: native_binder_death::is_remote_callback_failure(&failure),
                    failure,
                });
            }
            Self::Proxy(binder) => binder,
        };
        let descriptor = DESCRIPTOR.to_utf16_vec();
        let reply = wire::transact_with_descriptor(binder, &descriptor, INJECT_INPUT_EVENT_TO_TARGET,
            0, true, |mut parcel| {
                write_input_event(&mut parcel, event)?;
                wire::write_int(&mut parcel, mode)?;
                wire::write_int(&mut parcel, uid)
            })?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
            remote_exception: false,
            failure: wire::status_to_callback_failure(binder::StatusCode::NOT_ENOUGH_DATA.into()),
        })?;
        wire::read_exception(parcel.borrowed_ref())?;
        Ok(proxy::read_int(parcel.borrowed_ref()) != 0)
    }
}
