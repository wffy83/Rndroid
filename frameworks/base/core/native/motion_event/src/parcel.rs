// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! MotionEvent Parcelable body on the existing libinput allocation.

use super::{MotionEvent, NativeMotion};
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr::{self, NonNull}, sync::{Arc, PoisonError}};

extern "C" {
    fn native_motion_event_read_parcel(event: *mut c_void, parcel: *const c_void,
        output: *mut *mut c_void) -> i32;
    fn native_motion_event_write_parcel(event: *const c_void, parcel: *mut c_void) -> i32;
}

const MOTION_EVENT_TOKEN: i32 = 1;

impl MotionEvent {
    pub(super) fn create_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        let token = parcel.read::<i32>()
            .map_err(|status| native_binder_death::failure::status_to_callback_failure(status.into()))?;
        if token != MOTION_EVENT_TOKEN {
            return Err(native_throwable_sdk::runtime_exception_message(
                Some(&"Unexpected input event type in parcel.".encode_utf16().collect::<Vec<_>>())));
        }
        Self::create_from_parcel_body(parcel)
    }

    /// Original InputEvent creator consumed the motion token. Acquires the original
    /// MotionEvent recycler value before decoding the framework-native body.
    pub fn create_from_parcel_body(parcel: &BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        let event = Self::obtain();
        let mut fields = event.native.lock().unwrap_or_else(PoisonError::into_inner);
        let old = fields.as_ref().map_or(ptr::null_mut(), |old| old.0.as_ptr());
        let mut decoded = ptr::null_mut();
        let status = unsafe {
            native_motion_event_read_parcel(old, parcel.as_native().cast(), &mut decoded)
        };
        if status != 0 {
            return Err(native_throwable_sdk::runtime_exception_message(
                Some(&"Failed to read MotionEvent parcel.".encode_utf16().collect::<Vec<_>>())));
        }
        if fields.is_none() {
            *fields = Some(NativeMotion(NonNull::new(decoded).expect("MotionEvent read result")));
        }
        drop(fields);
        Ok(event)
    }

    /// Original writeToParcel marker and complete native samples, coordinates and history.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        native_binder_death::proxy::write_int(parcel, MOTION_EVENT_TOKEN)
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        let status = self.with_native(|event| unsafe {
            native_motion_event_write_parcel(event, parcel.as_native_mut().cast())
        });
        if status == 0 { return Ok(()); }
        Err(native_throwable_sdk::runtime_exception_message(
            Some(&"Failed to write MotionEvent parcel.".encode_utf16().collect::<Vec<_>>())))
    }
}
