// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK reference; no tracker state or pool is copied into an APP.

#[cfg(not(native_framework_libcore))]
extern crate self as native_velocity_tracker_client;

use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
#[cfg(native_framework_libcore)]
use crate::native_motion_event_client;
use native_motion_event_client::BorrowedMotionEvent;
use std::{ffi::c_void, mem::MaybeUninit};
/// Reference to the one shared Frame-owned VelocityTracker allocation.
#[derive(Clone)]
pub struct VelocityTracker(Reference);
// The issuer is this specific Frame Arc owner; its native state is mutex-protected
// and its retain/release have no APP-local callback or thread-affine resource.
unsafe impl Send for VelocityTracker {}
unsafe impl Sync for VelocityTracker {}
fn checked(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
impl VelocityTracker {
    /// Acquires from the original process-shared default-strategy pool.
    pub fn obtain() -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        checked(unsafe { native_velocity_tracker_sdk_obtain(output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Original post-recycle prohibition is explicit for this consumed SDK handle.
    pub fn recycle(self) -> Result<(), CallbackFailure> { checked(unsafe { native_velocity_tracker_sdk_recycle(&self.0) }) }
    /// Clears the original movement history.
    pub fn clear(&self) -> Result<(), CallbackFailure> { checked(unsafe { native_velocity_tracker_sdk_clear(&self.0) }) }
    /// Adds the same borrowed MotionEvent, including the nullable API argument.
    pub fn add_movement(&self, event: Option<BorrowedMotionEvent<'_>>) -> Result<(), CallbackFailure> {
        let event = event.map_or(std::ptr::null(), BorrowedMotionEvent::as_raw);
        checked(unsafe { native_velocity_tracker_sdk_add(&self.0, event) })
    }
    /// Computes the snapshot using the original units and maximum velocity.
    pub fn compute_current_velocity(&self, units: i32, maximum: f32) -> Result<(), CallbackFailure> {
        checked(unsafe { native_velocity_tracker_sdk_compute(&self.0, units, maximum) })
    }
    /// Reads a computed axis; pointer -1 selects the original active pointer.
    pub fn axis_velocity(&self, axis: i32, pointer: i32) -> Result<f32, CallbackFailure> {
        let mut output = 0.0;
        checked(unsafe { native_velocity_tracker_sdk_velocity(&self.0, axis, pointer, &mut output) })?;
        Ok(output)
    }
    /// Reads the computed X velocity.
    pub fn x_velocity(&self, pointer: i32) -> Result<f32, CallbackFailure> { self.axis_velocity(0, pointer) }
    /// Reads the computed Y velocity.
    pub fn y_velocity(&self, pointer: i32) -> Result<f32, CallbackFailure> { self.axis_velocity(1, pointer) }
    /// Queries the mature native engine's axis support.
    pub fn is_axis_supported(&self, axis: i32) -> Result<bool, CallbackFailure> {
        let mut output = false;
        checked(unsafe { native_velocity_tracker_sdk_axis_supported(&self.0, axis, &mut output) })?;
        Ok(output)
    }
}
extern "C" {
    fn native_velocity_tracker_sdk_obtain(output: *mut Reference) -> *mut c_void;
    fn native_velocity_tracker_sdk_recycle(value: *const Reference) -> *mut c_void;
    fn native_velocity_tracker_sdk_clear(value: *const Reference) -> *mut c_void;
    fn native_velocity_tracker_sdk_add(value: *const Reference, event: *const c_void) -> *mut c_void;
    fn native_velocity_tracker_sdk_compute(value: *const Reference, units: i32, maximum: f32) -> *mut c_void;
    fn native_velocity_tracker_sdk_velocity(value: *const Reference, axis: i32, pointer: i32, output: *mut f32) -> *mut c_void;
    fn native_velocity_tracker_sdk_axis_supported(value: *const Reference, axis: i32, output: *mut bool) -> *mut c_void;
}
