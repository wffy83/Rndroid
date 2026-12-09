// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/MotionEvent.java
// Copyright (C) 2007 The Android Open Source Project

//! Thin MotionEvent SDK: callbacks borrow the actual Frame event; only original copy APIs
//! create independently held events. The event, native storage and recycler remain in Framework.

#[cfg(not(native_framework_libcore))]
extern crate self as native_motion_event_client;

use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, marker::PhantomData, mem::MaybeUninit};

/// Actual event borrowed for this callback/use scope. Copying this handle copies no event or graph.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct BorrowedMotionEvent<'a> { event: *const c_void, _scope: PhantomData<&'a c_void> }
/// A reference issued by the Frame copy APIs, independently owned until explicit recycle or Drop.
#[derive(Clone)]
pub struct MotionEvent(Reference);
// The sole issuer is a Frame Arc with mutex-protected native state and its own recycler.
// Its retain/release never enter APP code or touch a thread-affine component.
unsafe impl Send for MotionEvent {}
unsafe impl Sync for MotionEvent {}
fn checked(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
impl<'a> BorrowedMotionEvent<'a> {
    /// Original getRawX(), preserving the native event's raw transform.
    pub fn raw_x(self) -> Result<f32, CallbackFailure> {
        extern "C" { fn native_motion_event_sdk_get_raw_x(event: *const c_void, out: *mut f32) -> *mut c_void; }
        let mut output = 0.0;
        checked(unsafe { native_motion_event_sdk_get_raw_x(self.event, &mut output) })?; Ok(output)
    }
    /// Original getRawY(), preserving the native event's raw transform.
    pub fn raw_y(self) -> Result<f32, CallbackFailure> {
        extern "C" { fn native_motion_event_sdk_get_raw_y(event: *const c_void, out: *mut f32) -> *mut c_void; }
        let mut output = 0.0;
        checked(unsafe { native_motion_event_sdk_get_raw_y(self.event, &mut output) })?; Ok(output)
    }
    /// # Safety
    /// Borrow null or the actual Frame MotionEvent (not libinput) for all of 'a. The issuer
    /// keeps it live through each use; neither this handle nor its raw pointer extends that life.
    pub unsafe fn from_raw(event: *const c_void) -> Self { Self { event, _scope: PhantomData } }
    /// Opaque same-event pointer for existing input/detector APIs; validity is limited to 'a.
    pub fn as_raw(self) -> *const c_void { self.event }
    /// Writes the original MotionEvent Parcelable, including its input-event token.
    pub fn write_to_parcel(self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        checked(unsafe { native_motion_event_sdk_write_to_parcel(self.event, parcel.as_native_mut().cast()) })
    }
    /// Original MotionEvent.getAction() on the same borrowed receiver.
    pub fn action(self) -> Result<i32, CallbackFailure> {
        let mut value = 0;
        checked(unsafe { native_motion_event_sdk_get_action(self.event, &mut value) })?;
        Ok(value)
    }
    /// Original MotionEvent.getSource() on the same borrowed receiver.
    pub fn source(self) -> Result<i32, CallbackFailure> {
        let mut value = 0;
        checked(unsafe { native_motion_event_sdk_get_source(self.event, &mut value) })?;
        Ok(value)
    }
    /// Original MotionEvent.getDeviceId() on the same borrowed receiver.
    pub fn device_id(self) -> Result<i32, CallbackFailure> {
        let mut value = 0;
        checked(unsafe { native_motion_event_sdk_get_device_id(self.event, &mut value) })?;
        Ok(value)
    }
    /// Original MotionEvent.getPointerCount() on the same borrowed receiver.
    pub fn pointer_count(self) -> Result<i32, CallbackFailure> {
        let mut value = 0;
        checked(unsafe { native_motion_event_sdk_get_pointer_count(self.event, &mut value) })?;
        Ok(value)
    }
    /// Original MotionEvent.getButtonState() on the same borrowed receiver.
    pub fn button_state(self) -> Result<i32, CallbackFailure> {
        let mut value = 0;
        checked(unsafe { native_motion_event_sdk_get_button_state(self.event, &mut value) })?;
        Ok(value)
    }
    /// Original MotionEvent.getDownTime() on the same borrowed receiver.
    pub fn down_time(self) -> Result<i64, CallbackFailure> {
        let mut value = 0;
        checked(unsafe { native_motion_event_sdk_get_down_time(self.event, &mut value) })?;
        Ok(value)
    }
    /// Original MotionEvent.getEventTime() on the same borrowed receiver.
    pub fn event_time(self) -> Result<i64, CallbackFailure> {
        let mut value = 0;
        checked(unsafe { native_motion_event_sdk_get_event_time(self.event, &mut value) })?;
        Ok(value)
    }
    /// Original MotionEvent.getX(int), including pointer-index errors.
    pub fn x(self, index: i32) -> Result<f32, CallbackFailure> {
        let mut value = 0.0;
        checked(unsafe { native_motion_event_sdk_get_x(self.event, index, &mut value) })?;
        Ok(value)
    }
    /// Original MotionEvent.getY(int), including pointer-index errors.
    pub fn y(self, index: i32) -> Result<f32, CallbackFailure> {
        let mut value = 0.0;
        checked(unsafe { native_motion_event_sdk_get_y(self.event, index, &mut value) })?;
        Ok(value)
    }
    /// Original MotionEvent.getPointerId(int), including pointer-index errors.
    pub fn pointer_id(self, index: i32) -> Result<i32, CallbackFailure> {
        let mut value = 0;
        checked(unsafe { native_motion_event_sdk_get_pointer_id(self.event, index, &mut value) })?;
        Ok(value)
    }
    /// Original MotionEvent.getToolType(int), including pointer-index errors.
    pub fn tool_type(self, index: i32) -> Result<i32, CallbackFailure> {
        let mut value = 0;
        checked(unsafe { native_motion_event_sdk_get_tool_type(self.event, index, &mut value) })?;
        Ok(value)
    }
    /// Original masked action; pointer-index bits remain in action().
    pub fn action_masked(self) -> Result<i32, CallbackFailure> { Ok(self.action()? & 0xff) }
    /// Original encoded pointer index.
    pub fn action_index(self) -> Result<i32, CallbackFailure> { Ok((self.action()? & 0xff00) >> 8) }
    /// Original InputEvent source-mask test.
    pub fn is_from_source(self, source: i32) -> Result<bool, CallbackFailure> { Ok(self.source()? & source == source) }
    /// Original MotionEvent button-mask test; a zero mask is false.
    pub fn is_button_pressed(self, button: i32) -> Result<bool, CallbackFailure> {
        Ok(button != 0 && self.button_state()? & button == button)
    }
    /// Original axis getter on the selected pointer.
    pub fn axis_value(self, axis: i32, index: i32) -> Result<f32, CallbackFailure> {
        let mut value = 0.0;
        checked(unsafe { native_motion_event_sdk_get_axis(self.event, axis, index, &mut value) })?;
        Ok(value)
    }
    /// Original identifier lookup, including -1 when absent.
    pub fn find_pointer_index(self, id: i32) -> Result<i32, CallbackFailure> {
        let mut value = 0;
        checked(unsafe { native_motion_event_sdk_find_pointer(self.event, id, &mut value) })?;
        Ok(value)
    }
    /// Changes this same event's action; callers restore only at original control-flow points.
    pub fn set_action(self, action: i32) -> Result<(), CallbackFailure> {
        checked(unsafe { native_motion_event_sdk_set_action(self.event, action) })
    }
    /// Original translation of the same event and history.
    pub fn offset_location(self, x: f32, y: f32) -> Result<(), CallbackFailure> {
        checked(unsafe { native_motion_event_sdk_offset(self.event, x, y) })
    }
    /// Original first-pointer location and offset operation.
    pub fn set_location(self, x: f32, y: f32) -> Result<(), CallbackFailure> {
        checked(unsafe { native_motion_event_sdk_set_location(self.event, x, y) })
    }
    /// Original applyTransform changes all samples of the same event in place.
    pub fn apply_transform(self, matrix: &[f32; 9]) -> Result<(), CallbackFailure> {
        checked(unsafe { native_motion_event_sdk_apply_transform(self.event, matrix) })
    }
    /// Original getSurfaceRotation, including -1 for an unknown rotation.
    pub fn surface_rotation(self) -> Result<i32, CallbackFailure> {
        let mut value = -1;
        checked(unsafe { native_motion_event_sdk_get_surface_rotation(self.event, &mut value) })?;
        Ok(value)
    }
    /// Original obtain(MotionEvent): independently held copy, including history.
    pub fn copy(self) -> Result<MotionEvent, CallbackFailure> { self.copy_impl(true) }
    /// Original obtainNoHistory(MotionEvent): independently held copy of the current sample.
    pub fn copy_without_history(self) -> Result<MotionEvent, CallbackFailure> { self.copy_impl(false) }
    fn copy_impl(self, history: bool) -> Result<MotionEvent, CallbackFailure> {
        let mut value = MaybeUninit::uninit();
        checked(unsafe { native_motion_event_sdk_copy(self.event, history, value.as_mut_ptr()) })?;
        Ok(MotionEvent(unsafe { value.assume_init() }))
    }
}
impl MotionEvent {
    /// Reads the original MotionEvent Parcelable into the Framework recycler's allocation.
    pub fn create_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let mut value = MaybeUninit::uninit();
        checked(unsafe {
            native_motion_event_sdk_create_from_parcel(parcel.as_native().cast_mut().cast(), value.as_mut_ptr())
        })?;
        Ok(Self(unsafe { value.assume_init() }))
    }
    /// Borrows this same independently held Frame event; never materializes another wrapper/event.
    pub fn borrowed(&self) -> BorrowedMotionEvent<'_> { unsafe { BorrowedMotionEvent::from_raw(self.0.as_ptr()) } }
    /// Original explicit recycle, including duplicate-recycle errors. Drop alone releases
    /// this reference and never silently calls recycle or mutates the event's recycler state.
    pub fn recycle(self) -> Result<(), CallbackFailure> { checked(unsafe { native_motion_event_sdk_recycle(&self.0) }) }
}
extern "C" {
    fn native_motion_event_sdk_write_to_parcel(event: *const c_void, parcel: *mut c_void) -> *mut c_void;
    fn native_motion_event_sdk_create_from_parcel(parcel: *mut c_void, output: *mut Reference) -> *mut c_void;
    fn native_motion_event_sdk_get_action(event: *const c_void, output: *mut i32) -> *mut c_void;
    fn native_motion_event_sdk_get_source(event: *const c_void, output: *mut i32) -> *mut c_void;
    fn native_motion_event_sdk_get_device_id(event: *const c_void, output: *mut i32) -> *mut c_void;
    fn native_motion_event_sdk_get_pointer_count(event: *const c_void, output: *mut i32) -> *mut c_void;
    fn native_motion_event_sdk_get_button_state(event: *const c_void, output: *mut i32) -> *mut c_void;
    fn native_motion_event_sdk_get_down_time(event: *const c_void, output: *mut i64) -> *mut c_void;
    fn native_motion_event_sdk_get_event_time(event: *const c_void, output: *mut i64) -> *mut c_void;
    fn native_motion_event_sdk_get_x(event: *const c_void, index: i32, output: *mut f32) -> *mut c_void;
    fn native_motion_event_sdk_get_y(event: *const c_void, index: i32, output: *mut f32) -> *mut c_void;
    fn native_motion_event_sdk_get_pointer_id(event: *const c_void, index: i32, output: *mut i32) -> *mut c_void;
    fn native_motion_event_sdk_get_tool_type(event: *const c_void, index: i32, output: *mut i32) -> *mut c_void;
    fn native_motion_event_sdk_get_axis(event: *const c_void, axis: i32, index: i32, output: *mut f32) -> *mut c_void;
    fn native_motion_event_sdk_find_pointer(event: *const c_void, id: i32, output: *mut i32) -> *mut c_void;
    fn native_motion_event_sdk_set_action(event: *const c_void, action: i32) -> *mut c_void;
    fn native_motion_event_sdk_offset(event: *const c_void, x: f32, y: f32) -> *mut c_void;
    fn native_motion_event_sdk_set_location(event: *const c_void, x: f32, y: f32) -> *mut c_void;
    fn native_motion_event_sdk_apply_transform(event: *const c_void, matrix: *const [f32; 9]) -> *mut c_void;
    fn native_motion_event_sdk_get_surface_rotation(event: *const c_void, out: *mut i32) -> *mut c_void;
    fn native_motion_event_sdk_copy(event: *const c_void, history: bool, output: *mut Reference) -> *mut c_void;
    fn native_motion_event_sdk_recycle(event: *const Reference) -> *mut c_void;
}

impl BorrowedMotionEvent<'_> {
    /// Original MotionEvent.getEdgeFlags on this same borrowed event.
    pub fn edge_flags(self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_motion_event_sdk_get_edge_flags(event:*const c_void,out:*mut i32)->*mut c_void;}
        let mut value=0;checked(unsafe{native_motion_event_sdk_get_edge_flags(self.event,&mut value)})?;Ok(value)
    }
    /// Original MotionEvent.getClassification on this same borrowed event.
    pub fn classification(self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_motion_event_sdk_get_classification(event:*const c_void,out:*mut i32)->*mut c_void;}
        let mut value=0;checked(unsafe{native_motion_event_sdk_get_classification(self.event,&mut value)})?;Ok(value)
    }
}
